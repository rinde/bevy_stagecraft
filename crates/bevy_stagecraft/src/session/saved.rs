//! A recorded session as it is written, and rewritten when its checks are ticked.

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::{SessionError, setup_files::SetupFiles};
use crate::{
    check::Check,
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
}

impl SavedSession {
    /// Writes the script to `path`, creating its directory, after the files the setup captured:
    /// those gone from the recording's directory are written again, and a `path` in another
    /// directory gets copies next to it.
    /// # Errors
    ///
    /// [`SessionError`] when the script or a file cannot be written, or `path`'s directory holds
    /// a different file of a captured file's name.
    pub fn save(&self) -> Result<(), SessionError> {
        let dir = self.path.parent().unwrap_or_else(|| Path::new(""));
        self.setup_files.restore(dir).map_err(SessionError::new)?;
        write_script(&self.path, &self.script)
    }

    /// The checkpoints' checks stay as they are.
    /// # Errors
    ///
    /// [`SessionError`] when the script or file cannot be written.
    pub fn save_expect(&mut self, expect: Vec<Check>) -> Result<(), SessionError> {
        self.script.expect = expect;
        self.save()
    }

    /// A checkpoint with no entry in `at_checkpoints` gets no checks.
    /// # Errors
    ///
    /// [`SessionError`] when the script or file cannot be written.
    pub fn save_checks(
        &mut self,
        at_checkpoints: &[Vec<Check>],
        expect: Vec<Check>,
    ) -> Result<(), SessionError> {
        self.script.steps = with_checks(&self.recorded, &self.checkpoints, at_checkpoints);
        self.script.expect = expect;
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

fn write_script(path: &Path, script: &Script) -> Result<(), SessionError> {
    let ron = script
        .to_ron()
        .map_err(|error| SessionError::new(error.to_string()))?;
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(path, format!("{HEADER}{ron}\n")))
        .map_err(|error| SessionError::new(format!("cannot write {}: {error}", path.display())))
}

impl SavedSession {
    #[must_use]
    pub fn describe(&self) -> String {
        format!(
            "Saved {} ({} steps)",
            self.path.display(),
            flatten(&self.script.steps).len()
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
