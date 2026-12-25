//! A recorded session as it is written, and rewritten when its checks are ticked.

use std::{
    fs,
    io::{ErrorKind, Write as _},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use super::{SessionError, recorder::stem_of, setup_files::SetupFiles};
use crate::{
    check::{Check, counted},
    save::free_session_stem,
    scenario::{Step, flatten},
    script::Script,
};

#[derive(Debug, Clone, PartialEq)]
pub struct Checkpoint {
    /// Recorded steps before it, not counting any checkpoint's checks.
    pub at: usize,
    pub name: Option<String>,
    pub candidates: Vec<Check>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedSession {
    pub path: PathBuf,
    pub script: Script,
    pub candidates: Vec<Check>,
    pub checkpoints: Vec<Checkpoint>,
    /// The steps without any checkpoint's checks, which [`Self::save_checks`] puts back.
    pub(super) recorded: Vec<Step>,
    pub(super) setup_files: SetupFiles,
    pub(super) written: LastWrites,
}

/// The text last written to each path, latest last; [`SavedSession::save`] sets it through `&self`.
#[derive(Debug, Default)]
pub(super) struct LastWrites(Mutex<Vec<(PathBuf, String)>>);

impl LastWrites {
    fn get(&self) -> Vec<(PathBuf, String)> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set(&self, path: &Path, text: String) {
        let mut writes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        writes.retain(|(to, _)| to != path);
        writes.push((path.to_path_buf(), text));
    }

    // The latest write counts at any path, for a file moved by hand.
    fn holds(&self, path: &Path, found: &[u8]) -> bool {
        let writes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let here = writes.iter().find(|(to, _)| to == path);
        here.into_iter()
            .chain(writes.last())
            .any(|(_, text)| text.as_bytes() == found)
    }
}

impl Clone for LastWrites {
    fn clone(&self) -> Self {
        Self(Mutex::new(self.get()))
    }
}

impl PartialEq for LastWrites {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

impl SavedSession {
    /// Writes the script to `path`, creating its directory, after the files the setup captured:
    /// those gone from the recording's directory are written again, and a `path` in another
    /// directory gets copies next to it. A file at `path` is replaced.
    /// # Errors
    ///
    /// [`SessionError`] when the script or a file cannot be written, or `path`'s directory holds
    /// a different file of a captured file's name.
    pub fn save(&self) -> Result<(), SessionError> {
        self.restore_setup_files()?;
        let text = file_text(&self.script)?;
        write_text(&self.path, &text)?;
        self.written.set(&self.path, text);
        Ok(())
    }

    /// The first write: moves `path` to a free name, none of `held`, rather than replace a file.
    pub(super) fn save_new(&mut self, held: &[String]) -> Result<(), SessionError> {
        let dir = self.restore_setup_files()?.to_path_buf();
        let text = file_text(&self.script)?;
        fs::create_dir_all(&dir).map_err(|error| cannot_write(&self.path, &error))?;
        let mut held = held.to_vec();
        loop {
            match fs::File::create_new(&self.path) {
                Ok(mut file) => {
                    file.write_all(text.as_bytes()).map_err(|error| {
                        drop(file);
                        // A partial file would send the retry to another name.
                        drop(fs::remove_file(&self.path));
                        cannot_write(&self.path, &error)
                    })?;
                    self.written.set(&self.path, text);
                    return Ok(());
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    if fs::read(&self.path).is_ok_and(|found| found == text.as_bytes()) {
                        self.written.set(&self.path, text);
                        return Ok(());
                    }
                    // A file system that ignores case can hide the file from the listing.
                    held.extend(
                        self.path
                            .file_stem()
                            .map(|stem| stem.to_string_lossy().into_owned()),
                    );
                    let stem = free_session_stem(&dir, &stem_of(&self.script.name), &held)
                        .map_err(|error| SessionError::new(error.to_string()))?;
                    self.path = dir.join(format!("{stem}.ron"));
                }
                Err(error) => return Err(cannot_write(&self.path, &error)),
            }
        }
    }

    fn restore_setup_files(&self) -> Result<&Path, SessionError> {
        let dir = self.path.parent().unwrap_or_else(|| Path::new(""));
        self.setup_files.restore(dir).map_err(SessionError::new)?;
        Ok(dir)
    }

    /// The checkpoints' checks stay as they are. A file that was edited is left as it is.
    /// # Errors
    ///
    /// [`SessionError::Edited`] for an edited file, and [`SessionError`] when the script or file
    /// cannot be read or written.
    pub fn save_expect(&mut self, expect: Vec<Check>) -> Result<(), SessionError> {
        let before = file_text(&self.script)?;
        self.script.expect = expect;
        self.rewrite(&before)
    }

    /// The file keeps its name. A file that was edited is left as it is.
    #[cfg(feature = "gallery")]
    pub(crate) fn save_name(&mut self, name: String) -> Result<(), SessionError> {
        let before = file_text(&self.script)?;
        self.script.name = name;
        self.rewrite(&before)
    }

    /// A checkpoint with no entry in `at_checkpoints` gets no checks. A file that was edited is
    /// left as it is.
    /// # Errors
    ///
    /// [`SessionError::Edited`] for an edited file, and [`SessionError`] when the script or file
    /// cannot be read or written.
    pub fn save_checks(
        &mut self,
        at_checkpoints: &[Vec<Check>],
        expect: Vec<Check>,
    ) -> Result<(), SessionError> {
        let before = file_text(&self.script)?;
        self.script.steps = with_checks(&self.recorded, &self.checkpoints, at_checkpoints);
        self.script.expect = expect;
        self.rewrite(&before)
    }

    /// A file holding `before`, what [`Self::save`] would have written, loses nothing either.
    fn rewrite(&self, before: &str) -> Result<(), SessionError> {
        match fs::read(&self.path) {
            Ok(found) if found != before.as_bytes() && !self.written.holds(&self.path, &found) => {
                return Err(SessionError::Edited {
                    path: self.path.clone(),
                });
            }
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return Err(SessionError::new(format!(
                    "cannot read {}: {error}",
                    self.path.display()
                )));
            }
            Ok(_) | Err(_) => {}
        }
        self.save()
    }
}

pub(super) fn with_checks(
    steps: &[Step],
    checkpoints: &[Checkpoint],
    checks: &[Vec<Check>],
) -> Vec<Step> {
    let mut out = Vec::with_capacity(steps.len() + checks.iter().map(Vec::len).sum::<usize>());
    let mut start = 0;
    for (n, checkpoint) in checkpoints.iter().enumerate() {
        // A checkpoint counted past the end goes last.
        let end = checkpoint.at.min(steps.len()).max(start);
        let mut segment: Vec<Step> = steps.get(start..end).unwrap_or(&[]).to_vec();
        segment.extend(
            checks
                .get(n)
                .into_iter()
                .flatten()
                .cloned()
                .map(Step::Check),
        );
        match &checkpoint.name {
            Some(name) if !segment.is_empty() => out.push(Step::group(name.clone(), segment)),
            _ => out.extend(segment),
        }
        start = end;
    }
    out.extend(steps.get(start..).unwrap_or(&[]).iter().cloned());
    out
}

pub(super) fn file_text(script: &Script) -> Result<String, SessionError> {
    let ron = script
        .to_ron()
        .map_err(|error| SessionError::new(error.to_string()))?;
    Ok(format!("{HEADER}{ron}\n"))
}

fn write_text(path: &Path, text: &str) -> Result<(), SessionError> {
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(path, text))
        .map_err(|error| cannot_write(path, &error))
}

fn cannot_write(path: &Path, error: &std::io::Error) -> SessionError {
    SessionError::new(format!("cannot write {}: {error}", path.display()))
}

impl SavedSession {
    #[must_use]
    pub fn describe(&self) -> String {
        format!(
            "Saved {} ({})",
            self.path.display(),
            counted(flatten(&self.script.steps).len(), "step")
        )
    }
}

/// RON allows comments; this tells the person what they may change.
const HEADER: &str = "\
// Recorded from a session. Edit freely.
// `steps` are what was done: glides, clicks and drags, with long idle time
// shortened. `Check` steps among them were suggested at a checkpoint by what
// changed since the one before; `expect` holds the checks suggested by what
// changed since the last checkpoint (or the start). Keep the ones you want
// checked and delete the rest. A `Group` is a run of steps a checkpoint was
// named for; its name leads the report of every step in it.
";
