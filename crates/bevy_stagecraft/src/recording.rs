//! What a recording makes of each scenario, and the files it writes, below both the recorder
//! and its pages.

#![expect(
    clippy::redundant_pub_crate,
    reason = "`unreachable_pub` forbids `pub` here"
)]

use core::fmt;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use bevy::ecs::component::Component;

use crate::{
    annotation::Disabled,
    capture::{CaptureError, Frame},
    player::{ScenarioReport, ScenarioStatus},
    trace::ScenarioTrace,
    variant::repeated_name_text,
};

#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct CaptureMeta {
    /// `0` is before the first step.
    pub frame: u32,
    pub failed: bool,
}

#[derive(Debug, Clone)]
pub struct Capture {
    pub meta: CaptureMeta,
    pub frame: Frame,
}

#[derive(Debug)]
#[non_exhaustive]
pub enum RecordError {
    Io(PathBuf, io::Error),
    Capture(CaptureError),
    /// The name that two of the recorder's variants share.
    RepeatedVariant(String),
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(path, error) => write!(f, "{}: {error}", path.display()),
            Self::Capture(error) => write!(f, "{error}"),
            Self::RepeatedVariant(name) => f.write_str(&repeated_name_text(name)),
        }
    }
}

impl core::error::Error for RecordError {}

impl From<CaptureError> for RecordError {
    fn from(error: CaptureError) -> Self {
        Self::Capture(error)
    }
}

/// Why one scenario could not be played to its end; the others still run.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScenarioError {
    NeverSettled,
    NeverFinished,
    /// The app has `GalleryPlugin`, which advances the player itself; build it without.
    ExternallyDriven,
    /// Probably no usable GPU; try `WGPU_BACKEND=vulkan` with lavapipe.
    NoPictures {
        missing: u32,
    },
    /// The closure given to `Recorder::new` or `Recorder::settle` panicked, or building the app
    /// around the former did.
    Panicked(String),
}

impl fmt::Display for ScenarioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NeverSettled => write!(f, "the app never settled"),
            Self::NeverFinished => write!(f, "the scenario never finished"),
            Self::ExternallyDriven => write!(
                f,
                "a `Recorder` cannot play on an app with `GalleryPlugin`, which advances the \
                 player itself; build the app without it"
            ),
            Self::NoPictures { missing } => write!(
                f,
                "{missing} picture(s) never came back from the GPU; is there a (software) Vulkan \
                 driver and is WGPU_BACKEND set?"
            ),
            Self::Panicked(message) => f.write_str(message),
        }
    }
}

impl core::error::Error for ScenarioError {}

#[derive(Debug, Clone)]
pub enum RecordingOutcome {
    Played {
        report: Box<ScenarioReport>,
        pictures: usize,
        trace: Option<ScenarioTrace>,
    },
    /// Its variant does not run it.
    Skipped,
    Disabled(Disabled),
    Errored(ScenarioError),
}

#[derive(Debug, Clone)]
pub struct ScenarioRecording {
    pub name: String,
    pub variant: String,
    pub group: String,
    pub slug: String,
    pub tags: Vec<String>,
    pub should_fail: Option<String>,
    /// [`crate::Recorder::record`] wrote the folder `slug` names; [`crate::index::index_html`] links into
    /// it only then.
    pub folder: bool,
    pub outcome: RecordingOutcome,
}

impl ScenarioRecording {
    /// A skipped or disabled scenario counts as passed, as a [`crate::FileResult`] does.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.status().is_success()
    }

    #[must_use]
    pub fn failed(&self) -> bool {
        !self.passed()
    }

    #[must_use]
    pub fn failed_as_expected(&self) -> bool {
        self.status() == ScenarioStatus::FailedAsExpected
    }

    #[must_use]
    pub fn status(&self) -> ScenarioStatus {
        match &self.outcome {
            RecordingOutcome::Played { report, .. } => report.status(self.should_fail.is_some()),
            RecordingOutcome::Skipped | RecordingOutcome::Disabled(_) => ScenarioStatus::Passed,
            RecordingOutcome::Errored(_) => ScenarioStatus::Failed,
        }
    }

    #[must_use]
    pub const fn skipped(&self) -> bool {
        matches!(self.outcome, RecordingOutcome::Skipped)
    }

    #[must_use]
    pub const fn is_disabled(&self) -> bool {
        matches!(self.outcome, RecordingOutcome::Disabled(_))
    }

    #[must_use]
    pub const fn report(&self) -> Option<&ScenarioReport> {
        match &self.outcome {
            RecordingOutcome::Played { report, .. } => Some(report),
            _ => None,
        }
    }

    #[must_use]
    pub const fn trace(&self) -> Option<&ScenarioTrace> {
        match &self.outcome {
            RecordingOutcome::Played { trace, .. } => trace.as_ref(),
            _ => None,
        }
    }

    #[must_use]
    pub const fn pictures(&self) -> usize {
        match &self.outcome {
            RecordingOutcome::Played { pictures, .. } => *pictures,
            _ => 0,
        }
    }

    /// Why [`Self::failed`]; empty when it passed.
    #[must_use]
    pub fn failures(&self) -> Vec<String> {
        match &self.outcome {
            RecordingOutcome::Played { report, .. } => {
                report.failure_lines(self.should_fail.as_deref())
            }
            RecordingOutcome::Errored(error) => vec![error.to_string()],
            RecordingOutcome::Skipped | RecordingOutcome::Disabled(_) => Vec::new(),
        }
    }
}

/// The pictures written for one scenario, as paths below its folder.
#[derive(Debug, Clone, Default)]
pub(crate) struct PictureFiles {
    pub(crate) frames: Vec<String>,
    pub(crate) filmstrip: Option<String>,
    pub(crate) gif: Option<String>,
    pub(crate) screenshots: Vec<String>,
}

pub(crate) fn create_dir(path: &Path) -> Result<(), RecordError> {
    fs::create_dir_all(path).map_err(|error| RecordError::Io(path.to_path_buf(), error))
}

pub(crate) fn write_file(path: &Path, bytes: &[u8]) -> Result<(), RecordError> {
    fs::write(path, bytes).map_err(|error| RecordError::Io(path.to_path_buf(), error))
}
