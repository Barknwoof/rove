//! Streams of bytes, and the player that the fake pretends to control.

use std::sync::Arc;

use rove_provider::{
    ByteStream, ErrorKind, Fut, HandoffPlayer, ProviderError, Quality, StreamInfo, StreamRequest,
    StreamSource, StreamStart,
};
use rove_types::{ItemKey, ItemKind};

use super::{Call, FakeProvider, Script, follow};
use crate::clock::VirtualClock;

pub(super) struct Body {
    info: StreamInfo,
    bytes: Arc<[u8]>,
    at: usize,
    script: Script,
    clock: VirtualClock,
}

impl Body {
    pub(super) fn new(provider: &FakeProvider, info: StreamInfo, bytes: Arc<[u8]>) -> Self {
        Self {
            info,
            bytes,
            at: 0,
            script: provider.script.clone(),
            clock: provider.clock.clone(),
        }
    }
}

impl ByteStream for Body {
    fn info(&self) -> &StreamInfo {
        &self.info
    }

    fn read<'a>(&'a mut self, buf: &'a mut [u8]) -> Fut<'a, usize> {
        let step = follow(&self.script, &self.clock, Call::Read);
        Box::pin(async move {
            if step.await? {
                // A silent end, whatever length was announced.
                return Ok(0);
            }
            let rest = &self.bytes[self.at..];
            let count = buf.len().min(rest.len());
            buf[..count].copy_from_slice(&rest[..count]);
            self.at += count;
            Ok(count)
        })
    }
}

impl FakeProvider {
    fn known_track(&self, track: &ItemKey) -> Result<(), ProviderError> {
        let known = track.kind == ItemKind::Track && self.state().item(track).is_some();
        known.then_some(()).ok_or(ErrorKind::NotFound.into())
    }

    fn body(
        &self,
        track: &ItemKey,
        request: &StreamRequest,
        garbage: bool,
    ) -> Result<Body, ProviderError> {
        self.known_track(track)?;
        let state = self.state();
        let audio = state.library.audio.get(&track.remote_id);
        let audio = audio.ok_or(ErrorKind::NotFound)?;
        let real = u64::try_from(audio.len()).unwrap_or(u64::MAX);
        let transcoded = matches!(request.quality, Quality::Transcode { .. });
        let offset = match (&request.quality, request.start) {
            (Quality::Original, StreamStart::Byte(at)) if at <= real => at,
            // The "transcode" is the same bytes, entered at a place that depends on the time.
            (Quality::Transcode { .. }, StreamStart::Byte(0)) => 0,
            (Quality::Transcode { .. }, StreamStart::TimeMs(ms)) => ms.min(real),
            _ => return Err(ErrorKind::Unsupported.into()),
        };
        let offset = usize::try_from(offset).unwrap_or(usize::MAX);
        let info = StreamInfo {
            mime: Some("audio/flac".to_owned()),
            total_bytes: (!transcoded).then_some(real),
            start: request.start,
            ranged: !transcoded,
            transcoded,
        };
        // Garbage claims the start that was asked for and sends from the beginning.
        let offset = if garbage { 0 } else { offset };
        let bytes = Arc::from(&audio[offset..]);
        Ok(Body::new(self, info, bytes))
    }
}

impl StreamSource for FakeProvider {
    fn open<'a>(
        &'a self,
        track: &'a ItemKey,
        request: StreamRequest,
    ) -> Fut<'a, Box<dyn ByteStream>> {
        self.answer(Call::Open, move |garbage| {
            let body = self.body(track, &request, garbage)?;
            Ok(Box::new(body) as Box<dyn ByteStream>)
        })
    }
}

impl HandoffPlayer for FakeProvider {
    fn play<'a>(&'a self, track: &'a ItemKey) -> Fut<'a, ()> {
        self.answer(Call::HandoffPlay, move |garbage| {
            if garbage {
                return Ok(());
            }
            self.known_track(track)
        })
    }

    fn pause(&self) -> Fut<'_, ()> {
        self.answer(Call::HandoffPause, |_| Ok(()))
    }

    fn resume(&self) -> Fut<'_, ()> {
        self.answer(Call::HandoffResume, |_| Ok(()))
    }
}
