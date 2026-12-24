//! The [`Scenario::run_in`] family, which plays a scenario to the end in one call.

use bevy::{
    app::{App, Plugin},
    ecs::{entity::Entity, query::With, world::World},
    math::{UVec2, Vec2},
    window::{PrimaryWindow, Window},
};

use super::{
    ScenarioPlayer, ScenarioPlayerPlugin, ScenarioReport, catch_panics, sync_error_handler,
    with_panics,
};
use crate::{
    check::suggest::NoiseFilter,
    headless::{ExternallyDriven, HeadlessPlugins},
    scenario::{Scenario, restore_rem_size},
    script::check_scale_factor,
    trace::ScenarioTrace,
    window_change::set_window,
};

const SETTLE_FRAMES: usize = 2;

const EXTERNALLY_DRIVEN: &str = "`run_in` cannot play on an app with `GalleryPlugin`, which \
                                 advances the player itself; use an app without it";

impl Scenario {
    /// Gets [`ScenarioPlayerPlugin`] if the app lacks it, even after the app is finished.
    /// The window size and scale factor the scenario sets or changes stay on the primary window.
    /// Clears the player's [`ScenarioPlayer::pause_before`] point, so the run does not halt.
    /// What an earlier run left down is released, in updates of its own, before the setup.
    /// On an app with `GalleryPlugin` nothing runs and the report is a failed setup.
    pub fn run_in(&self, app: &mut App) -> ScenarioReport {
        self.play_in(app, None).0
    }

    pub fn run_in_traced(
        &self,
        app: &mut App,
        filter: NoiseFilter,
    ) -> (ScenarioReport, ScenarioTrace) {
        let (report, trace) = self.play_in(app, Some(filter));
        (
            report,
            trace.unwrap_or_else(|| ScenarioTrace::new(NoiseFilter::nothing())),
        )
    }

    #[must_use]
    pub fn run_headless_traced(&self) -> (ScenarioReport, ScenarioTrace) {
        self.run_in_traced(&mut self.headless_app(), NoiseFilter::default())
    }

    fn play_in(
        &self,
        app: &mut App,
        filter: Option<NoiseFilter>,
    ) -> (ScenarioReport, Option<ScenarioTrace>) {
        // Nothing here would advance the player, so the loop below would never end.
        if app.world().contains_resource::<ExternallyDriven>() {
            let report = ScenarioReport {
                name: self.name().into(),
                setup_failure: Some(EXTERNALLY_DRIVEN.into()),
                finished: true,
                ..ScenarioReport::default()
            };
            return (report, None);
        }
        if !app.world().contains_resource::<ScenarioPlayer>() {
            // `add_plugins` refuses once the app is finished; build by hand.
            Plugin::build(&ScenarioPlayerPlugin, app);
        }
        // An earlier run's handler would take the panics of the frames below.
        if let Some(mut player) = app.world_mut().get_resource_mut::<ScenarioPlayer>() {
            player.drop_run();
        }
        sync_error_handler(app.world_mut());
        let ((setup, rem_before), panics) = catch_panics(app, |app| {
            release_earlier_input(app);
            self.fit_primary_window(app.world_mut());
            let rem_before = self.fit_rem_size(app.world_mut());
            let setup = self.run_setup(app.world_mut());
            for _ in 0..SETTLE_FRAMES {
                app.update();
            }
            (setup, rem_before)
        });
        if let Some(mut player) = app.world_mut().get_resource_mut::<ScenarioPlayer>() {
            if let Some(filter) = filter {
                player.enable_trace(filter);
            }
            player.start_after_setup(self.clone(), with_panics(setup, &panics));
        }
        // A panic in the first update should be caught too.
        sync_error_handler(app.world_mut());
        while app
            .world()
            .get_resource::<ScenarioPlayer>()
            .is_some_and(ScenarioPlayer::is_active)
        {
            app.update();
        }
        sync_error_handler(app.world_mut());
        let trace = app
            .world_mut()
            .get_resource_mut::<ScenarioPlayer>()
            .and_then(|mut player| player.take_trace());
        let report = app
            .world()
            .get_resource::<ScenarioReport>()
            .cloned()
            .unwrap_or_default();
        // The app was handed in, so restore its text size.
        restore_rem_size(app.world_mut(), rem_before);
        (report, trace)
    }

    fn fit_primary_window(&self, world: &mut World) {
        let scale = self
            .scale()
            .filter(|scale| check_scale_factor(*scale).is_ok());
        let size = self
            .window()
            .map(|(width, height)| UVec2::new(width, height).as_vec2());
        if scale.is_none() && size.is_none() {
            return;
        }
        let windows: Vec<(Entity, Vec2, Option<f32>)> = world
            .query_filtered::<(Entity, &Window), With<PrimaryWindow>>()
            .iter(world)
            .map(|(entity, window)| {
                let resolution = &window.resolution;
                (
                    entity,
                    resolution.size(),
                    resolution.scale_factor_override(),
                )
            })
            .collect();
        for (window, old_size, old_scale) in windows {
            set_window(world, window, size.unwrap_or(old_size), scale.or(old_scale));
        }
    }

    #[must_use]
    pub fn run_headless(&self) -> ScenarioReport {
        self.run_in(&mut self.headless_app())
    }

    /// Add what the scenario needs (for example [`crate::script::Registry::install`]) before [`Scenario::run_in`].
    pub fn headless_app(&self) -> App {
        let mut plugins = HeadlessPlugins::default();
        if let Some((width, height)) = self.window() {
            plugins = plugins.with_window_size(width, height);
        }
        if let Some(scale_factor) = self.scale() {
            plugins = plugins.with_scale_factor(scale_factor);
        }
        let mut app = App::new();
        app.add_plugins(plugins);
        app.finish();
        app.cleanup();
        app
    }
}

/// Run before the setup, so that what the app does on a release does not reach the new scenario.
fn release_earlier_input(app: &mut App) {
    let releases = app
        .world()
        .get_resource::<ScenarioPlayer>()
        .is_some_and(ScenarioPlayer::has_releases);
    if releases {
        // A state or message set on the release takes effect only in the next update.
        for _ in 0..SETTLE_FRAMES {
            app.update();
        }
    }
}
