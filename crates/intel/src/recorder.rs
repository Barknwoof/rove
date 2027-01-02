//! Turns what was heard of a track into a play in the history.

use rove_db::repo::plays::{self, LastPlay, NewPlay, Outcome};
use rove_db::{DbError, WriteTx};
use rove_types::ItemKey;

/// A track counts as completed once this share of it was heard.
pub const COMPLETED_PERCENT: u64 = 90;
/// This share is enough if the end was reached, for example after seeking over the intro.
pub const COMPLETED_AT_END_PERCENT: u64 = 80;
/// Moving on counts as a skip only when less than this was heard...
pub const SKIP_BELOW_MS: u64 = 30_000;
/// ...and less than this share of the track.
pub const SKIP_BELOW_PERCENT: u64 = 30;
/// A session ends when nothing was heard for this long.
pub const SESSION_GAP_MS: i64 = 30 * 60_000;
/// What [`NewPlay::origin`] says of plays that Rove saw itself.
pub const ORIGIN: &str = "rove";

/// Why the track is no longer playing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The device played its last sample.
    AtEnd,
    /// The listener chose to hear something else.
    MovedOn,
    /// Anything that says nothing about the track, such as stopping, going back or a fault.
    Stopped,
}

/// One track as it was heard, from its first sample until something else followed. Pauses and seeks do not end it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listen {
    pub track_identity: i64,
    pub album_identity: Option<i64>,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub key: Option<ItemKey>,
    pub started_ms: i64,
    /// Sound that reached the device. It can be more than the track is long, after seeking back.
    pub heard_ms: u64,
    /// Zero when unknown.
    pub duration_ms: u64,
    pub ended: Ended,
    pub context: Option<String>,
}

/// Judges a listen by the rules of ARCHITECTURE.md section 9.
pub fn outcome(heard_ms: u64, duration_ms: u64, ended: Ended) -> Outcome {
    // Of a track of unknown length only its end and the time heard say anything.
    let known = duration_ms > 0;
    let heard_at_least =
        |percent: u64| heard_ms.saturating_mul(100) >= duration_ms.saturating_mul(percent);
    let completed = match ended {
        Ended::AtEnd => heard_at_least(COMPLETED_AT_END_PERCENT),
        Ended::MovedOn | Ended::Stopped => known && heard_at_least(COMPLETED_PERCENT),
    };
    if completed {
        Outcome::Completed
    } else if ended == Ended::MovedOn
        && heard_ms < SKIP_BELOW_MS
        && !(known && heard_at_least(SKIP_BELOW_PERCENT))
    {
        Outcome::Skipped
    } else {
        Outcome::Partial
    }
}

/// Whether services that count plays should hear of a listen: of more than 30 seconds, half or four minutes were heard.
pub const fn counts_elsewhere(heard_ms: u64, duration_ms: u64) -> bool {
    let long_enough = duration_ms == 0 || duration_ms > 30_000;
    let half = duration_ms > 0 && heard_ms >= duration_ms.div_ceil(2);
    long_enough && (half || heard_ms >= 240_000)
}

/// Stores a listen as a play on this device. Returns false, and stores nothing, if nothing was heard.
pub fn record(tx: &WriteTx<'_>, listen: Listen) -> Result<bool, DbError> {
    if listen.heard_ms == 0 {
        return Ok(false);
    }
    let device_uid = plays::device_uid(tx)?;
    let last = plays::last(tx, &device_uid)?;
    let credits = plays::credits(tx, listen.track_identity, listen.key.as_ref())?;
    let play = NewPlay {
        uid: plays::new_uid(tx)?,
        session_id: session(last, listen.started_ms),
        device_uid,
        track_identity: listen.track_identity,
        album_identity: listen.album_identity,
        artist_identity: credits.artist_identity,
        title: listen.title,
        artist: listen.artist,
        album: listen.album,
        recording_mbid: credits.recording_mbid,
        key: listen.key,
        started_ms: listen.started_ms,
        tz_offset_min: plays::utc_offset_min(tx, listen.started_ms)?,
        heard_ms: listen.heard_ms,
        duration_ms: listen.duration_ms,
        outcome: outcome(listen.heard_ms, listen.duration_ms, listen.ended),
        context: listen.context,
        origin: ORIGIN.to_owned(),
    };
    plays::record(tx, &play)
}

