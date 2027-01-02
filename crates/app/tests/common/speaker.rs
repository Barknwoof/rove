//! A sound device that plays when the test pulls. Each test file uses only part of it.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rove_app::{
    Granted, OutputBackend, OutputError, OutputStream, PcmFormat, PcmMut, Playback, Render,
    SampleKind,
};

pub type Held = Arc<Mutex<Option<Box<dyn Render>>>>;

/// A device that plays when the test pulls.
#[derive(Clone, Default)]
pub struct Speaker(pub Held);

struct Stream;

impl OutputBackend for Speaker {
    fn preferred_rate(&self) -> Option<u32> {
        None
    }

    fn open(
        &mut self,
        _want: PcmFormat,
        render: Box<dyn Render>,
    ) -> Result<Box<dyn OutputStream>, OutputError> {
        *self.0.lock().unwrap() = Some(render);
        Ok(Box::new(Stream))
    }
}

impl OutputStream for Stream {
    fn set_running(&mut self, _running: bool) -> Result<(), OutputError> {
        Ok(())
    }

    fn lost(&self) -> bool {
        false
    }

    fn granted(&self) -> Option<Granted> {
        Some(Granted {
            name: "Test speaker".to_owned(),
            sample: SampleKind::Int16,
            spread: false,
        })
    }
}

/// Pulls until the track named is playing.
pub fn hear(playback: &Playback, speaker: &Speaker, title: &str) {
    let start = Instant::now();
    while playback.now_playing().is_none_or(|now| now.title != title) {
        assert!(start.elapsed() < Duration::from_secs(10), "no {title}");
        if let Some(render) = speaker.0.lock().unwrap().as_mut() {
            render.render(PcmMut::I32(&mut [0; 64]));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
