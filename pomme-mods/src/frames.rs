//! The frames hooks: a mod with `frames_in` or `frames_out` is shown every
//! game-phase packet frame as the connection reads or writes it, and may drop
//! or replace it. The connection runs on its own thread, so the call goes to
//! the mod's `frames` instance, a worker instance the host starts for it.

use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;

use wasmtime::component::{ComponentType, Lift, Lower};

use crate::manifest::Hook;
use crate::workers::Command;

/// How long the connection waits for one mod's verdict before it lets the
/// frame through.
const VERDICT_TIMEOUT: Duration = Duration::from_secs(2);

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
    pub(crate) direction: Direction,
    pub(crate) frame: Vec<u8>,
    pub(crate) reply: SyncSender<FrameVerdict>,
}

#[derive(Clone)]
pub(crate) struct FrameTarget {
    pub(crate) mod_id: String,
    pub(crate) commands: SyncSender<Command>,
}

impl FrameTarget {
    /// The mod's verdict; a mod that is gone, stuck or failed lets the frame
    /// through.
    fn verdict(&self, direction: Direction, frame: Vec<u8>) -> FrameVerdict {
        let (reply, wait) = sync_channel(1);
        let call = Command::Frame(FrameCall {
            direction,
            frame,
            reply,
        });
        if self.commands.try_send(call).is_err() {
            return FrameVerdict::Pass;
        }
        wait.recv_timeout(VERDICT_TIMEOUT).unwrap_or_else(|_| {
            tracing::warn!("Mod {} did not answer a frame in time", self.mod_id);
            FrameVerdict::Pass
        })
    }
}

/// The mods that see the connection's frames, in the order of their chains.
/// It is kept by the connection for its whole life, so a reload of a mod
/// mid-connection ends that mod's say until the next connection.
#[derive(Clone, Default)]
pub struct FrameFilter {
    inbound: Vec<FrameTarget>,
    outbound: Vec<FrameTarget>,
}

impl FrameFilter {
    pub(crate) fn new(inbound: Vec<FrameTarget>, outbound: Vec<FrameTarget>) -> Self {
        Self { inbound, outbound }
    }

    /// What the `frames_in` mods make of a clientbound frame, each getting
    /// what the one before it left.
    #[must_use]
    pub fn inbound(&self, frame: &[u8]) -> FrameOutcome {
        run(&self.inbound, Direction::In, frame)
    }

    /// What the `frames_out` mods make of a serverbound frame.
    #[must_use]
    pub fn outbound(&self, frame: &[u8]) -> FrameOutcome {
        run(&self.outbound, Direction::Out, frame)
    }
}

fn run(targets: &[FrameTarget], direction: Direction, frame: &[u8]) -> FrameOutcome {
    let mut frames = vec![frame.to_vec()];
    let mut changed = false;
    for target in targets {
        let mut next = Vec::with_capacity(frames.len());
        for frame in frames {
            match target.verdict(direction, frame.clone()) {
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
