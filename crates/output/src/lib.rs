//! Desktop sound output through cpal, in shared mode (TD-008).
//!
//! A device that does not take a file's sample rate refuses it here, and the player then resamples.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{DeviceId, ErrorKind, OutputCallbackInfo, SampleFormat, SupportedStreamConfig};
use rove_audio::{
    DeviceInfo, Dither, Granted, OutputBackend, OutputError, OutputStream, PcmFormat, PcmMut,
    Render, SampleKind,
};

/// Samples converted at a time for a device that only takes 16 bits.
const SCRATCH: usize = 1024;

#[derive(Default)]
pub struct DesktopOutput {
    chosen: Option<String>,
}

/// The devices there are to play on, one for each name. It can take a moment.
pub fn devices() -> Vec<DeviceInfo> {
    let Ok(found) = cpal::default_host().output_devices() else {
        return Vec::new();
    };
    let mut devices: Vec<DeviceInfo> = Vec::new();
    for device in found {
        let (Ok(id), Ok(description)) = (device.id(), device.description()) else {
            continue;
        };
        let name = description.name().to_owned();
        if devices.iter().all(|other| other.name != name) {
            devices.push(DeviceInfo {
                id: id.to_string(),
                name,
            });
        }
    }
    devices
}

impl DesktopOutput {
    fn device(&self) -> Option<cpal::Device> {
        let host = cpal::default_host();
        self.chosen
            .as_deref()
            .and_then(|id| id.parse::<DeviceId>().ok())
            .and_then(|id| host.device_by_id(&id))
            .or_else(|| host.default_output_device())
    }
}

struct Stream {
    stream: cpal::Stream,
    lost: Arc<AtomicBool>,
    latency: Latency,
    granted: Granted,
}

/// How long the samples of the last callback wait before they are heard, in microseconds.
#[derive(Clone, Default)]
struct Latency(Arc<AtomicU64>);

impl Latency {
    /// Called on the real-time thread.
    fn note(&self, info: &OutputCallbackInfo) {
        let time = info.timestamp();
        let wait = time.playback.duration_since(time.callback).as_micros();
        self.0
            .store(u64::try_from(wait).unwrap_or(u64::MAX), Ordering::Relaxed);
    }
}

impl OutputStream for Stream {
    fn set_running(&mut self, running: bool) -> Result<(), OutputError> {
        let done = if running {
            self.stream.play()
        } else {
            self.stream.pause()
        };
        done.map_err(|_| OutputError::Failed)
    }

    fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    fn latency(&self) -> Duration {
        Duration::from_micros(self.latency.0.load(Ordering::Relaxed))
    }

    fn granted(&self) -> Option<Granted> {
        Some(self.granted.clone())
    }
}

/// Whether the stream plays nothing more after this error. On Windows cpal gives up after nearly every one.
fn ends_stream(error: ErrorKind, windows: bool) -> bool {
    match error {
        ErrorKind::DeviceNotAvailable
        | ErrorKind::StreamInvalidated
        | ErrorKind::HostUnavailable => true,
        ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => false,
        _ => windows,
    }
}

/// The best sample type the device offers for this rate and channel count.
fn config(device: &cpal::Device, format: PcmFormat) -> Option<SupportedStreamConfig> {
    let rank = |sample: SampleFormat| match sample {
        SampleFormat::I32 => 0,
        SampleFormat::F32 => 1,
        SampleFormat::I16 => 2,
        _ => 3,
    };
    device
        .supported_output_configs()
        .ok()?
        .filter(|range| range.channels() == format.channels && rank(range.sample_format()) < 3)
        .filter_map(|range| range.try_with_sample_rate(format.sample_rate_hz))
        .min_by_key(|config| rank(config.sample_format()))
}

/// The same, with whether mono has to go to both channels of a device without a mono mode.
fn config_or_spread(
    device: &cpal::Device,
    format: PcmFormat,
) -> Option<(SupportedStreamConfig, bool)> {
    if let Some(found) = config(device, format) {
        return Some((found, false));
    }
    let stereo = PcmFormat {
        channels: 2,
        ..format
    };
    (format.channels == 1)
        .then(|| config(device, stereo))
        .flatten()
        .map(|found| (found, true))
}

impl OutputBackend for DesktopOutput {
    fn choose(&mut self, id: Option<&str>) {
        self.chosen = id.map(str::to_owned);
    }

    fn preferred_rate(&self) -> Option<u32> {
        let device = self.device()?;
        Some(device.default_output_config().ok()?.sample_rate())
    }

