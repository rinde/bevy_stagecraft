//! Scripted pointer and keyboard scenarios for Bevy UI.
//!
//! Takes Bevy types only; knows nothing about any game.

extern crate alloc;

pub mod annotation;
#[cfg(feature = "record")]
pub mod capture;
pub mod check;
pub mod extension;
pub mod files;
#[cfg(feature = "gallery")]
pub mod gallery;
pub mod headless;
#[cfg(feature = "record")]
pub mod index;
pub mod input;
#[cfg(feature = "record")]
pub mod json_report;
mod outcome;
pub mod overlay;
pub mod player;
pub mod probe;
mod problem;
#[cfg(feature = "record")]
pub mod recorder;
#[cfg(feature = "record")]
mod recording;
mod report;
mod ron_text;
#[cfg(test)]
mod round_trip;
pub mod save;
pub mod scenario;
mod scene_file;
pub mod script;
pub mod session;
#[cfg(test)]
mod system_sets;
pub mod targets;
#[cfg(test)]
mod test_dir;
mod tooling;
pub mod trace;
mod type_lookup;
pub mod variant;
mod window_change;
pub mod wording;

pub use annotation::{Disabled, TAGS_ENV, TagFilter};
#[cfg(feature = "record")]
pub use capture::{CaptureError, Frame};
pub use check::{
    AppCheck, Check, Comparison, CountOf, FieldOf, Measure, ReflectAppCheck, ScreenshotRecord,
    ScreenshotResult, ScreenshotSettings, TextMatch, Tolerance, Unit, Value,
    pick::{
        AppCheckForm, FieldValue, Picked, PickedForm, app_check_forms, checks_that_hold, node_at,
        subject_of, target_alternatives,
    },
    suggest::{DEFAULT_IGNORED, NoiseFilter, SnapshotChange, WorldSnapshot, suggest_checks},
    tree_snapshot,
};
pub use extension::{
    AppAction, AppActionValue, AppCheckValue, AppField, AppSetup, AppSetupValue, AppTarget,
    AppTargetValue, AppType, AppValue, AppVariant, AppView, AppViewValue, Extension,
    ReflectAppAction, ReflectAppSetup, ReflectAppTarget, ReflectAppView, Setup, SeveralAppTypes,
    View, app_type,
};
pub use files::{
    FileOutcome, FileResult, load_ron_file, ron_files, run_ron_files, run_ron_tagged,
    run_ron_tests, run_ron_tests_with_variants, run_ron_variants,
};
#[cfg(feature = "gallery")]
pub use gallery::{
    Gallery, GalleryAction, GalleryEntry, GalleryGroup, GalleryPlugin, GalleryRunReport,
    GalleryState, GallerySystems, GalleryTab, NoisePreset, RECORDING_WINDOW_SIZE, ScenarioOutcome,
    ScenarioResult, ScenariosCamera, ScenariosWindow, Speed, Suggestions, TraceWorld,
};
pub use headless::{
    ClickTimingSystems, DEFAULT_SCALE_FACTOR, DEFAULT_WINDOW_SIZE, FRAME_STEP, HeadlessPlugins,
};
pub use input::{
    Keystroke, SyntheticEvent, SyntheticInput, SyntheticInputPlugin, SyntheticInputSystems,
    keystroke,
};
pub use overlay::{
    CursorOverlayPlugin, OverlayCamera, OverlaySystems, OverlayTheme, checkpoint_text, checks_text,
};
pub use player::{
    CheckKind, CheckRecord, Outcome, ScenarioPlayer, ScenarioPlayerPlugin, ScenarioReport,
    ScenarioStatus, ScenarioSystems, StepRecord,
};
pub use probe::Probe;
#[cfg(feature = "record")]
pub use recorder::{
    Capture, CaptureMeta, Captures, Checked, RecordError, Recorder, RecorderPlugins,
    RecorderSystems, RecorderTarget, Recording, RecordingOutcome, ScenarioError, ScenarioRecording,
};
pub use save::{SCENE_SUFFIX, SaveError, SavedSetup, save_setup};
pub use scenario::{
    CheckResult, FlatStep, GROUP_SEPARATOR, Modifiers, Scenario, Step, flatten, with_group_path,
};
pub use script::{
    ExportError, FORMAT_VERSION, LoadError, OLDEST_FORMAT_VERSION, Registry, Script, export_ron,
};
pub use session::{
    Checkpoint, CheckpointTaken, DEFAULT_CHECKPOINT_KEY, LoggedSteps, RecordedEvent, RecordedKind,
    SavedSession, SessionConfig, SessionError, SessionHooks, SessionPlugin, SessionRecorder,
    SessionSystems, StepOptions, read_log, steps_from_events,
};
pub use targets::{
    DEFAULT_ACTION_TIMEOUT, NotUnderTest, ResolvedTarget, Target, WidgetRole, entity_of, resolve,
};
pub use trace::{
    ScenarioTrace, StepTrace, StepView, TargetTrace, TraceCaptured, TraceCheck, TracePoint, UiLine,
    step_title,
};
pub use variant::{DEFAULT_VARIANT_NAME, Variant};
pub use wording::{
    TargetDescriptions, current_step_text, describe_step, describe_target, last_pointer_target,
};
