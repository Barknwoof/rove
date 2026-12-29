//! Streams and handoff players.

use rove_provider::{
    ByteStream, ErrorKind, HandoffPlayer, Playback, Quality, StreamRequest, StreamSource,
    StreamStart,
};
use rove_types::{ItemKey, ItemKind};

use super::{Found, Suite};

const STREAM: &str = "stream";
const HANDOFF: &str = "handoff";

fn original(start: u64) -> StreamRequest {
    StreamRequest {
        start: StreamStart::Byte(start),
        quality: Quality::Original,
    }
}

impl Suite<'_> {
    pub(super) async fn playback(&mut self, found: &Found) {
        let Some(track) = found.first(ItemKind::Track) else {
            return self.skip(STREAM, "the library has no track");
        };
        match self.provider.playback() {
            Playback::Stream(source) => self.stream(source, track).await,
            Playback::Handoff(player) => self.handoff(player, track).await,
        }
    }

    async fn stream(&mut self, source: &dyn StreamSource, track: &ItemKey) {
        let foreign = source.open(&self.foreign(track), original(0)).await;
        self.failed(
            STREAM,
            "a track of another source",
            ErrorKind::NotFound,
            foreign,
        );
        let missing = self.missing(ItemKind::Track);
        let missing = source.open(&missing, original(0)).await;
        self.failed(STREAM, "a missing track", ErrorKind::NotFound, missing);

        let answer = source.open(track, original(0)).await;
        let Some(mut body) = self.succeeded(STREAM, "a known track", answer) else {
            return;
        };
        let info = body.info().clone();
        self.require(!info.transcoded, STREAM, "the original is transcoded");
        self.require(
            info.start == StreamStart::Byte(0),
            STREAM,
            "a stream from the beginning starts elsewhere",
        );
        let Some(whole) = self.read_all(STREAM, body.as_mut()).await else {
            return;
        };
        self.require(!whole.is_empty(), STREAM, "a track is empty");

        let middle = whole.len() / 3;
        let request = original(u64::try_from(middle).unwrap_or(0));
        let answer = source.open(track, request.clone()).await;
        let Some(mut body) = self.succeeded(STREAM, "a start in the middle", answer) else {
            return;
        };
        let start = body.info().start;
        self.require(
            !info.ranged || start == request.start,
            STREAM,
            "a ranged stream ignores the start",
        );
        let Some(rest) = self.read_all(STREAM, body.as_mut()).await else {
            return;
        };
        // The bytes must fit the start that the stream claims, not the one that was asked for.
        let expected = match start {
            StreamStart::Byte(at) => usize::try_from(at).ok().and_then(|at| whole.get(at..)),
            StreamStart::TimeMs(_) => None,
        };
        self.require(
            expected == Some(rest.as_slice()),
            STREAM,
            "the bytes do not belong to the start that the stream names",
        );
    }

    /// Reads to the end in uneven steps and compares the length with the announced one. `None`
    /// means that a rule was broken on the way.
    pub(super) async fn read_all(
        &mut self,
        part: &'static str,
        body: &mut dyn ByteStream,
    ) -> Option<Vec<u8>> {
        let info = body.info().clone();
        let nothing = body.read(&mut []).await;
        if self.succeeded(part, "reading into an empty buffer", nothing)? != 0 {
            self.broken(part, "reading into an empty buffer gave bytes");
            return None;
        }
        let mut bytes = Vec::new();
        let mut buf = vec![0; 64 * 1024];
        for step in 0_usize.. {
            // Starts small, because the first bytes are where an off-by-one hides.
            let size = [1, 7, 1_024].get(step).copied().unwrap_or(buf.len());
            let count = body.read(&mut buf[..size]).await;
            let count = self.succeeded(part, "read", count)?;
            if count > size {
                self.broken(part, "read claims more bytes than the buffer holds");
                return None;
            }
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&buf[..count]);
            if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > self.options.max_body {
                self.broken(part, "a body does not end");
                return None;
            }
        }
        let after = body.read(&mut buf).await;
        if self.succeeded(part, "reading after the end", after)? != 0 {
            self.broken(part, "bytes come after the end");
        }
        if let (Some(total), StreamStart::Byte(start)) = (info.total_bytes, info.start) {
            let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
            if start.checked_add(length) != Some(total) {
                self.broken(part, "a body has another length than announced");
                return None;
            }
        }
        Some(bytes)
    }

    async fn handoff(&mut self, player: &dyn HandoffPlayer, track: &ItemKey) {
        let foreign = player.play(&self.foreign(track)).await;
        self.failed(
            HANDOFF,
            "a track of another source",
            ErrorKind::NotFound,
            foreign,
        );
        if !self.options.writes {
            return self.skip(HANDOFF, "playing needs `writes`");
        }
        self.succeeded(HANDOFF, "play", player.play(track).await);
        self.succeeded(HANDOFF, "pause", player.pause().await);
        self.succeeded(HANDOFF, "resume", player.resume().await);
        self.succeeded(HANDOFF, "pause", player.pause().await);
    }
}