    fn takes(&self, format: PcmFormat) -> bool {
        let Some(device) = self.device() else {
            return true;
        };
        // A device that Rove holds alone cannot be asked while it plays.
        device.supported_output_configs().is_err() || config_or_spread(&device, format).is_some()
    }

    fn open(
        &mut self,
        want: PcmFormat,
        mut render: Box<dyn Render>,
    ) -> Result<Box<dyn OutputStream>, OutputError> {
        let device = self.device().ok_or(OutputError::NoDevice)?;
        let (supported, spread) = config_or_spread(&device, want).ok_or_else(|| {
            // A device that does not even say what it takes is no fault of the track.
            match device.supported_output_configs() {
                Ok(_) => OutputError::Unsupported,
                Err(_) => OutputError::Failed,
            }
        })?;
        let latency = Latency::default();
        let noted = latency.clone();
        let lost = Arc::new(AtomicBool::new(false));
        let gone = Arc::clone(&lost);
        let on_error = move |error: cpal::Error| {
            if ends_stream(error.kind(), cfg!(windows)) {
                gone.store(true, Ordering::Relaxed);
            }
        };
        let shape = supported.config();
        let built = match supported.sample_format() {
            SampleFormat::F32 => device.build_output_stream(
                shape,
                move |out: &mut [f32], info| {
                    noted.note(info);
                    if spread {
                        let frames = out.len() / 2;
                        render.render(PcmMut::F32(&mut out[..frames]));
                        spread_mono(out);
                    } else {
                        render.render(PcmMut::F32(out));
                    }
                },
                on_error,
                None,
            ),
            SampleFormat::I32 => device.build_output_stream(
                shape,
                move |out: &mut [i32], info| {
                    noted.note(info);
                    if spread {
                        let frames = out.len() / 2;
                        render.render(PcmMut::I32(&mut out[..frames]));
                        spread_mono(out);
                    } else {
                        render.render(PcmMut::I32(out));
                    }
                },
                on_error,
                None,
            ),
            SampleFormat::I16 => device.build_output_stream(
                shape,
                {
                    let mut dither = Dither::default();
                    move |out: &mut [i16], info| {
                        noted.note(info);
                        let mut scratch = [0; SCRATCH];
                        let channels = usize::from(want.channels);
                        let step = SCRATCH / channels * channels * if spread { 2 } else { 1 };
                        for part in out.chunks_mut(step) {
                            let count = if spread { part.len() / 2 } else { part.len() };
                            render.render(PcmMut::I32(&mut scratch[..count]));
                            for (to, from) in part.iter_mut().zip(&scratch[..count]) {
                                *to = dither.to_i16(*from);
                            }
                            if spread {
                                spread_mono(part);
                            }
                        }
                    }
                },
                on_error,
                None,
            ),
            _ => return Err(OutputError::Unsupported),
        };
        let stream = built.map_err(|_| OutputError::Failed)?;
        let granted = Granted {
            name: device
                .description()
                .map(|description| description.name().to_owned())
                .unwrap_or_default(),
            sample: match supported.sample_format() {
                SampleFormat::F32 => SampleKind::Float32,
                SampleFormat::I16 => SampleKind::Int16,
                _ => SampleKind::Int32,
            },
            spread,
        };
        Ok(Box::new(Stream {
            stream,
            lost,
            latency,
            granted,
        }))
    }
}

/// Turns mono samples in the first half of `out` into stereo pairs across all of it.
fn spread_mono<S: Copy>(out: &mut [S]) {
    for frame in (0..out.len() / 2).rev() {
        let sample = out[frame];
        out[frame * 2] = sample;
        out[frame * 2 + 1] = sample;
    }
}

#[cfg(test)]
mod tests {
    use super::{ErrorKind, ends_stream, spread_mono};

    #[test]
    fn mono_is_spread_over_both_channels() {
        let mut out = [1, 2, 3, 0, 0, 0];
        spread_mono(&mut out);
        assert_eq!(out, [1, 1, 2, 2, 3, 3]);
    }

    #[test]
    fn a_stream_that_has_stopped_is_told_from_one_that_stuttered() {
        for windows in [false, true] {
            assert!(ends_stream(ErrorKind::DeviceNotAvailable, windows));
            assert!(ends_stream(ErrorKind::HostUnavailable, windows));
            assert!(!ends_stream(ErrorKind::Xrun, windows));
            assert!(!ends_stream(ErrorKind::DeviceChanged, windows));
            assert_eq!(ends_stream(ErrorKind::BackendError, windows), windows);
        }
    }
}
