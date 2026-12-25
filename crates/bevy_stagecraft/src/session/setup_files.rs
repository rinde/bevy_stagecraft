//! The files a setup capture wrote for a session, kept so saving the session can write them again.

use core::fmt;
use std::{
    ffi::OsString,
    fs,
    io::{self, ErrorKind, Write as _},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct SetupFiles {
    dir: PathBuf,
    files: Arc<[(OsString, Vec<u8>)]>,
}

impl fmt::Debug for SetupFiles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.files.iter().map(|(name, _)| self.dir.join(name)))
            .finish()
    }
}

impl SetupFiles {
    /// Takes every `"{stem}.{extension}"` file but the scenario; the stem must have been free
    /// before the capture.
    pub(super) fn read(dir: &Path, stem: &str) -> io::Result<Self> {
        let prefix = format!("{stem}.");
        let scenario = format!("{stem}.ron");
        let mut files = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let lossy = name.to_string_lossy();
            if lossy.starts_with(&prefix) && lossy != scenario && entry.path().is_file() {
                files.push((name, fs::read(entry.path())?));
            }
        }
        files.sort();
        Ok(Self {
            dir: dir.to_path_buf(),
            files: files.into(),
        })
    }

    /// Removes what the capture wrote, so that another one starts from a free stem.
    #[cfg(feature = "gallery")]
    pub(super) fn remove(&self) {
        for (name, _) in self.files.iter() {
            let path = self.dir.join(name);
            if let Err(error) = fs::remove_file(&path) {
                bevy::log::warn!("cannot remove {}: {error}", path.display());
            }
        }
    }

    /// Writes the missing files where the capture wrote them, as the setup may name them there,
    /// and copies them into `to`, the script's directory. No file is replaced.
    pub(super) fn restore(&self, to: &Path) -> Result<(), String> {
        if self.files.is_empty() {
            return Ok(());
        }
        let restored = write_missing(&self.dir, &self.files);
        // Only a directory that exists can be matched against another spelling of it.
        let created = fs::create_dir_all(to).map_err(|error| cannot_write(to, &error));
        if same_dir(to, &self.dir) {
            return restored;
        }
        if let Err(error) = restored {
            // The script may be moving because this directory cannot be written.
            bevy::log::warn!("{error}");
        }
        created?;
        // All of them before any is written, so that a refused save leaves no copies.
        check_unclaimed(to, &self.files)?;
        write_missing(to, &self.files)
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let resolve = |dir: &Path| {
        // The parent of a bare file name is empty, which does not resolve.
        let dir = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        };
        fs::canonicalize(dir).ok()
    };
    a == b || resolve(a).is_some_and(|a| resolve(b) == Some(a))
}

fn check_unclaimed(dir: &Path, files: &[(OsString, Vec<u8>)]) -> Result<(), String> {
    for (name, bytes) in files {
        let path = dir.join(name);
        match fs::read(&path) {
            Ok(found) if found == *bytes => {}
            Ok(_) => {
                return Err(format!(
                    "will not replace {}, which holds something else",
                    path.display()
                ));
            }
            // A dangling link reads as missing, but would not be written over.
            Err(error)
                if error.kind() == ErrorKind::NotFound && fs::symlink_metadata(&path).is_err() => {}
            Err(error) => return Err(cannot_write(&path, &error)),
        }
    }
    Ok(())
}

fn cannot_write(path: &Path, error: &io::Error) -> String {
    format!("cannot write {}: {error}", path.display())
}

fn write_missing(dir: &Path, files: &[(OsString, Vec<u8>)]) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|error| cannot_write(dir, &error))?;
    for (name, bytes) in files {
        let path = dir.join(name);
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(cannot_write(&path, &error)),
        };
        if let Err(error) = file.write_all(bytes) {
            drop(file);
            // A partial file would pass for the whole one on the next try.
            drop(fs::remove_file(&path));
            return Err(cannot_write(&path, &error));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[cfg(feature = "gallery")]
    #[test]
    fn removing_leaves_the_stem_free_and_the_scenario_in_place() {
        let dir = TestDir::new("setup-files-remove");
        for name in ["a.sav", "a.ron"] {
            assert!(fs::write(dir.join(name), "x").is_ok());
        }
        assert!(
            SetupFiles::read(&dir, "a")
                .map(|files| files.remove())
                .is_ok()
        );
        assert!(!dir.join("a.sav").exists());
        assert!(dir.join("a.ron").exists());
    }

    #[test]
    fn a_setup_file_that_cannot_be_created_is_an_error_and_not_taken_for_there() {
        let dir = TestDir::new("setup-file-no-name");
        let files = [(OsString::from("a\0b"), Vec::new())];
        assert!(write_missing(&dir, &files).is_err());
    }
}
