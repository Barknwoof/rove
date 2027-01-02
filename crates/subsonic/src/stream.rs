//! Music and images as bytes.

use rove_net::Body;
use rove_provider::{
    ByteStream, ErrorKind, Fut, ProviderError, Quality, StreamInfo, StreamRequest, StreamSource,
    StreamStart,
};
use rove_types::{ItemKey, ItemKind};

use crate::SubsonicProvider;
use crate::client::from_net;

pub(crate) struct FileStream {
    info: StreamInfo,
    body: Body,
}

impl FileStream {
    /// A stored file, which begins where the server says.
    pub(crate) fn original(body: Body) -> Self {
        let ranges = body.header("accept-ranges");
        let ranges = ranges.is_some_and(|unit| unit.trim().eq_ignore_ascii_case("bytes"));
        Self {
            info: StreamInfo {
                mime: body.content_type().map(str::to_owned),
                total_bytes: body.total_bytes(),
                start: StreamStart::Byte(body.start()),
                ranged: ranges || body.is_partial(),
                transcoded: false,
            },
            body,
        }
    }

    fn transcoded(body: Body, start_ms: u64) -> Self {
        let mut stream = Self::original(body);
        stream.info = StreamInfo {
            // Known once the server has the finished file, but then it counts from `start`.
            total_bytes: stream.info.total_bytes.filter(|_| start_ms == 0),
            start: StreamStart::TimeMs(start_ms),
            ranged: false,
            transcoded: true,
            ..stream.info
        };
        stream
    }
}

impl ByteStream for FileStream {
    fn info(&self) -> &StreamInfo {
        &self.info
    }

    fn read<'a>(&'a mut self, buf: &'a mut [u8]) -> Fut<'a, usize> {
        Box::pin(async move { self.body.read(buf).await.map_err(from_net) })
    }
}

fn unsupported(detail: &str) -> ProviderError {
    ProviderError::new(ErrorKind::Unsupported, detail)
}

impl SubsonicProvider {
    async fn open_track(
        &self,
        track: &ItemKey,
        request: StreamRequest,
    ) -> Result<Box<dyn ByteStream>, ProviderError> {
        self.check_key(track)?;
        if track.kind != ItemKind::Track {
            return Err(ErrorKind::NotFound.into());
        }
        match (request.quality, request.start) {
            (Quality::Original, StreamStart::Byte(start)) => self.open_original(track, start).await,
            (Quality::Original, StreamStart::TimeMs(0)) => self.open_original(track, 0).await,
            (Quality::Original, StreamStart::TimeMs(_)) => {
                Err(unsupported("a stored file is entered at a byte"))
            }
            (Quality::Transcode { codec, max_kbps }, start) => {
                let (StreamStart::TimeMs(start) | StreamStart::Byte(start @ 0)) = start else {
                    return Err(unsupported("a transcode is entered at a time"));
                };
                self.open_transcode(track, &codec, max_kbps, start).await
            }
        }
    }

    async fn open_original(
        &self,
        track: &ItemKey,
        start: u64,
    ) -> Result<Box<dyn ByteStream>, ProviderError> {
        let parameters = [("id", &*track.remote_id), ("format", "raw")];
        let from_start = |request: rove_net::Request| match start {
            0 => request,
            start => request.range(start, None),
        };
        let body = self.client.open("stream", &parameters, from_start).await?;
        Ok(Box::new(FileStream::original(body)))
    }

    async fn open_transcode(
        &self,
        track: &ItemKey,
        codec: &str,
        max_kbps: u32,
        start_ms: u64,
    ) -> Result<Box<dyn ByteStream>, ProviderError> {
        // The API counts whole seconds. Rounding down repeats a little instead of skipping it.
        let seconds = start_ms / 1000;
        let offset = seconds.to_string();
        let rate = max_kbps.to_string();
        let mut parameters = vec![
            ("id", &*track.remote_id),
            ("format", codec),
            ("maxBitRate", &*rate),
        ];
        if seconds > 0 {
            let server = self.client.server().await?;
            if !server.capabilities.supports("transcodeOffset", 1) {
                return Err(unsupported("no start within a transcode"));
            }
            parameters.push(("timeOffset", &*offset));
        }
        let body = self.client.open("stream", &parameters, |r| r).await?;
        // A server sends the stored file if that is good enough already, always from its beginning and
        // without a word. Only the length gives it away. A running transcode has none.
        if let Some(total) = body.total_bytes() {
            let id = [("id", &*track.remote_id)];
            let song = self.client.call("getSong", &id).await?.song;
            let size = song.and_then(|song| u64::try_from(song.size?).ok());
            if size == Some(total) {
                return Ok(Box::new(FileStream::original(body)));
            }
        }
        Ok(Box::new(FileStream::transcoded(body, seconds * 1000)))
    }
}

impl StreamSource for SubsonicProvider {
    fn open<'a>(
        &'a self,
        track: &'a ItemKey,
        request: StreamRequest,
    ) -> Fut<'a, Box<dyn ByteStream>> {
        Box::pin(self.open_track(track, request))
    }
}
