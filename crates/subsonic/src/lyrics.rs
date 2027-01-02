//! Lyrics that the server holds.

use rove_provider::{Fut, LyricsSource, ProviderError};
use rove_types::{ItemKey, LyricLine, Lyrics};

use crate::SubsonicProvider;
use crate::wire::StructuredLyrics;

/// Longer than any song. What comes after them is left out.
const MAX_LINES: usize = 5_000;

impl SubsonicProvider {
    async fn read_lyrics(&self, track: &ItemKey) -> Result<Vec<Lyrics>, ProviderError> {
        self.check_key(track)?;
        // The original API only finds lyrics by artist and title, which can be those of another song.
        let server = self.client.server().await?;
        if !server.capabilities.supports("songLyrics", 1) {
            return Ok(Vec::new());
        }
        let parameters = [("id", &*track.remote_id)];
        let reply = self.client.call("getLyricsBySongId", &parameters).await?;
        let found = reply.lyrics_list.unwrap_or_default().structured_lyrics;
        Ok((found.into_iter().map(version))
            .filter(|lyrics| lyrics.lines.iter().any(|line| !line.text.is_empty()))
            .collect())
    }
}

fn version(found: StructuredLyrics) -> Lyrics {
    let offset = found.offset.unwrap_or(0);
    let mut lines: Vec<_> = (found.line.into_iter().take(MAX_LINES))
        .map(|line| LyricLine {
            start_ms: line.start.map(|start| {
                // Before the beginning is at the beginning.
                u64::try_from(start.saturating_sub(offset)).unwrap_or(0)
            }),
            text: line.value.unwrap_or_default().trim().to_owned(),
        })
        .collect();
    let synced = found.synced && lines.iter().all(|line| line.start_ms.is_some());
    if synced {
        lines.sort_by_key(|line| line.start_ms);
    } else {
        for line in &mut lines {
            line.start_ms = None;
        }
    }
    Lyrics {
        // How servers say that they do not know it.
        lang: found
            .lang
            .filter(|lang| !matches!(lang.as_str(), "xxx" | "und")),
        synced,
        lines,
    }
}

impl LyricsSource for SubsonicProvider {
    fn lyrics<'a>(&'a self, track: &'a ItemKey) -> Fut<'a, Vec<Lyrics>> {
        Box::pin(self.read_lyrics(track))
    }
}
