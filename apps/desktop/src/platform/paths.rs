//! Where the desktop app keeps its files.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

use rove_platform::Paths;

/// Puts everything below one folder instead. For tests and for trying a build without touching the real library.
const OVERRIDE: &str = "ROVE_DATA_DIR";

#[derive(Clone, Copy)]
enum System {
    /// Also every other Unix that follows the XDG base directory specification.
    Linux,
    Mac,
    Windows,
}

const THIS_SYSTEM: System = if cfg!(target_os = "windows") {
    System::Windows
} else if cfg!(target_os = "macos") {
    System::Mac
} else {
    System::Linux
};

#[derive(Debug, PartialEq, Eq)]
pub struct DesktopPaths {
    data: PathBuf,
    cache: PathBuf,
    downloads: PathBuf,
    logs: PathBuf,
}

impl DesktopPaths {
    /// Finds and creates the folders, readable by the user alone where the system has such permissions.
    pub fn open() -> io::Result<Self> {
        let paths = Self::locate(THIS_SYSTEM, |name| env::var_os(name))?;
        for folder in [&paths.data, &paths.cache, &paths.downloads, &paths.logs] {
            create_private(folder)?;
        }
        Ok(paths)
    }

    fn locate(system: System, variable: impl Fn(&str) -> Option<OsString>) -> io::Result<Self> {
        let folder = |name: &str| {
            let value = variable(name).filter(|value| !value.is_empty());
            value.map(PathBuf::from)
        };
        if let Some(root) = folder(OVERRIDE) {
            let root = std::path::absolute(root)?;
            return Ok(Self {
                cache: root.join("cache"),
                downloads: root.join("downloads"),
                logs: root.join("logs"),
                data: root,
            });
        }
        let required = |name: &str| {
            folder(name).ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, format!("{name} is not set"))
            })
        };
        let (data, cache, logs) = match system {
            System::Linux => {
                // The specification says to ignore a relative path.
                let base = |name, fallback| match folder(name).filter(|path| path.is_absolute()) {
                    Some(path) => Ok(path.join("rove")),
                    None => required("HOME").map(|home| home.join(fallback).join("rove")),
                };
                (
                    base("XDG_DATA_HOME", ".local/share")?,
                    base("XDG_CACHE_HOME", ".cache")?,
                    base("XDG_STATE_HOME", ".local/state")?.join("logs"),
                )
            }
            System::Mac => {
                let library = required("HOME")?.join("Library");
                (
                    library.join("Application Support/Rove"),
                    library.join("Caches/Rove"),
                    library.join("Logs/Rove"),
                )
            }
            System::Windows => {
                // Not the roaming folder: a library is large and belongs to this computer.
                let root = required("LOCALAPPDATA")?.join("Rove");
                (root.join("data"), root.join("cache"), root.join("logs"))
            }
        };
        Ok(Self {
            downloads: data.join("downloads"),
            data,
            cache,
            logs,
        })
    }
}

fn create_private(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

impl Paths for DesktopPaths {
    fn data(&self) -> &Path {
        &self.data
    }

    fn cache(&self) -> &Path {
        &self.cache
    }

    fn downloads(&self) -> &Path {
        &self.downloads
    }

    fn logs(&self) -> &Path {
        &self.logs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locate(system: System, variables: &[(&str, &str)]) -> io::Result<DesktopPaths> {
        DesktopPaths::locate(system, |name| {
            let found = variables.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| value.into())
        })
    }

    #[test]
    fn each_system_has_its_own_folders() {
        // Only an absolute XDG path counts, and what is absolute depends on the computer running the test.
        let fast = if cfg!(windows) { r"C:\fast" } else { "/fast" };
        let linux = locate(
            System::Linux,
            &[
                ("HOME", "/h"),
                ("XDG_CACHE_HOME", fast),
                ("XDG_STATE_HOME", "relative"),
            ],
        )
        .unwrap();
        assert_eq!(linux.data, Path::new("/h/.local/share/rove"));
        assert_eq!(linux.downloads, Path::new("/h/.local/share/rove/downloads"));
        assert_eq!(linux.cache, Path::new(fast).join("rove"));
        assert_eq!(linux.logs, Path::new("/h/.local/state/rove/logs"));

        let mac = locate(System::Mac, &[("HOME", "/Users/h")]).unwrap();
        assert_eq!(
            mac.data,
            Path::new("/Users/h/Library/Application Support/Rove")
        );
        assert_eq!(mac.cache, Path::new("/Users/h/Library/Caches/Rove"));
        assert_eq!(mac.logs, Path::new("/Users/h/Library/Logs/Rove"));

        let windows = locate(System::Windows, &[("LOCALAPPDATA", "local")]).unwrap();
        assert_eq!(windows.data, Path::new("local").join("Rove").join("data"));
    }

    #[test]
    fn the_override_wins_and_a_missing_home_is_an_error() {
        let paths = locate(System::Linux, &[("HOME", "/h"), (OVERRIDE, "try")]).unwrap();
        assert!(paths.data.is_absolute() && paths.data.ends_with("try"));
        assert_eq!(paths.logs, paths.data.join("logs"));
        assert!(locate(System::Linux, &[("HOME", "")]).is_err());
        assert!(locate(System::Windows, &[]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn new_folders_are_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("a/b");
        create_private(&folder).unwrap();
        create_private(&folder).unwrap();
        let mode = fs::metadata(&folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}
