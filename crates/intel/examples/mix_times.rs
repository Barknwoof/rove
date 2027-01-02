//! Measures making all mixes on a large library: `cargo run --release -p rove-intel --example mix_times -- 100000 500000`.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::time::Instant;

use rove_db::Database;
use rove_db::repo::stats;
use rove_intel::mixes;

const DAY: i64 = 24 * 60 * 60_000;
const NOW: i64 = 20_820 * DAY;

fn main() {
    let mut numbers = std::env::args()
        .skip(1)
        .map(|text| text.parse::<i64>().unwrap());
    let tracks = numbers.next().unwrap_or(10_000);
    let plays = numbers.next().unwrap_or(50_000);
    let folder = tempfile::tempdir().unwrap();
    let db = Database::open(&folder.path().join("rove.db")).unwrap();
    db.write(move |tx| {
        // Written directly, because only reading is measured. 12 tracks an album, 4 albums an artist, 40 genres.
        tx.execute_batch(&format!(
            "INSERT INTO source(id, uid, kind, name) VALUES (1, 'home', 'test', 'Home');
             CREATE TEMP TABLE n AS WITH RECURSIVE c(x) AS (SELECT 0 UNION ALL SELECT x + 1 FROM c
               WHERE x + 1 < {tracks} + {plays}) SELECT x FROM c;
             INSERT INTO identity(id, kind, match_key) SELECT x + 1, 'track', 't' || x FROM n WHERE x < {tracks};
             INSERT INTO identity(id, kind, match_key) SELECT x + 1000001, 'album', 'a' || x FROM n WHERE x < {tracks} / 12 + 1;
             INSERT INTO identity(id, kind, match_key) SELECT x + 2000001, 'artist', 'r' || x FROM n WHERE x < {tracks} / 48 + 1;
             INSERT INTO genre(id, name, name_key) SELECT x + 1, 'Genre ' || x, 'genre ' || x FROM n WHERE x < 40;
             INSERT INTO artist(id, source_id, remote_id, identity_id, name, sort_name, generation)
               SELECT x + 1, 1, x, x + 2000001, 'Artist ' || x, x, 1 FROM n WHERE x < {tracks} / 48 + 1;
             INSERT INTO album(id, source_id, remote_id, identity_id, title, sort_title, artist_text, year, generation)
               SELECT x + 1, 1, x, x + 1000001, 'Album', x, '', 1960 + x % 60, 1 FROM n WHERE x < {tracks} / 12 + 1;
             INSERT INTO track(id, source_id, remote_id, identity_id, album_id, title, sort_title, artist_text, number,
                 duration_ms, added_ms, generation)
               SELECT x + 1, 1, x, x + 1, x / 12 + 1, 'Song', x, '', x % 12 + 1, 200000, {NOW} - x * 60000, 1
               FROM n WHERE x < {tracks};
             INSERT INTO track_artist SELECT x + 1, x / 48 + 1, 'main', 0 FROM n WHERE x < {tracks};
             INSERT INTO track_genre SELECT x + 1, (x / 48) % 40 + 1 FROM n WHERE x < {tracks};
             INSERT INTO play(uid, device_uid, track_identity, album_identity, title, artist, started_ms, tz_offset_min,
                 heard_ms, duration_ms, completed, skipped, session_id)
               SELECT x, 'd', x * 7919 % ({tracks} / 3 + 1) + 1, x * 7919 % ({tracks} / 3 + 1) / 12 + 1000001, '', '',
                 {NOW} - ({plays} - x) * 300000, 0, 200000, 200000, x % 9 > 0, x % 9 = 0, x / 15
               FROM n WHERE x < {plays};
             DROP TABLE n;"
        ))?;
        stats::rebuild(tx)
    })
    .unwrap();
    for day in 0..3 {
        let now = NOW + day * DAY;
        let start = Instant::now();
        let fresh = db.read(|conn| mixes::prepare(conn, now)).unwrap().unwrap();
        let made = start.elapsed();
        db.write(move |tx| mixes::store(tx, &fresh, now)).unwrap();
        println!(
            "{tracks} tracks, {plays} plays: made in {made:?}, stored after {:?}",
            start.elapsed()
        );
    }
    println!("{} mixes", db.read(mixes::list).unwrap().len());
}
