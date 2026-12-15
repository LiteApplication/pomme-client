use std::time::Duration;

use crate::host::Lifecycle;
use crate::manifest::Hook;

/// What a mod was called for: a hook or a lifecycle event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CallKind {
    Hook(Hook),
    Lifecycle(Lifecycle),
    /// A custom payload from the server.
    Payload,
    /// A message between the instances of a mod.
    Worker,
}

impl CallKind {
    /// The name the mod list shows for these calls.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Hook(hook) => hook.name().to_owned(),
            Self::Lifecycle(lifecycle) => format!("{lifecycle:?}").to_lowercase(),
            Self::Payload => "payload".to_owned(),
            Self::Worker => "worker".to_owned(),
        }
    }
}

/// The calls of one kind, as the mod list reports their cost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CallStats {
    pub calls: u64,
    pub total: Duration,
    pub max: Duration,
}

impl CallStats {
    pub(crate) fn record(&mut self, elapsed: Duration) {
        self.calls += 1;
        self.total += elapsed;
        self.max = self.max.max(elapsed);
    }

    pub(crate) fn merge(&mut self, other: &Self) {
        self.calls += other.calls;
        self.total += other.total;
        self.max = self.max.max(other.max);
    }

    #[must_use]
    pub fn mean(&self) -> Duration {
        u32::try_from(self.calls)
            .ok()
            .and_then(|calls| self.total.checked_div(calls))
            .unwrap_or_default()
    }
}

/// One mod's calls of one kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModTiming<'a> {
    pub mod_id: &'a str,
    pub kind: CallKind,
    pub stats: CallStats,
}

#[derive(Debug, Default)]
pub(crate) struct Timings(Vec<(CallKind, CallStats)>);

impl Timings {
    pub(crate) fn record(&mut self, kind: CallKind, elapsed: Duration) {
        match self.0.iter_mut().find(|(known, _)| *known == kind) {
            Some((_, stats)) => stats.record(elapsed),
            None => {
                let mut stats = CallStats::default();
                stats.record(elapsed);
                self.0.push((kind, stats));
            }
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &(CallKind, CallStats)> {
        self.0.iter()
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}
