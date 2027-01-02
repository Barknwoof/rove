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
const VERSION: &str = "2";

/// What the server said about its library when a scan began.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    /// When that was, in Unix milliseconds of this device.
    pub at_ms: i64,
    /// The end of the server's own last scan, in Unix milliseconds.
    pub scanned_ms: i64,
    /// How many files it has.
    pub count: i64,
}

impl Mark {
    /// What is the same as long as the server finds nothing new.
    pub(crate) fn library(&self) -> (i64, i64) {
        (self.scanned_ms, self.count)
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split(',').map(|part| part.parse().ok());
        let mark = Self {
            at_ms: parts.next()??,
            scanned_ms: parts.next()??,
            count: parts.next()??,
        };
        parts.next().is_none().then_some(mark)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub step: Step,
    pub offset: u32,
    /// Kept from the first batch to the end. `None` if the server does not say enough.
    pub mark: Option<Mark>,
    /// The first id of the page before. If it comes again, the server does not turn the page.
    pub last_first: String,
}

impl Place {
    pub(crate) fn start_of(step: Step, mark: Option<Mark>) -> Self {
        Self {
            step,
            offset: 0,
            mark,
            last_first: String::new(),
        }
    }

    pub(crate) fn parse(cursor: &Cursor) -> Option<Self> {
        let mut parts = cursor.0.splitn(5, ':');
        if parts.next()? != VERSION {
            return None;
        }
        let name = parts.next()?;
        let (step, _) = STEPS.iter().find(|(_, known)| *known == name)?;
        Some(Self {
            step: *step,
            offset: parts.next()?.parse().ok()?,
            mark: match parts.next()? {
                "" => None,
                mark => Some(Mark::parse(mark)?),
            },
            last_first: parts.next()?.to_owned(),
        })
    }

    pub(crate) fn cursor(&self) -> Cursor {
        let name = STEPS.iter().find(|(step, _)| *step == self.step);
        let name = name.map_or("end", |(_, name)| name);
        let mark = self.mark.as_ref();
        let mark = mark.map(|mark| format!("{},{},{}", mark.at_ms, mark.scanned_ms, mark.count));
        Cursor(format!(
            "{VERSION}:{name}:{}:{}:{}",
            self.offset,
            mark.unwrap_or_default(),
            self.last_first
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_survive_a_round_trip_and_nonsense_is_refused() {
        let mark = Mark {
            at_ms: 7,
            scanned_ms: -8,
            count: 9,
        };
        for (at, (step, _)) in STEPS.into_iter().enumerate() {
            let place = Place {
                step,
                offset: 500,
                mark: (at % 2 == 0).then(|| mark.clone()),
                last_first: "a:b::c".to_owned(),
            };
            assert_eq!(Place::parse(&place.cursor()), Some(place));
        }
        for bad in [
            "",
            "2",
            "2:songs",
            "2:songs:x::",
            "1:songs:0:",
            "2:films:0::",
            "2:songs:0:1,2:",
            "2:songs:0:1,2,3,4:",
            "2:songs:0:a,2,3:",
        ] {
            assert_eq!(Place::parse(&Cursor(bad.to_owned())), None, "{bad}");
        }
    }
}
