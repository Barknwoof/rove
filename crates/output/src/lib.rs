//! Desktop sound output through cpal, in shared mode (TD-008).
//!
//! A device that does not take a file's sample rate refuses it here, and the player then resamples.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{DeviceId, ErrorKind, SampleFormat, SupportedStreamConfig};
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
    granted: Granted,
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

    fn granted(&self) -> Option<Granted> {
        Some(self.granted.clone())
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

impl OutputBackend for DesktopOutput {
    fn choose(&mut self, id: Option<&str>) {
        self.chosen = id.map(str::to_owned);
    }

    fn preferred_rate(&self) -> Option<u32> {
        let device = self.device()?;
        Some(device.default_output_config().ok()?.sample_rate())
    }

    fn open(
        &mut self,
        want: PcmFormat,
        mut render: Box<dyn Render>,
    ) -> Result<Box<dyn OutputStream>, OutputError> {
        let device = self.device().ok_or(OutputError::NoDevice)?;
        // A device without a mono mode gets the one channel on both of its two.
        let (supported, spread) = match config(&device, want) {
            Some(found) => (found, false),
            None if want.channels == 1 => {
                let stereo = PcmFormat {
                    channels: 2,
                    ..want
                };
                (
                    config(&device, stereo).ok_or(OutputError::Unsupported)?,
                    true,
                )
            }
            None => return Err(OutputError::Unsupported),
        };
        let lost = Arc::new(AtomicBool::new(false));
        let gone = Arc::clone(&lost);
        let on_error = move |error: cpal::Error| {
            if matches!(
                error.kind(),
                ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated
            ) {
                gone.store(true, Ordering::Relaxed);
            }
        };
        let shape = supported.config();
        let built = match supported.sample_format() {
            SampleFormat::F32 => device.build_output_stream(
                shape,
                move |out: &mut [f32], _| {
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
                move |out: &mut [i32], _| {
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
                    move |out: &mut [i16], _| {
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
    use super::spread_mono;

    #[test]
    fn mono_is_spread_over_both_channels() {
        let mut out = [1, 2, 3, 0, 0, 0];
        spread_mono(&mut out);
        assert_eq!(out, [1, 1, 2, 2, 3, 3]);
    }
}
