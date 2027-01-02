//! The bookmark in a scan.

use rove_provider::Cursor;

/// The parts of a scan, in order. The first three are for OpenSubsonic servers, which give the whole
/// library for an empty search. The walk goes from album to album and works everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Artists,
    Albums,
    Songs,
    WalkArtists,
    WalkAlbums,
    End,
}

const STEPS: [(Step, &str); 6] = [
    (Step::Artists, "artists"),
    (Step::Albums, "albums"),
    (Step::Songs, "songs"),
    (Step::WalkArtists, "walk-artists"),
    (Step::WalkAlbums, "walk-albums"),
    (Step::End, "end"),
];

/// Changes when old cursors would be misread.
const VERSION: &str = "1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub step: Step,
    pub offset: u32,
    /// The first id of the page before. If it comes again, the server does not turn the page.
    pub last_first: String,
}

impl Place {
    pub(crate) fn start_of(step: Step) -> Self {
        Self {
            step,
            offset: 0,
            last_first: String::new(),
        }
    }

    pub(crate) fn parse(cursor: &Cursor) -> Option<Self> {
        let mut parts = cursor.0.splitn(4, ':');
        if parts.next()? != VERSION {
            return None;
        }
        let name = parts.next()?;
        let (step, _) = STEPS.iter().find(|(_, known)| *known == name)?;
        Some(Self {
            step: *step,
            offset: parts.next()?.parse().ok()?,
            last_first: parts.next()?.to_owned(),
        })
    }

    pub(crate) fn cursor(&self) -> Cursor {
        let name = STEPS.iter().find(|(step, _)| *step == self.step);
        let name = name.map_or("end", |(_, name)| name);
        Cursor(format!(
            "{VERSION}:{name}:{}:{}",
            self.offset, self.last_first
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_survive_a_round_trip_and_nonsense_is_refused() {
        for (step, _) in STEPS {
            let place = Place {
                step,
                offset: 500,
                last_first: "a:b::c".to_owned(),
            };
            assert_eq!(Place::parse(&place.cursor()), Some(place));
        }
        for bad in ["", "1", "1:songs", "1:songs:x:", "2:songs:0:", "1:films:0:"] {
            assert_eq!(Place::parse(&Cursor(bad.to_owned())), None, "{bad}");
        }
    }
}
