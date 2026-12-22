//! The real microphone, camera and file dialog behind the mod capture traits.
//! Phones have no camera or dialog backend and Android has no microphone one
//! yet, so those get the unavailable defaults.

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod camera;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod dialog;
#[cfg(not(target_os = "android"))]
mod microphone;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(any(target_os = "android", target_os = "ios"))]
use pomme_mods::NoPicker;
use pomme_mods::{AudioInput, CaptureBackend, Devices, FilePicker, Unavailable, VideoInput};

const WORKER_POLL: Duration = Duration::from_millis(50);

/// What the client hands the mod host.
pub fn devices() -> Devices {
    Devices {
        capture: Arc::new(HardwareCapture),
        picker: picker(),
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn picker() -> Arc<dyn FilePicker> {
    Arc::new(dialog::SystemDialog)
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn picker() -> Arc<dyn FilePicker> {
    Arc::new(NoPicker)
}

struct HardwareCapture;

impl CaptureBackend for HardwareCapture {
    fn open_audio(&self) -> Result<Box<dyn AudioInput>, Unavailable> {
        #[cfg(not(target_os = "android"))]
        return microphone::open();
        #[cfg(target_os = "android")]
        Err(Unavailable)
    }

    fn open_video(&self) -> Result<Box<dyn VideoInput>, Unavailable> {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        return camera::open();
        #[cfg(any(target_os = "android", target_os = "ios"))]
        Err(Unavailable)
    }
}

/// Whether a window system the dialogs and cameras can talk to is reachable;
/// a headless machine has none.
#[cfg(any(test, not(any(target_os = "android", target_os = "ios"))))]
fn session_available(has_var: impl Fn(&str) -> bool) -> bool {
    if cfg!(any(target_os = "windows", target_os = "macos")) {
        return true;
    }
    has_var("WAYLAND_DISPLAY") || has_var("DISPLAY")
}

#[cfg(any(test, not(any(target_os = "android", target_os = "ios"))))]
fn process_session_available() -> bool {
    session_available(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

/// A device thread runs until its owner drops it; the owner signals through
/// this flag and waits for the thread, which owns the non-`Send` handle.
struct DeviceThread {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl DeviceThread {
    fn spawn(name: &str, run: impl FnOnce(&AtomicBool) + Send + 'static) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || run(&flag))
            .ok()?;
        Some(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl DeviceThread {
    /// Lets the thread end by itself, for a device that did not open in time.
    fn detach(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread = None;
    }
}

impl Drop for DeviceThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Waits for a device thread to report whether the device opened.
fn await_open<T>(receiver: &Receiver<Option<T>>, timeout: Duration) -> Result<T, Unavailable> {
    let deadline = Instant::now() + timeout;
    loop {
        match receiver.recv_timeout(WORKER_POLL) {
            Ok(Some(value)) => return Ok(value),
            Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                return Err(Unavailable);
            }
            Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
            Err(RecvTimeoutError::Timeout) => return Err(Unavailable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linux_machine_needs_a_display_for_dialogs() {
        let with = |names: &'static [&'static str]| move |name: &str| names.contains(&name);
        if cfg!(any(target_os = "windows", target_os = "macos")) {
            assert!(session_available(with(&[])));
        } else {
            assert!(!session_available(with(&[])));
            assert!(session_available(with(&["DISPLAY"])));
            assert!(session_available(with(&["WAYLAND_DISPLAY"])));
        }
    }

    #[test]
    fn a_device_that_never_opens_is_unavailable() {
        let (sender, receiver) = std::sync::mpsc::channel::<Option<u8>>();
        sender.send(None).unwrap();
        assert!(await_open(&receiver, Duration::from_millis(200)).is_err());
        let (_held, receiver) = std::sync::mpsc::channel::<Option<u8>>();
        assert!(await_open(&receiver, Duration::from_millis(120)).is_err());
        let (sender, receiver) = std::sync::mpsc::channel();
        sender.send(Some(7u8)).unwrap();
        assert_eq!(await_open(&receiver, Duration::from_millis(200)), Ok(7));
    }

    #[test]
    fn dropping_the_owner_stops_and_joins_the_thread() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let thread = DeviceThread::spawn("test device", move |stop| {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(2));
            }
            let _ = sender.send(());
        })
        .unwrap();
        drop(thread);
        assert!(receiver.try_recv().is_ok());
    }
}
