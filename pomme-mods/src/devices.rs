use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use thiserror::Error;
use wasmtime::component::{ComponentType, Lift, Lower};

const MAX_QUEUED_SAMPLES: usize = 1 << 21;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoFormat {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("no device is available")]
pub struct Unavailable;

/// A microphone the host opened. A mod only ever reads what it records.
pub trait AudioInput: Send {
    fn format(&self) -> AudioFormat;

    /// Up to `max_samples` interleaved 16-bit samples recorded since the last
    /// read; empty when there is nothing new.
    fn read(&mut self, max_samples: usize) -> Vec<i16>;
}

/// A camera the host opened.
pub trait VideoInput: Send {
    fn format(&self) -> VideoFormat;

    /// The newest frame not yet read.
    fn read(&mut self) -> Option<VideoFrame>;
}

/// Where capture devices come from. The host opens one only for a mod that
/// holds the grant, and closes it when the mod stops, loses the grant or
/// unloads. The device is dropped to close it.
pub trait CaptureBackend: Send + Sync {
    fn open_audio(&self) -> Result<Box<dyn AudioInput>, Unavailable>;
    fn open_video(&self) -> Result<Box<dyn VideoInput>, Unavailable>;
}

/// No microphone and no camera: every open fails.
pub struct NoCapture;

impl CaptureBackend for NoCapture {
    fn open_audio(&self) -> Result<Box<dyn AudioInput>, Unavailable> {
        Err(Unavailable)
    }

    fn open_video(&self) -> Result<Box<dyn VideoInput>, Unavailable> {
        Err(Unavailable)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(enum)]
#[repr(u8)]
pub enum PickKind {
    #[component(name = "file")]
    File,
    #[component(name = "folder")]
    Folder,
}

/// The system dialog that lets the player pick a file or a folder. `pick`
/// may block until the player answers, so the host calls it off the game
/// thread.
pub trait FilePicker: Send + Sync {
    /// Whether a dialog can open at all; a request on a machine with none is
    /// answered `unavailable` instead of cancelled.
    fn available(&self) -> bool {
        true
    }

    fn pick(&self, title: &str, kind: PickKind) -> Option<PathBuf>;
}

/// No dialog: every request is unavailable.
pub struct NoPicker;

impl FilePicker for NoPicker {
    fn available(&self) -> bool {
        false
    }

    fn pick(&self, _title: &str, _kind: PickKind) -> Option<PathBuf> {
        None
    }
}

/// The devices the client gives the host.
#[derive(Clone)]
pub struct Devices {
    pub capture: Arc<dyn CaptureBackend>,
    pub picker: Arc<dyn FilePicker>,
}

impl Default for Devices {
    fn default() -> Self {
        Self {
            capture: Arc::new(NoCapture),
            picker: Arc::new(NoPicker),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct SharedDevices(Arc<Mutex<Devices>>);

impl SharedDevices {
    fn lock(&self) -> MutexGuard<'_, Devices> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn get(&self) -> Devices {
        self.lock().clone()
    }

    pub(crate) fn set(&self, devices: Devices) {
        *self.lock() = devices;
    }
}

/// What the client does to the sound engine for a mod's positioned sources.
/// `source` is unique for the whole host.
#[derive(Debug, Clone, PartialEq)]
pub enum PlaybackEvent {
    Open {
        source: u64,
        mod_id: String,
        sample_rate: u32,
    },
    Move {
        source: u64,
        position: [f64; 3],
    },
    /// Mono 16-bit samples to play after the ones already queued.
    Push {
        source: u64,
        samples: Vec<i16>,
    },
    Close {
        source: u64,
    },
}

#[derive(Default)]
struct PlaybackQueue {
    events: Vec<PlaybackEvent>,
    queued_samples: usize,
    next_source: u64,
}

/// The playback events not yet taken by the client.
#[derive(Clone, Default)]
pub(crate) struct Playback(Arc<Mutex<PlaybackQueue>>);

impl Playback {
    fn lock(&self) -> MutexGuard<'_, PlaybackQueue> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn open(&self, mod_id: &str, sample_rate: u32) -> u64 {
        let mut queue = self.lock();
        queue.next_source += 1;
        let source = queue.next_source;
        queue.events.push(PlaybackEvent::Open {
            source,
            mod_id: mod_id.to_owned(),
            sample_rate,
        });
        source
    }

    pub(crate) fn position(&self, source: u64, position: [f64; 3]) {
        self.lock()
            .events
            .push(PlaybackEvent::Move { source, position });
    }

    /// `false` when the client has not taken enough of what was pushed before.
    pub(crate) fn push(&self, source: u64, samples: Vec<i16>) -> bool {
        let mut queue = self.lock();
        if queue.queued_samples + samples.len() > MAX_QUEUED_SAMPLES {
            return false;
        }
        queue.queued_samples += samples.len();
        queue.events.push(PlaybackEvent::Push { source, samples });
        true
    }

    pub(crate) fn close(&self, source: u64) {
        self.lock().events.push(PlaybackEvent::Close { source });
    }

    pub(crate) fn take(&self) -> Vec<PlaybackEvent> {
        let mut queue = self.lock();
        queue.queued_samples = 0;
        std::mem::take(&mut queue.events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_come_out_in_order_and_free_the_queue() {
        let playback = Playback::default();
        let source = playback.open("voice", 48_000);
        playback.position(source, [1.0, 2.0, 3.0]);
        assert!(playback.push(source, vec![1, 2, 3]));
        playback.close(source);
        let events = playback.take();
        assert_eq!(events.len(), 4);
        assert_eq!(
            events[0],
            PlaybackEvent::Open {
                source,
                mod_id: "voice".to_owned(),
                sample_rate: 48_000
            }
        );
        assert!(matches!(events[3], PlaybackEvent::Close { .. }));
        assert!(playback.take().is_empty());
    }

    #[test]
    fn sources_are_unique_across_mods() {
        let playback = Playback::default();
        assert_ne!(playback.open("a", 8000), playback.open("b", 8000));
    }

    #[test]
    fn a_client_that_does_not_drain_stops_the_pushes() {
        let playback = Playback::default();
        let source = playback.open("voice", 48_000);
        let chunk = vec![0i16; MAX_QUEUED_SAMPLES / 2];
        assert!(playback.push(source, chunk.clone()));
        assert!(playback.push(source, chunk.clone()));
        assert!(!playback.push(source, vec![0; 1]));
        playback.take();
        assert!(playback.push(source, chunk));
    }
}
