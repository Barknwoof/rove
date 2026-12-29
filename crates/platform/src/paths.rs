use std::path::Path;

/// Directories that the app may write to.
///
/// An implementation finds and creates the directories when it is constructed and reports failure there, so these
/// methods cannot fail. All paths are absolute, private to the app where the platform allows it, and constant for the
/// life of the process. iOS can move them between launches: never store an absolute path in the database.
pub trait Paths: Send + Sync {
    /// Data that must survive, such as the database.
    fn data(&self) -> &Path;

    /// Data that can be fetched again. The system may delete it at any time.
    fn cache(&self) -> &Path;

    /// Music the user chose to keep offline. The system does not delete it, and it is left out of device backups.
    fn downloads(&self) -> &Path;

    /// Log files.
    fn logs(&self) -> &Path;
}
