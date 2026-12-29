//! Implements the whole contract in memory, to prove that it is usable as `dyn` without a runtime.

#![allow(clippy::unwrap_used)]

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use rove_provider::*;
use rove_types::{ArtworkRef, Capability, Item, ItemKey, ItemKind, RoveError, SourceId, Track};

/// Enough for futures that never wait.
fn now<T>(future: impl Future<Output = T>) -> T {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("the fake never waits"),
    }
}

struct Memory {
    descriptor: Descriptor,
    audio: Vec<u8>,
}

struct Body {
    info: StreamInfo,
    rest: Vec<u8>,
}

impl ByteStream for Body {
    fn info(&self) -> &StreamInfo {
        &self.info
    }

    fn read<'a>(&'a mut self, buf: &'a mut [u8]) -> Fut<'a, usize> {
        Box::pin(async move {
            let n = buf.len().min(self.rest.len());
            buf[..n].copy_from_slice(&self.rest[..n]);
            self.rest.drain(..n);
            Ok(n)
        })
    }
}

impl Memory {
    fn track(&self) -> Track {
        let key = ItemKey::new(self.descriptor.source.clone(), ItemKind::Track, "1");
        Track::new(key, "Title", "Artist")
    }
}

impl Provider for Memory {
    fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }

    fn probe(&self) -> Fut<'_, Capabilities> {
        Box::pin(async {
            let extension = Capability {
                name: "songLyrics".into(),
                versions: vec![1],
            };
            Ok(Capabilities {
                server: None,
                extensions: vec![extension],
            })
        })
    }

    fn catalogue(&self) -> &dyn Catalogue {
        self
    }

    fn playback(&self) -> Playback<'_> {
        Playback::Stream(self)
    }

    fn features(&self) -> Features<'_> {
        Features {
            search: Some(self),
            ..Features::default()
        }
    }
}

impl Catalogue for Memory {
    fn changes(&self, _after: Option<Cursor>, _limit: u32) -> Fut<'_, ChangeBatch> {
        Box::pin(async {
            Ok(ChangeBatch {
                scan: ScanKind::Full,
                items: vec![Item::Track(Box::new(self.track()))],
                removed: Vec::new(),
                next: Cursor("end".to_owned()),
                more: false,
            })
        })
    }

    fn item<'a>(&'a self, key: &'a ItemKey) -> Fut<'a, Item> {
        Box::pin(async move {
            let track = self.track();
            if *key == track.key {
                Ok(Item::Track(Box::new(track)))
            } else {
                Err(ErrorKind::NotFound.into())
            }
        })
    }

    fn artwork<'a>(
        &'a self,
        _artwork: &'a ArtworkRef,
        _max_px: Option<u32>,
    ) -> Fut<'a, Box<dyn ByteStream>> {
        Box::pin(async { Err(ErrorKind::NotFound.into()) })
    }
}

impl StreamSource for Memory {
    fn open<'a>(
        &'a self,
        _track: &'a ItemKey,
        request: StreamRequest,
    ) -> Fut<'a, Box<dyn ByteStream>> {
        Box::pin(async move {
            let StreamStart::Byte(offset) = request.start else {
                return Err(ProviderError::new(ErrorKind::Unsupported, "no transcoding"));
            };
            let body = Body {
                info: StreamInfo {
                    mime: None,
                    total_bytes: Some(self.audio.len() as u64),
                    start: request.start,
                    ranged: true,
                    transcoded: false,
                },
                rest: self.audio[offset as usize..].to_vec(),
            };
            Ok(Box::new(body) as Box<dyn ByteStream>)
        })
    }
}

impl Search for Memory {
    fn search<'a>(&'a self, text: &'a str, limits: SearchLimits) -> Fut<'a, SearchHits> {
        Box::pin(async move {
            let mut tracks = vec![self.track()];
            tracks.retain(|track| track.title.contains(text));
            tracks.truncate(limits.tracks as usize);
            Ok(SearchHits {
                tracks,
                ..SearchHits::default()
            })
        })
    }
}

fn provider() -> Arc<dyn Provider> {
    let source = SourceId::new("mem").unwrap();
    let descriptor = Descriptor {
        source,
        kind: "memory".into(),
        locality: Locality::Local,
    };
    Arc::new(Memory {
        descriptor,
        audio: vec![1, 2, 3, 4, 5],
    })
}

#[test]
fn the_contract_works_through_dyn() {
    let provider = provider();
    let capabilities = now(provider.probe()).unwrap();
    assert!(capabilities.supports("songLyrics", 1));
    assert!(!capabilities.supports("songLyrics", 2));
    assert!(!capabilities.supports("formPost", 1));

    let batch = now(provider.catalogue().changes(None, 100)).unwrap();
    let key = batch.items[0].key().clone();
    assert_eq!(now(provider.catalogue().item(&key)).unwrap().key(), &key);

    let limits = SearchLimits {
        tracks: 5,
        albums: 0,
        artists: 0,
    };
    let search = provider.features().search.unwrap();
    assert_eq!(now(search.search("Tit", limits)).unwrap().tracks.len(), 1);
    assert!(provider.features().lyrics.is_none());
}

#[test]
fn a_stream_outlives_its_provider() {
    let provider = provider();
    let key = ItemKey::new(provider.descriptor().source.clone(), ItemKind::Track, "1");
    let request = StreamRequest {
        start: StreamStart::Byte(2),
        quality: Quality::Original,
    };
    let Playback::Stream(source) = provider.playback() else {
        panic!("expected a stream")
    };
    let mut stream = now(source.open(&key, request)).unwrap();
    drop(provider);

    let mut buf = [0; 2];
    assert_eq!(stream.info().total_bytes, Some(5));
    assert_eq!(now(stream.read(&mut buf)).unwrap(), 2);
    assert_eq!(buf, [3, 4]);
    assert_eq!(now(stream.read(&mut buf)).unwrap(), 1);
    assert_eq!(now(stream.read(&mut buf)).unwrap(), 0);
}

#[test]
fn calls_can_be_spawned_on_other_threads() {
    let provider = provider();
    let task = async move {
        provider
            .catalogue()
            .changes(None, 1)
            .await
            .map(|b| b.items.len())
    };
    let count = std::thread::spawn(move || now(task)).join().unwrap();
    assert_eq!(count.unwrap(), 1);
}

#[test]
fn errors_are_scrubbed_and_keep_their_source() {
    let source = SourceId::new("mem").unwrap();
    let error = ProviderError::new(
        ErrorKind::RateLimited,
        "GET https://me:canary@example.org/rest/ping?t=canary",
    )
    .with_retry_after(Duration::from_secs(3));
    let shown = format!("{error} {error:?}");
    assert!(
        !shown.contains("canary") && !shown.contains("example"),
        "{shown}"
    );

    let wait = Some(Duration::from_secs(3));
    let outer = error.for_source(source.clone());
    assert!(matches!(outer, RoveError::Source { retry_after, .. } if retry_after == wait));
    let cancelled = ProviderError::from(ErrorKind::Cancelled).for_source(source);
    assert_eq!(cancelled, RoveError::Cancelled);
}
