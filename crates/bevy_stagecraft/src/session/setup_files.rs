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

    /// Writes the missing files where the capture wrote them, as the setup may name them there,
    /// and copies them into `to`, the script's directory. No file is replaced.
    pub(super) fn restore(&self, to: &Path) -> Result<(), String> {
        if self.files.is_empty() {
            return Ok(());
        }
        let moved = to != self.dir;
        if let Err(error) = write_missing(&self.dir, &self.files) {
            if !moved {
                return Err(error);
            }
            // The script may be moving because this directory cannot be written.
            bevy::log::warn!("{error}");
        }
        if moved {
            write_missing(to, &self.files)?;
            for (name, bytes) in self.files.iter() {
                let path = to.join(name);
                if fs::read(&path).map_err(|error| cannot_write(&path, &error))? != *bytes {
                    return Err(format!(
                        "will not replace {}, which holds something else",
                        path.display()
                    ));
                }
            }
        }
        Ok(())
    }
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
