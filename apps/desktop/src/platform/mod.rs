//! Desktop implementations of the traits in `rove-platform`, and the log file.

mod logging;
mod paths;
mod secrets;

pub use logging::start_logging;
pub use paths::DesktopPaths;
pub use secrets::open_secret_store;
