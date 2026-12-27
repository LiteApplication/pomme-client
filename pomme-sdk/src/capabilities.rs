//! Things a mod may use only after the player allowed them.
//!
//! A mod lists them under `"capabilities"` in `pomme.mod.json`. Declaring one
//! does not grant it: the player is asked the first time the mod uses it. A
//! call that is not allowed, yet or at all, fails with [`Error::Denied`] and
//! the host remembers that the mod asked, so the prompt appears. The mod must
//! carry on without it and may try again later, for instance on each tick,
//! because the player answers outside the call. Calls never wait for the
//! player.
//!
//! A mod cannot read the account token or session through any of this.

use std::io;
use std::net::IpAddr;

use crate::bindings::pomme::mods as wit;
use crate::convert::Cross;

mirror! {
    wit::audio_capture::Format =>
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct AudioFormat {
        pub sample_rate: u32,
        pub channels: u32,
    }
}

mirror_error! {
    wit::capability::Error =>
    pub enum Error {
        Denied = "denied",
        Unavailable = "unavailable",
        Invalid = "invalid",
        Limit = "limit",
    }
}

mirror! {
    wit::files_pick::Kind =>
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub enum PickKind {
        File,
        Folder,
    }
}

mirror! {
    wit::files_pick::Status =>
    #[derive(Debug, Clone, PartialEq)]
    pub enum PickStatus {
        Idle,
        Waiting,
        Cancelled,
        Picked(path: String),
    }
}

mirror! {
    wit::video_capture::Format =>
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct VideoFormat {
        pub width: u32,
        pub height: u32,
        pub fps: u32,
    }
}

mirror! {
    wit::video_capture::Frame =>
    /// `gui-hidden` is true while the player has hidden the gui (F1): the
    /// game then draws only the elements that say `when-hidden`.
    #[derive(Debug, Clone, PartialEq)]
    pub struct VideoFrame {
        pub width: u32,
        pub height: u32,
        pub rgba: Vec<u8>,
    }
}

use crate::bindings::pomme::mods::{
    audio_capture, audio_playback, files_pick, network, video_capture,
};

impl Error {
    /// The player has not allowed it, or took the permission back.
    #[must_use]
    pub fn is_denied(self) -> bool {
        self == Self::Denied
    }
}

/// Whether a `std::net` error is the host refusing the connection. With
/// `network.server` or `network.host` declared, `TcpStream`, `UdpSocket` and
/// name lookups from the standard library work and fail this way when the
/// player has not allowed the address.
#[must_use]
pub fn is_denied(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied
}

/// `network.server`: the addresses of the server the player joined, to which
/// the mod may then connect with `std::net` on any port. Fails with
/// [`Error::Unavailable`] when the player is not on a server.
pub fn server_addresses() -> Result<Vec<IpAddr>, Error> {
    network::server_addresses()
        .map(|addresses| {
            addresses
                .iter()
                .filter_map(|address| address.parse().ok())
                .collect()
        })
        .map_err(Cross::cross)
}

/// `audio.playback`: a positioned sound the mod feeds with 16-bit mono
/// samples. The game's volume settings apply to it. Dropping it stops it.
#[derive(Debug)]
pub struct SoundSource {
    id: u32,
}

impl SoundSource {
    pub fn open(sample_rate: u32) -> Result<Self, Error> {
        audio_playback::open(sample_rate)
            .map(|id| Self { id })
            .map_err(Cross::cross)
    }

    pub fn set_position(&self, x: f64, y: f64, z: f64) -> Result<(), Error> {
        audio_playback::set_position(self.id, x, y, z).cross()
    }

    pub fn push(&self, samples: &[i16]) -> Result<(), Error> {
        audio_playback::push(self.id, samples).cross()
    }
}

impl Drop for SoundSource {
    fn drop(&mut self) {
        audio_playback::close(self.id);
    }
}

/// `audio.capture`: the microphone, opened by the game. Dropping it closes it.
/// Gate recording on a keybind of the mod for push to talk.
#[derive(Debug)]
pub struct Microphone {
    format: AudioFormat,
}

impl Microphone {
    pub fn start() -> Result<Self, Error> {
        audio_capture::start().cross().map(|format| Self { format })
    }

    #[must_use]
    pub fn format(&self) -> AudioFormat {
        self.format
    }

    /// The samples captured since the last read, at most `max_samples`.
    pub fn read(&self, max_samples: u32) -> Result<Vec<i16>, Error> {
        audio_capture::read(max_samples).cross()
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        audio_capture::stop();
    }
}

/// `video.capture`: the camera, opened by the game. Dropping it closes it.
#[derive(Debug)]
pub struct Camera {
    format: VideoFormat,
}

impl Camera {
    pub fn start() -> Result<Self, Error> {
        video_capture::start().cross().map(|format| Self { format })
    }

    #[must_use]
    pub fn format(&self) -> VideoFormat {
        self.format
    }

    /// The newest frame, or none when there is nothing new.
    pub fn read(&self) -> Result<Option<VideoFrame>, Error> {
        video_capture::read().cross()
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        video_capture::stop();
    }
}

/// `files.pick`: the game shows its own file dialog, off the game thread, and
/// the mod learns the result by polling. A picked file or folder appears under
/// `/picked/<n>`, and the status holds its path.
pub fn request_pick(kind: PickKind) -> Result<(), Error> {
    files_pick::request(kind.cross()).cross()
}

/// The state of the last [`request_pick`]. A finished answer is reported once.
#[must_use]
pub fn poll_pick() -> PickStatus {
    files_pick::poll().cross()
}
