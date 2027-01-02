//! A virtual device that plays only when the test says so, and the sound files of `rove-audio`.
#![allow(dead_code)]

use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rove_audio::{Decoder, OutputBackend, OutputError, OutputStream, PcmFormat, PcmMut, Render};

#[derive(Default)]
pub struct Device {
    pub render: Option<Box<dyn Render>>,
    pub running: bool,
    pub lost: bool,
    /// The only rate the device takes, if it is particular.
    pub only_rate: Option<u32>,
    /// The only channel count the device takes, if it is particular.
    pub only_channels: Option<u16>,
    /// What opening the device answers instead.
    pub fault: Option<OutputError>,
    pub opened: Vec<PcmFormat>,
    pub chosen: Option<String>,
    pub played: Vec<i32>,
    pub latency: Duration,
    /// Silent samples since the last audio.
    pub silence: usize,
    /// What `silence` was each time the device was opened.
    pub silence_at_open: Vec<usize>,
}

#[derive(Clone, Default)]
pub struct Virtual(pub Arc<Mutex<Device>>);

struct Stream(Virtual);

impl OutputBackend for Virtual {
    fn choose(&mut self, id: Option<&str>) {
        self.0.lock().unwrap().chosen = id.map(str::to_owned);
    }

    fn preferred_rate(&self) -> Option<u32> {
        self.0.lock().unwrap().only_rate
    }

    fn takes(&self, format: PcmFormat) -> bool {
        let only = self.0.lock().unwrap().only_rate;
        only.is_none_or(|rate| rate == format.sample_rate_hz)
    }

    fn open(
        &mut self,
        want: PcmFormat,
        render: Box<dyn Render>,
    ) -> Result<Box<dyn OutputStream>, OutputError> {
        let mut device = self.0.lock().unwrap();
        if let Some(fault) = device.fault {
            return Err(fault);
        }
        if (device.only_rate).is_some_and(|rate| rate != want.sample_rate_hz)
            || (device.only_channels).is_some_and(|channels| channels != want.channels)
        {
            return Err(OutputError::Unsupported);
        }
        device.render = Some(render);
        device.lost = false;
        device.opened.push(want);
        let silence = device.silence;
        device.silence_at_open.push(silence);
        Ok(Box::new(Stream(self.clone())))
    }
}

impl OutputStream for Stream {
    fn set_running(&mut self, running: bool) -> Result<(), OutputError> {
        self.0.0.lock().unwrap().running = running;
        Ok(())
    }

    fn lost(&self) -> bool {
        self.0.0.lock().unwrap().lost
    }

    fn latency(&self) -> Duration {
        self.0.0.lock().unwrap().latency
    }
}

impl Virtual {
    /// The device asks for one buffer of 256 samples, and only the audio in it is kept.
    pub fn pull(&self) {
        let mut device = self.0.lock().unwrap();
        if !device.running {
            return;
        }
        let channels = usize::from(device.opened.last().unwrap().channels);
        let mut buffer = [0; 256];
        let frames = device
            .render
            .as_mut()
            .unwrap()
            .render(PcmMut::I32(&mut buffer));
        device
            .played
            .extend_from_slice(&buffer[..frames * channels]);
        if frames > 0 {
            device.silence = 0;
        }
        device.silence += buffer.len() - frames * channels;
    }

    pub fn played(&self) -> Vec<i32> {
        self.0.lock().unwrap().played.clone()
    }
}

pub fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../audio/tests/fixtures")
        .join(name)
}

pub fn decoded(name: &str) -> Vec<i32> {
    let mut decoder = Decoder::open(Box::new(File::open(path(name)).unwrap())).unwrap();
    let (mut all, mut block) = (Vec::new(), Vec::new());
    while decoder.next_block(&mut block).unwrap() {
        all.extend_from_slice(&block);
    }
    all
}
