use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::sleep;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat, SizedSample, Stream, StreamConfig};
use pomme_mods::{AudioFormat, AudioInput, Unavailable};

use super::{DeviceThread, WORKER_POLL, await_open};

const OPEN_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BUFFERED: Duration = Duration::from_secs(2);

/// The samples the device recorded that the mod has not read; the oldest go
/// when the mod does not keep up.
struct Recording {
    samples: Mutex<VecDeque<i16>>,
    capacity: usize,
}

impl Recording {
    fn new(format: AudioFormat) -> Self {
        let per_second = format.sample_rate as usize * format.channels as usize;
        Self {
            samples: Mutex::new(VecDeque::new()),
            capacity: per_second * MAX_BUFFERED.as_secs() as usize,
        }
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<i16>> {
        self.samples.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn record<T: Sample>(&self, data: &[T])
    where
        i16: cpal::FromSample<T>,
    {
        let mut samples = self.lock();
        samples.extend(data.iter().map(|&sample| i16::from_sample(sample)));
        let excess = samples.len().saturating_sub(self.capacity);
        samples.drain(..excess);
    }

    fn take(&self, max: usize) -> Vec<i16> {
        let mut samples = self.lock();
        let count = samples.len().min(max);
        samples.drain(..count).collect()
    }
}

struct Microphone {
    format: AudioFormat,
    recording: Arc<Recording>,
    _device: DeviceThread,
}

impl AudioInput for Microphone {
    fn format(&self) -> AudioFormat {
        self.format
    }

    fn read(&mut self, max_samples: usize) -> Vec<i16> {
        self.recording.take(max_samples)
    }
}

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    recording: &Arc<Recording>,
) -> Option<Stream>
where
    T: SizedSample,
    i16: cpal::FromSample<T>,
{
    let recording = Arc::clone(recording);
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| recording.record(data),
            |error| tracing::warn!(%error, "microphone stream error"),
            None,
        )
        .ok()
}

fn start() -> Option<(Stream, Arc<Recording>, AudioFormat)> {
    let device = cpal::default_host().default_input_device()?;
    let supported = device.default_input_config().ok()?;
    let format = AudioFormat {
        sample_rate: supported.sample_rate(),
        channels: u32::from(supported.channels()),
    };
    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let recording = Arc::new(Recording::new(format));
    let stream = match sample_format {
        SampleFormat::I8 => build::<i8>(&device, config, &recording),
        SampleFormat::I16 => build::<i16>(&device, config, &recording),
        SampleFormat::I32 => build::<i32>(&device, config, &recording),
        SampleFormat::U8 => build::<u8>(&device, config, &recording),
        SampleFormat::U16 => build::<u16>(&device, config, &recording),
        SampleFormat::U32 => build::<u32>(&device, config, &recording),
        SampleFormat::F32 => build::<f32>(&device, config, &recording),
        SampleFormat::F64 => build::<f64>(&device, config, &recording),
        _ => None,
    }?;
    stream.play().ok()?;
    Some((stream, recording, format))
}

/// Opens the default input device. The stream lives on its own thread (it is
/// not `Send` on every platform) and ends when the returned input is dropped.
pub(super) fn open() -> Result<Box<dyn AudioInput>, Unavailable> {
    let (sender, receiver) = mpsc::channel();
    let device = DeviceThread::spawn("Pomme mod microphone", move |stop| {
        let Some((stream, recording, format)) = start() else {
            let _ = sender.send(None);
            return;
        };
        let _ = sender.send(Some((recording, format)));
        while !stop.load(Ordering::Relaxed) {
            sleep(WORKER_POLL);
        }
        drop(stream);
    })
    .ok_or(Unavailable)?;
    match await_open(&receiver, OPEN_TIMEOUT) {
        Ok((recording, format)) => Ok(Box::new(Microphone {
            format,
            recording,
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

    fn recording(rate: u32, channels: u32) -> Recording {
        Recording::new(AudioFormat {
            sample_rate: rate,
            channels,
        })
    }

    #[test]
    fn float_samples_become_16_bit_and_come_out_in_order() {
        let recording = recording(8_000, 1);
        recording.record(&[0.0f32, 1.0, -1.0, 0.5]);
        let read = recording.take(10);
        assert_eq!(read.len(), 4);
        assert_eq!(read[0], 0);
        assert!(read[1] >= i16::MAX - 1);
        assert!(read[2] <= i16::MIN + 1);
        assert!((read[3] - 16_384).abs() <= 1);
        assert!(recording.take(10).is_empty());
    }

    #[test]
    fn unsigned_samples_are_centred() {
        let recording = recording(8_000, 1);
        recording.record(&[u8::MAX / 2 + 1, 0u8]);
        let read = recording.take(2);
        assert!(read[0].abs() <= 256);
        assert!(read[1] <= i16::MIN + 256);
    }

    #[test]
    fn a_read_takes_at_most_what_was_asked() {
        let recording = recording(8_000, 1);
        recording.record(&[1i16, 2, 3, 4, 5]);
        assert_eq!(recording.take(2), [1, 2]);
        assert_eq!(recording.take(10), [3, 4, 5]);
    }

    #[test]
    fn a_mod_that_never_reads_loses_the_oldest_samples() {
        let recording = recording(100, 2);
        assert_eq!(recording.capacity, 400);
        recording.record(&vec![1i16; 400]);
        recording.record(&[2i16; 100]);
        let read = recording.take(1_000);
        assert_eq!(read.len(), 400);
        assert_eq!(read[299], 1);
        assert_eq!(read[300], 2);
    }
}
