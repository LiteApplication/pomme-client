//! The frames hooks: a mod with `frames_in` or `frames_out` is shown every
//! configuration and game phase packet frame as the connection reads or writes
//! it, and may drop or replace it. The connection runs on its own thread, so
//! the call goes to the mod's `frames` instance, a worker instance the host
//! starts for it.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use wasmtime::component::{ComponentType, Lift, Lower};

use crate::manifest::Hook;
use crate::workers::Command;

/// How many verdicts in a row a mod may miss before the connection stops
/// waiting for it, and for how long it is left out.
const MISSES_BEFORE_SKIP: u32 = 3;
const SKIP_FOR: Duration = Duration::from_secs(30);

/// How one mod answers, kept apart per mod so a stuck mod costs the
/// connection a few timeouts, not one for every frame.
#[derive(Default)]
struct Answers {
    misses: AtomicU32,
    skipped_until: Mutex<Option<Instant>>,
}

impl Answers {
    fn skipping(&self) -> bool {
        let mut until = self
            .skipped_until
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match *until {
            Some(end) if Instant::now() < end => true,
            Some(_) => {
                *until = None;
                self.misses.store(0, Ordering::Relaxed);
                false
            }
            None => false,
        }
    }

    fn answered(&self) {
        self.misses.store(0, Ordering::Relaxed);
    }

    fn missed(&self) {
        if self.misses.fetch_add(1, Ordering::Relaxed) + 1 >= MISSES_BEFORE_SKIP {
            *self
                .skipped_until
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(Instant::now() + SKIP_FOR);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(variant)]
pub enum FrameVerdict {
    #[component(name = "pass")]
    Pass,
    #[component(name = "drop")]
    Drop,
    #[component(name = "replace")]
    Replace(Vec<Vec<u8>>),
}

/// What the mods made of one frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameOutcome {
    Pass,
    /// The frames that stand in the place of the frame; none when it was
    /// dropped.
    Replace(Vec<Vec<u8>>),
}

/// The connection phase a frame belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FramePhase {
    Configuration,
    Game,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    In,
    Out,
}

impl Direction {
    pub(crate) const fn hook(self) -> Hook {
        match self {
            Self::In => Hook::FramesIn,
            Self::Out => Hook::FramesOut,
        }
    }
}

pub(crate) struct FrameCall {
    pub(crate) phase: FramePhase,
    pub(crate) direction: Direction,
    pub(crate) frame: Vec<u8>,
    pub(crate) reply: SyncSender<FrameVerdict>,
}

impl FrameCall {
    /// Which of the instance's four frame functions answers this call.
    pub(crate) const fn function_index(&self) -> usize {
        let direction = match self.direction {
            Direction::In => 0,
            Direction::Out => 1,
        };
        match self.phase {
            FramePhase::Game => direction,
            FramePhase::Configuration => 2 + direction,
        }
    }
}

#[derive(Clone)]
pub(crate) struct FrameTarget {
    pub(crate) mod_id: String,
    pub(crate) commands: SyncSender<Command>,
    timeout: Duration,
    answers: Arc<Answers>,
}

impl FrameTarget {
    pub(crate) fn new(mod_id: String, commands: SyncSender<Command>, timeout: Duration) -> Self {
        Self {
            mod_id,
            commands,
            timeout,
            answers: Arc::default(),
        }
    }

    /// The mod's verdict; a mod that is gone, stuck or failed lets the frame
    /// through, and one that keeps missing is not waited for a while.
    fn verdict(&self, phase: FramePhase, direction: Direction, frame: Vec<u8>) -> FrameVerdict {
        if self.answers.skipping() {
            return FrameVerdict::Pass;
        }
        let (reply, wait) = sync_channel(1);
        let call = Command::Frame(FrameCall {
            phase,
            direction,
            frame,
            reply,
        });
        if self.commands.try_send(call).is_err() {
            return FrameVerdict::Pass;
        }
        match wait.recv_timeout(self.timeout) {
            Ok(verdict) => {
                self.answers.answered();
                verdict
            }
            Err(_) => {
                tracing::warn!("Mod {} did not answer a frame in time", self.mod_id);
                self.answers.missed();
                FrameVerdict::Pass
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct FrameTargets {
    inbound: Vec<FrameTarget>,
    outbound: Vec<FrameTarget>,
}

/// The mods that see the connection's frames, in the order of their chains.
/// The connection keeps it for its whole life and the host updates what it
/// holds whenever the mods change, so a mod that is reloaded, turned on or
/// off mid-connection takes part (or stops) from the next frame.
#[derive(Clone, Default)]
pub struct FrameFilter {
    targets: Arc<RwLock<FrameTargets>>,
}

impl FrameFilter {
    pub(crate) fn set(&self, targets: FrameTargets) {
        *self.targets.write().unwrap_or_else(PoisonError::into_inner) = targets;
    }

    fn targets(&self, direction: Direction) -> Vec<FrameTarget> {
        let targets = self.targets.read().unwrap_or_else(PoisonError::into_inner);
        match direction {
            Direction::In => targets.inbound.clone(),
            Direction::Out => targets.outbound.clone(),
        }
    }

    /// What the `frames_in` mods make of a clientbound frame of `phase`, each
    /// getting what the one before it left.
    #[must_use]
    pub fn inbound(&self, phase: FramePhase, frame: &[u8]) -> FrameOutcome {
        run(&self.targets(Direction::In), phase, Direction::In, frame)
    }

    /// What the `frames_out` mods make of a serverbound frame.
    #[must_use]
    pub fn outbound(&self, phase: FramePhase, frame: &[u8]) -> FrameOutcome {
        run(&self.targets(Direction::Out), phase, Direction::Out, frame)
    }
}

fn run(
    targets: &[FrameTarget],
    phase: FramePhase,
    direction: Direction,
    frame: &[u8],
) -> FrameOutcome {
    if targets.is_empty() {
        return FrameOutcome::Pass;
    }
    let mut frames = vec![frame.to_vec()];
    let mut changed = false;
    for target in targets {
        let mut next = Vec::with_capacity(frames.len());
        for frame in frames {
            match target.verdict(phase, direction, frame.clone()) {
                FrameVerdict::Pass => next.push(frame),
                FrameVerdict::Drop => changed = true,
                FrameVerdict::Replace(replacements) => {
                    changed = true;
                    next.extend(replacements);
                }
            }
        }
        frames = next;
    }
    if changed {
        FrameOutcome::Replace(frames)
    } else {
        FrameOutcome::Pass
    }
}

impl FrameTargets {
    pub(crate) fn new(inbound: Vec<FrameTarget>, outbound: Vec<FrameTarget>) -> Self {
        Self { inbound, outbound }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mod_that_keeps_missing_is_skipped_until_it_answers_again() {
        let answers = Answers::default();
        for _ in 0..MISSES_BEFORE_SKIP - 1 {
            answers.missed();
        }
        assert!(!answers.skipping());
        answers.answered();
        for _ in 0..MISSES_BEFORE_SKIP {
            answers.missed();
        }
        assert!(answers.skipping());
    }

    #[test]
    fn a_filter_without_mods_passes_every_frame() {
        let filter = FrameFilter::default();
        for phase in [FramePhase::Configuration, FramePhase::Game] {
            assert_eq!(filter.inbound(phase, &[1, 2]), FrameOutcome::Pass);
            assert_eq!(filter.outbound(phase, &[1, 2]), FrameOutcome::Pass);
        }
    }
}
