//! Local intelligence: what Rove learns from listening, without a server (ARCHITECTURE.md section 9).
//!
//! The recorder turns what was heard into plays. From those and from the library, `artists` finds similar artists and ones
//! worth hearing.

pub mod artists;
pub mod recorder;
