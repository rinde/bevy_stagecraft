//! Recording a scenario from a real session.
//!
//! Only the primary window is recorded, and nothing carrying [`crate::NotUnderTest`] is named as a target.
//! An [`AppExit`](bevy::app::AppExit) during a recording stops and saves it.

use core::fmt;
use std::path::PathBuf;

use bevy::{
    app::{App, Last, OnAppExitSystems, Plugin, PreUpdate},
    ecs::{
        entity::Entity,
        message::Message,
        query::With,
        resource::Resource,
        schedule::{IntoScheduleConfigs, SystemSet},
        world::World,
    },
    input::InputSystems,
    math::Vec2,
    window::{PrimaryWindow, Window},
};

mod checkpoint_keys;
mod hooks;
mod log;
mod recorder;
mod saved;
mod setup_files;
mod target;

pub use hooks::{DEFAULT_CHECKPOINT_KEY, SessionHooks};
pub use log::{LoggedSteps, RecordedEvent, RecordedKind, StepOptions, read_log, steps_from_events};
pub use recorder::{SessionRecorder, add_check, checkpoint, checkpoint_named, start, stop};
pub use saved::{Checkpoint, SavedSession};

use checkpoint_keys::take_checkpoints;
use recorder::{record_session, save_on_exit};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionSystems {
    /// Runs before `InputSystems` so the app never sees the key, and before [`SessionSystems::Record`].
    Checkpoint,
    /// Runs after the gallery has sorted the real input, so what it removed is not logged.
    Record,
}

#[derive(Resource, Debug, Clone)]
pub struct SessionConfig {
    pub dir: PathBuf,
    pub hooks: SessionHooks,
    pub options: StepOptions,
}

/// Without [`CursorOverlayPlugin`](crate::overlay::CursorOverlayPlugin) the name prompt is
/// invisible; set [`SessionHooks::checkpoint_names`] to `false` then.
#[derive(Debug, Clone)]
pub struct SessionPlugin {
    config: SessionConfig,
}

impl SessionPlugin {
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            config: SessionConfig {
                dir: dir.into(),
                hooks: SessionHooks::default(),
                options: StepOptions::default(),
            },
        }
    }

    #[must_use]
    pub fn with_hooks(mut self, hooks: SessionHooks) -> Self {
        self.config.hooks = hooks;
        self
    }

    #[must_use]
    pub const fn with_options(mut self, options: StepOptions) -> Self {
        self.config.options = options;
        self
    }
}

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.config.clone())
            .init_resource::<SessionRecorder>()
            .add_message::<CheckpointTaken>()
            .configure_sets(
                PreUpdate,
                SessionSystems::Checkpoint
                    .before(InputSystems)
                    .before(SessionSystems::Record),
            )
            .add_systems(
                PreUpdate,
                (
                    take_checkpoints.in_set(SessionSystems::Checkpoint),
                    record_session.in_set(SessionSystems::Record),
                ),
            )
            .add_systems(Last, save_on_exit.in_set(OnAppExitSystems));
    }
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SessionError {
    Failed(String),
    /// The file holds something else than was last written to it, so it was not rewritten.
    Edited {
        path: PathBuf,
    },
    /// The session ended but its file was not written; [`SavedSession::save`] tries again.
    Unsaved {
        reason: String,
        session: Box<SavedSession>,
    },
}

impl SessionError {
    fn new(message: impl Into<String>) -> Self {
        Self::Failed(message.into())
    }
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed(reason) | Self::Unsaved { reason, .. } => f.write_str(reason),
            Self::Edited { path } => write!(
                f,
                "{} was edited since it was last written, so it was left as it is",
                path.display()
            ),
        }
    }
}

impl core::error::Error for SessionError {}

#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointTaken {
    pub number: usize,
    pub candidates: usize,
}

fn primary_window(world: &mut World) -> Option<(Entity, Option<Vec2>)> {
    let entity = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .iter(world)
        .next()?;
    let cursor = world
        .get::<Window>(entity)
        .and_then(Window::cursor_position);
    Some((entity, cursor))
}
