//! What happens to the sound between the file and the device (ARCHITECTURE.md section 6.4).

/// How sure it is that nothing outside Rove changes the samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    ConfirmedByApi,
    Altered,
    /// Shared mode: the system mixes, and does not say what it does.
    Unknown,
}

/// One thing Rove does to the samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Resampled { from: u32, to: u32 },
    Volume(f32),
    BitsReduced { from: u8, to: u8 },
    Remixed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SignalPath {
    pub lossless_source: bool,
    pub changes: Vec<Change>,
    pub output: Evidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    BitPerfect,
    LosslessAltered,
    LosslessOutputUnknown,
    Lossy,
}

impl SignalPath {
    pub fn verdict(&self) -> Verdict {
        match (self.lossless_source, self.changes.is_empty(), self.output) {
            (false, _, _) => Verdict::Lossy,
            (true, true, Evidence::ConfirmedByApi) => Verdict::BitPerfect,
            (true, true, Evidence::Unknown) => Verdict::LosslessOutputUnknown,
            _ => Verdict::LosslessAltered,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_untouched_and_confirmed_path_is_bit_perfect() {
        let path = |lossless_source, changes: &[Change], output| {
            let changes = changes.to_vec();
            SignalPath {
                lossless_source,
                changes,
                output,
            }
            .verdict()
        };
        let confirmed = Evidence::ConfirmedByApi;
        assert_eq!(path(true, &[], confirmed), Verdict::BitPerfect);
        assert_eq!(
            path(true, &[], Evidence::Unknown),
            Verdict::LosslessOutputUnknown
        );
        assert_eq!(
            path(true, &[Change::Remixed], confirmed),
            Verdict::LosslessAltered
        );
        assert_eq!(path(true, &[], Evidence::Altered), Verdict::LosslessAltered);
        assert_eq!(path(false, &[], confirmed), Verdict::Lossy);
    }
}