/// The session a play belongs to. A new one is named after the start of its first play.
fn session(last: Option<LastPlay>, started_ms: i64) -> i64 {
    last.filter(|last| {
        let heard_ms = i64::try_from(last.heard_ms).unwrap_or(i64::MAX);
        let idle_ms = started_ms.saturating_sub(last.started_ms.saturating_add(heard_ms));
        // Far in the past means that the clock was set back, and then nothing is known of the pause.
        idle_ms.saturating_abs() < SESSION_GAP_MS
    })
    .map_or(started_ms, |last| last.session_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: u64 = 200_000;

    #[test]
    fn a_track_is_completed_at_nine_tenths_or_at_its_end_with_eight() {
        for (heard, ended, expected) in [
            (180_000, Ended::MovedOn, Outcome::Completed),
            (180_000, Ended::Stopped, Outcome::Completed),
            (179_999, Ended::MovedOn, Outcome::Partial),
            (160_000, Ended::AtEnd, Outcome::Completed),
            (159_999, Ended::AtEnd, Outcome::Partial),
            (160_000, Ended::MovedOn, Outcome::Partial),
            (400_000, Ended::Stopped, Outcome::Completed),
        ] {
            assert_eq!(outcome(heard, LONG, ended), expected, "{heard} {ended:?}");
        }
    }

    #[test]
    fn elsewhere_half_a_track_or_four_minutes_count() {
        for (heard, duration, expected) in [
            (100_000, LONG, true),
            (99_999, LONG, false),
            (240_000, 900_000, true),
            (239_999, 900_000, false),
            (30_000, 30_000, false),
            (15_501, 30_001, true),
            (240_000, 0, true),
            (100_000, 0, false),
        ] {
            assert_eq!(counts_elsewhere(heard, duration), expected, "{heard}");
        }
    }

    #[test]
    fn only_moving_on_early_is_a_skip() {
        for (heard, duration, ended, expected) in [
            (29_999, LONG, Ended::MovedOn, Outcome::Skipped),
            (30_000, LONG, Ended::MovedOn, Outcome::Partial),
            (29_999, LONG, Ended::Stopped, Outcome::Partial),
            // Seeking to the last seconds and letting the track end is not a skip either.
            (5_000, LONG, Ended::AtEnd, Outcome::Partial),
            // Of a short track, 30 percent comes first.
            (11_999, 40_000, Ended::MovedOn, Outcome::Skipped),
            (12_000, 40_000, Ended::MovedOn, Outcome::Partial),
        ] {
            assert_eq!(
                outcome(heard, duration, ended),
                expected,
                "{heard} of {duration} {ended:?}"
            );
        }
    }

    #[test]
    fn an_unknown_length_leaves_the_end_and_the_time_heard() {
        assert_eq!(outcome(5_000, 0, Ended::AtEnd), Outcome::Completed);
        assert_eq!(outcome(5_000, 0, Ended::MovedOn), Outcome::Skipped);
        assert_eq!(outcome(60_000, 0, Ended::MovedOn), Outcome::Partial);
        assert_eq!(outcome(5_000, 0, Ended::Stopped), Outcome::Partial);
    }

    #[test]
    fn a_session_lasts_until_half_an_hour_of_silence() {
        let last = Some(LastPlay {
            session_id: 7,
            started_ms: 1_000_000,
            heard_ms: LONG,
        });
        let end = 1_200_000;
        assert_eq!(session(None, 42), 42);
        assert_eq!(session(last, end), 7);
        assert_eq!(session(last, end + SESSION_GAP_MS - 1), 7);
        let later = end + SESSION_GAP_MS;
        assert_eq!(session(last, later), later);
        let long_ago = end - SESSION_GAP_MS;
        assert_eq!(session(last, long_ago), long_ago);
    }
}
