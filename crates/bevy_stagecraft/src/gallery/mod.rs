//! The gallery: the app under test in one window, the scenario list in a second.
//!
//! The script owns the primary window's real input until **Take over**, and the
//! app's reset hook must not despawn the gallery's, overlay's or Scenarios cameras.

use alloc::sync::Arc;
use std::path::PathBuf;

use bevy::{
    app::{
        App, First, Last, MainScheduleOrder, OnAppExitSystems, Plugin, PostUpdate, PreUpdate,
        Startup, Update,
    },
    ecs::{
        message::MessageUpdateSystems,
        schedule::{IntoScheduleConfigs, ScheduleLabel, SystemSet},
        system::Res,
        world::World,
    },
    picking::{PickingSystems, events::pointer_events, input::PointerInputSettings},
    time::TimeSystems,
    window::{ExitSystems, close_when_requested},
};

mod catalog;
mod clock;
mod control;
mod input;
mod pick;
mod run;
mod state;
mod ui;
mod watch;

#[doc(hidden)]
pub use crate::overlay::PacedUpdate;
pub use catalog::{Gallery, GalleryEntry, GalleryGroup, WATCH_INTERVAL};
pub use input::scenarios_pointer;
pub use state::{
    GalleryAction, GalleryPhase, GalleryRunReport, GalleryState, GalleryTab, HiddenList,
    NoisePreset, PendingStep, Picking, Recording, ScenarioOutcome, ScenarioResult, Speed,
    Suggestions, TraceWorld,
};
pub use ui::{
    GalleryToolbar, RECORDING_WINDOW_SIZE, SCENARIOS_WINDOW_SIZE, ScenariosCamera, ScenariosWindow,
};

