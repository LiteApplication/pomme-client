use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::sleep;
use std::time::Duration;

use nokhwa::pixel_format::RgbAFormat;
use nokhwa::utils::{ApiBackend, CameraFormat, FrameFormat, RequestedFormat, RequestedFormatType};
use nokhwa::{Camera, query};
use pomme_mods::{Unavailable, VideoFormat, VideoFrame, VideoInput};

use super::{DeviceThread, await_open};

const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
const WANTED_WIDTH: u32 = 640;
const WANTED_HEIGHT: u32 = 480;
const WANTED_FPS: u32 = 30;
const FAILED_FRAME_PAUSE: Duration = Duration::from_millis(20);

/// The newest frame the camera produced that the mod has not read.
#[derive(Default)]
struct Latest(Mutex<Option<VideoFrame>>);

impl Latest {
    fn lock(&self) -> MutexGuard<'_, Option<VideoFrame>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn put(&self, frame: VideoFrame) {
        *self.lock() = Some(frame);
    }

    fn take(&self) -> Option<VideoFrame> {
        self.lock().take()
    }
}

struct Webcam {
    format: VideoFormat,
    latest: Arc<Latest>,
    _device: DeviceThread,
}

impl VideoInput for Webcam {
    fn format(&self) -> VideoFormat {
        self.format
    }

    fn read(&mut self) -> Option<VideoFrame> {
        self.latest.take()
    }
}

fn start() -> Option<(Camera, VideoFormat)> {
    #[cfg(target_os = "macos")]
    {
        nokhwa::nokhwa_initialize(|_| {});
        if !nokhwa::nokhwa_check() {
            return None;
        }
    }
    let cameras = query(ApiBackend::Auto).ok()?;
    let index = cameras.first()?.index().clone();
    let wanted =
        CameraFormat::new_from(WANTED_WIDTH, WANTED_HEIGHT, FrameFormat::MJPEG, WANTED_FPS);
    let requested = RequestedFormat::new::<RgbAFormat>(RequestedFormatType::Closest(wanted));
    let mut camera = Camera::new(index, requested).ok()?;
    camera.open_stream().ok()?;
    let format = camera.camera_format();
    let resolution = format.resolution();
    Some((
        camera,
        VideoFormat {
            width: resolution.width(),
            height: resolution.height(),
            fps: format.frame_rate(),
        },
    ))
}

fn next_frame(camera: &mut Camera) -> Option<VideoFrame> {
    let image = camera.frame().ok()?.decode_image::<RgbAFormat>().ok()?;
    Some(VideoFrame {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

/// Opens the first camera. It lives on its own thread (nokhwa cameras are not
/// `Send` on every platform) and stops when the returned input is dropped.
pub(super) fn open() -> Result<Box<dyn VideoInput>, Unavailable> {
    let latest = Arc::new(Latest::default());
    let shared = Arc::clone(&latest);
    let (sender, receiver) = mpsc::channel();
    let device = DeviceThread::spawn("Pomme mod camera", move |stop| {
        let Some((mut camera, format)) = start() else {
            let _ = sender.send(None);
            return;
        };
        let _ = sender.send(Some(format));
        while !stop.load(Ordering::Relaxed) {
            match next_frame(&mut camera) {
                Some(frame) => shared.put(frame),
                None => sleep(FAILED_FRAME_PAUSE),
            }
        }
        let _ = camera.stop_stream();
    })
    .ok_or(Unavailable)?;
    match await_open(&receiver, OPEN_TIMEOUT) {
        Ok(format) => Ok(Box::new(Webcam {
            format,
            latest,
            _device: device,
        })),
        Err(unavailable) => {
            device.detach();
            Err(unavailable)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(shade: u8) -> VideoFrame {
        VideoFrame {
            width: 1,
            height: 1,
            rgba: vec![shade; 4],
        }
    }

    #[test]
    fn only_the_newest_frame_is_kept_and_a_frame_is_read_once() {
        let latest = Latest::default();
        assert!(latest.take().is_none());
        latest.put(frame(1));
        latest.put(frame(2));
        assert_eq!(latest.take(), Some(frame(2)));
        assert!(latest.take().is_none());
    }
}
