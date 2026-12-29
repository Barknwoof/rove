//! Reducing a sample to 16 bits for a device that takes no more.

/// Keeps a sample that already fits in 16 bits as it is, and dithers any other.
pub struct Dither {
    state: u32,
}

impl Default for Dither {
    fn default() -> Self {
        Self { state: 0x2545_f491 }
    }
}

impl Dither {
    fn random(&mut self) -> i32 {
        // Xorshift: no allocation and no system call, so it can run on the real-time thread.
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        (self.state >> 16) as i32
    }

    /// Takes a left-justified sample. Triangular noise of one 16-bit step hides the rounding error.
    pub fn to_i16(&mut self, sample: i32) -> i16 {
        if sample & 0xffff == 0 {
            return (sample >> 16) as i16;
        }
        let noise = self.random() - self.random();
        let rounded = (i64::from(sample) + i64::from(noise) + 0x8000) >> 16;
        rounded.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16
    }
}