use crate::{
    check::suggest::NoiseFilter,
    headless::{ExternallyDriven, add_click_timing},
    input::{SyntheticInputPlugin, SyntheticInputSystems},
    overlay::CursorOverlayPlugin,
    player::{ScenarioPlayerPlugin, ScenarioSystems},
    session::{SessionConfig, SessionHooks, SessionPlugin, SessionSystems},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reload {
    Changed(usize),
    Added(usize),
}

/// One second: see [`GalleryPlugin::with_loop_pause`].
pub const DEFAULT_LOOP_PAUSE: u16 = 60;

#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct AfterLast;

type ResetFn = dyn Fn(&mut World) + Send + Sync;

#[derive(bevy::ecs::resource::Resource, Clone)]
pub(crate) struct GalleryReset(pub(crate) Arc<ResetFn>);

impl core::fmt::Debug for GalleryReset {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("GalleryReset(..)")
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GallerySystems {
    /// Runs before `SyntheticInput` is drained so synthetic input is never caught.
    Input,
    Requests,
    Drive,
    /// Spawns the Scenarios window, its camera and its pointer, in `Startup`.
    Setup,
    /// Puts the script's cursor on the primary window, in `PreUpdate`.
    AssertCursor,
    /// Puts the real cursor back on the primary window, in `PostUpdate`.
    RestoreCursor,
    /// Reads changed scenario files again, in `Update`.
    Reload,
    /// Updates the Scenarios window, in `Update`.
    Ui,
    /// Takes keys and requests and sets the clock, in `First` before `TimeSystems`.
    Clock,
    /// Handles closed windows and the app's `AppExit`, in `Update` and `Last`.
    Exit,
}

/// Plays a catalog of scenarios in a second window, in a loop.
///
/// Needs windowing and rendering plugins. Adds [`SyntheticInputPlugin`],
/// [`ScenarioPlayerPlugin`] and [`CursorOverlayPlugin`] unless present.
///
/// ```no_run
/// use bevy::prelude::*;
/// use bevy_stagecraft::{Gallery, GalleryPlugin, Scenario};
///
/// App::new()
///     .add_plugins(DefaultPlugins)
///     .add_plugins(
///         GalleryPlugin::new(Gallery::new().group("Basics", [Scenario::new("empty")]))
///             .with_reset(|_world| { /* put the app's state back */ }),
///     )
///     .run();
/// ```
#[derive(Debug, Clone)]
pub struct GalleryPlugin {
    gallery: Gallery,
    reset: Option<GalleryReset>,
    export_dir: PathBuf,
    loop_pause: u16,
    session_hooks: SessionHooks,
    run_all: bool,
    tag: Option<String>,
    filter: Option<String>,
    recording_only: bool,
}

impl GalleryPlugin {
    #[must_use]
    pub fn new(gallery: Gallery) -> Self {
        Self {
            gallery,
            reset: None,
            export_dir: PathBuf::from("gallery-export"),
            loop_pause: DEFAULT_LOOP_PAUSE,
            session_hooks: SessionHooks::default(),
            run_all: false,
            tag: None,
            filter: None,
            recording_only: false,
        }
    }

    /// Plays every entry once, failing ones included, then exits with
    /// [`bevy::app::AppExit::error`] if any failed, if there was nothing to play
    /// or if the run ended early. The controls do nothing meanwhile.
    #[must_use]
    pub const fn with_run_all(mut self) -> Self {
        self.run_all = true;
        self
    }

    /// Starts with the catalog filtered by `tag` ([`GalleryAction::SelectTag`]).
    /// A tag no entry carries filters nothing, and the status line says so.
    #[must_use]
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    /// Starts with the Filter field set to `filter`, matching as the field does.
    /// One match is selected and plays at once, several are listed with nothing
    /// selected, none warns. [`Self::with_run_all`] then plays only the matches
    /// and exits with an error when there are none.
    #[must_use]
    pub fn with_filter(mut self, filter: impl Into<String>) -> Self {
        self.filter = Some(filter.into());
        self
    }

    /// Shrinks the Scenarios window to [`RECORDING_WINDOW_SIZE`] and leaves it only the
    /// Record / Stop recording button (and Retry save after a failed write) and the status line.
    #[must_use]
    pub const fn with_recording_only(mut self) -> Self {
        self.recording_only = true;
        self
    }

    /// Ignored when the app added its own [`SessionPlugin`].
    #[must_use]
    pub fn with_session_hooks(mut self, hooks: SessionHooks) -> Self {
        self.session_hooks = hooks;
        self
    }

    /// Runs before the scenario's own setup on every run.
    #[must_use]
    pub fn with_reset(mut self, reset: impl Fn(&mut World) + Send + Sync + 'static) -> Self {
        self.reset = Some(GalleryReset(Arc::new(reset)));
        self
    }

    #[must_use]
    pub fn with_export_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.export_dir = dir.into();
        self
    }

    /// How long a finished run stays before it loops, in sixtieths of a second of real
    /// time, whatever the speed and the update rate.
    #[must_use]
    pub const fn with_loop_pause(mut self, sixtieths: u16) -> Self {
        self.loop_pause = sixtieths;
        self
    }
}

impl GalleryPlugin {
    fn initial_state(&self, noise: NoiseFilter) -> GalleryState {
        let mut state = GalleryState::new(self.export_dir.clone(), self.loop_pause, noise);
        state.tag.clone_from(&self.tag);
        if let Some(filter) = &self.filter {
            seed_filter(&mut state, &self.gallery, filter, self.run_all);
        }
        if self.run_all {
            state.begin_run_all();
        }
        if let Some(why) = self.gallery.refusal() {
            state.status = why;
        }
        state
    }
}

impl Plugin for GalleryPlugin {
    fn build(&self, app: &mut App) {
        disable_window_tabbing();
        if !app.is_plugin_added::<SyntheticInputPlugin>() {
            app.add_plugins(SyntheticInputPlugin);
        }
        if !app.is_plugin_added::<ScenarioPlayerPlugin>() {
            app.add_plugins(ScenarioPlayerPlugin);
        }
        if !app.is_plugin_added::<CursorOverlayPlugin>() {
            app.add_plugins(CursorOverlayPlugin);
        }
        if !app.is_plugin_added::<SessionPlugin>() {
            app.add_plugins(
                SessionPlugin::new(self.export_dir.clone()).with_hooks(self.session_hooks.clone()),
            );
        }
        let noise = app.world().get_resource::<SessionConfig>().map_or_else(
            || self.session_hooks.noise().clone(),
            |config| config.hooks.noise().clone(),
        );
        let state = self.initial_state(noise);
        app.init_resource::<PointerInputSettings>()
            .init_resource::<input::ScenariosScroll>()
            .init_resource::<input::RealCursor>()
            .init_resource::<input::PickClicks>()
            .init_resource::<input::FocusRingBeforeClick>()
            .insert_resource(ExternallyDriven)
            .insert_resource(self.gallery.clone())
            .insert_resource(state);
        if self.recording_only {
            app.insert_resource(ui::RecordingOnly);
        }
        if let Some(reset) = &self.reset {
            app.insert_resource(reset.clone());
        }
        app.configure_sets(
            PreUpdate,
            (
                GallerySystems::Input,
                GallerySystems::Requests,
                GallerySystems::Drive,
            )
                .chain()
                .before(SyntheticInputSystems::Drain),
        )
        .configure_sets(
            PreUpdate,
            GallerySystems::Drive.in_set(ScenarioSystems::Play),
        )
        // Input the gallery removed must not reach a recording.
        .configure_sets(
            PreUpdate,
            (
                SessionSystems::Record.after(GallerySystems::Requests),
                SessionSystems::Checkpoint.after(GallerySystems::Input),
            ),
        )
        .add_systems(
            Startup,
            (ui::spawn_window, input::spawn_scenarios_pointer).in_set(GallerySystems::Setup),
        )
        .add_systems(
            PreUpdate,
            (
                (
                    input::save_real_cursor,
                    input::blur_filter,
                    input::route_real_input,
                    input::drop_real_motion,
                )
                    .chain()
                    .in_set(GallerySystems::Input),
                pick::update.in_set(GallerySystems::Requests),
                control::drive.in_set(GallerySystems::Drive),
                input::assert_script_cursor
                    .in_set(GallerySystems::AssertCursor)
                    .after(SyntheticInputSystems::Drain),
                input::save_focus_ring
                    .after(PickingSystems::PostInput)
                    .before(pointer_events),
            ),
        )
        .add_systems(
            PostUpdate,
            input::restore_real_cursor.in_set(GallerySystems::RestoreCursor),
        )
        .add_systems(Last, control::keep_trace.after(ScenarioSystems::Trace));
        add_update_systems(app);
        add_clock_systems(app);
        add_end_systems(app);
    }

    fn finish(&self, _app: &mut App) {
        self.gallery.log_first_scan_errors();
        self.gallery.log_refusal();
    }
}

fn add_update_systems(app: &mut App) {
    app.add_systems(
        Update,
        (
            watch::reload_changed_files.in_set(GallerySystems::Reload),
            (
                ui::rebuild_catalog.after(watch::reload_changed_files),
                ui::place_scenarios_window,
                (ui::scroll_catalog, ui::follow_steps, ui::reveal_selected).chain(),
                ui::split_panels,
                ui::style_controls,
                ui::filter_entries,
                ui::name_failed_variants,
                ui::update_labels,
                ui::update_details,
            )
                .in_set(GallerySystems::Ui),
        ),
    );
}

/// What the clock follows must be settled before it moves.
fn add_clock_systems(app: &mut App) {
    add_click_timing(app, clock::time_clicks);
    app.init_resource::<clock::DrivenFrames>().add_systems(
        First,
        (
            input::route_keys,
            control::apply_requests,
            clock::follow_script,
        )
            .chain()
            .in_set(GallerySystems::Clock)
            .after(MessageUpdateSystems)
            .before(TimeSystems),
    );
}

fn add_window_exit_systems(app: &mut App) {
    app.add_systems(
        Update,
        input::exit_with_either_window.in_set(GallerySystems::Exit),
    )
    .add_systems(
        Last,
        (
            // Bevy can close a window and exit with success in one `Last`, before `Update` sees it.
            input::exit_with_either_window
                .run_if(|state: Res<GalleryState>| state.is_running_all()),
            input::ignore_app_exit,
        )
            .chain()
            .in_set(GallerySystems::Exit)
            .after(close_when_requested)
            .after(ExitSystems)
            // Winit drops every window there on an exit.
            .before(OnAppExitSystems),
    );
    // An app system in `Last` may write `AppExit` after the systems above have run.
    app.init_schedule(AfterLast)
        .add_systems(AfterLast, control::cut_run_short);
    if let Some(mut order) = app.world_mut().get_resource_mut::<MainScheduleOrder>() {
        order.insert_after(Last, AfterLast);
    }
}

fn add_end_systems(app: &mut App) {
    add_window_exit_systems(app);
    app.add_systems(
        PreUpdate,
        control::name_typed_recording.after(SessionSystems::Record),
    )
    .add_systems(
        Last,
        control::name_recording_on_exit
            .after(input::ignore_app_exit)
            .before(OnAppExitSystems),
    );
}

fn seed_filter(state: &mut GalleryState, gallery: &Gallery, filter: &str, run_all: bool) {
    filter.clone_into(&mut state.filter);
    let shown = gallery.listed(filter, state.tag_in_force(gallery));
    match shown.as_slice() {
        [] => bevy::log::warn!("no scenario matches the filter {filter:?}"),
        [only] if !run_all => state.request(GalleryAction::Select(*only)),
        _ => {}
    }
}

/// Runs before winit creates the first window; the setting is process-wide.
#[cfg(target_os = "macos")]
fn disable_window_tabbing() {
    let Some(main_thread) = objc2::MainThreadMarker::new() else {
        bevy::log::warn!("not on the main thread: macOS may put the Scenarios window in a tab");
        return;
    };
    objc2_app_kit::NSWindow::setAllowsAutomaticWindowTabbing(false, main_thread);
}

#[cfg(not(target_os = "macos"))]
const fn disable_window_tabbing() {}
