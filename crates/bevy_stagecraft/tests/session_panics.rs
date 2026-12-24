#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup, and the app under test panics on purpose"
)]

mod common;

use std::path::Path;

use bevy::{input::ButtonState, prelude::*};
use bevy_stagecraft::{
    AppCheck, AppSetup, AppTarget, AppView, CheckResult, HeadlessPlugins, NoiseFilter, Probe,
    ReflectAppCheck, ReflectAppSetup, ReflectAppTarget, ReflectAppView, ResolvedTarget,
    SessionPlugin, SessionRecorder, save::save_setup, session,
};
use common::{dir, real_button, real_move};

#[derive(Resource, PartialEq, Eq, Clone, Copy)]
enum Broken {
    Capture,
    Current,
    At,
    Facts,
}

fn blow_up_if(world: &World, part: Broken) {
    assert!(
        world.get_resource::<Broken>() != Some(&part),
        "the app blew up"
    );
}

#[derive(Reflect, Debug, Clone)]
#[reflect(AppSetup)]
enum Setups {
    Plain,
}

impl AppSetup for Setups {
    fn build(&self, _world: &mut World) -> Result<(), String> {
        Ok(())
    }

    fn capture(world: &mut World, _dir: &Path, _stem: &str) -> Result<Option<Self>, String> {
        blow_up_if(world, Broken::Capture);
        Ok(Some(Self::Plain))
    }
}

#[derive(Reflect, Debug, Clone)]
#[reflect(AppView)]
enum Views {
    Plain,
}

impl AppView for Views {
    fn arrange(&self, _world: &mut World) {}

    fn current(world: &World) -> Option<Self> {
        blow_up_if(world, Broken::Current);
        Some(Self::Plain)
    }
}

#[derive(Reflect, Debug, Clone)]
#[reflect(AppTarget)]
enum Targets {
    Anywhere,
}

impl AppTarget for Targets {
    fn resolve(&self, _world: &World) -> Result<ResolvedTarget, String> {
        Ok(ResolvedTarget::at(Vec2::ZERO))
    }

    fn at(world: &World, _position: Vec2) -> Option<Self> {
        blow_up_if(world, Broken::At);
        Some(Self::Anywhere)
    }
}

#[derive(Reflect, Debug, Clone)]
#[reflect(AppCheck)]
enum Checks {
    Fine,
}

impl AppCheck for Checks {
    fn run(&self, _probe: &Probe<'_>) -> CheckResult {
        Ok(())
    }

    fn facts(probe: &Probe<'_>) -> Vec<Self> {
        blow_up_if(probe.world(), Broken::Facts);
        vec![Self::Fine]
    }
}

fn app(dir: &Path) -> App {
    let mut app = App::new();
    app.add_plugins((HeadlessPlugins::default(), SessionPlugin::new(dir)));
    app.world_mut().spawn(Camera2d);
    app.finish();
    app.cleanup();
    app.update();
    app
}

#[test]
fn a_panic_while_a_session_starts_is_an_error_and_keeps_the_recorder() {
    let dir = dir("session-panics-start");
    let mut app = app(&dir);
    for (broken, message) in [
        (
            Broken::Capture,
            "the app setup's `capture` panicked: the app blew up",
        ),
        (
            Broken::Current,
            "the app view's `current` panicked: the app blew up",
        ),
    ] {
        app.world_mut().insert_resource(broken);
        let error = session::start(app.world_mut(), "broken").expect_err("the app panics");
        assert!(error.to_string().contains(message), "{error}");
        assert!(!app.world().resource::<SessionRecorder>().is_recording());
    }

    app.world_mut().remove_resource::<Broken>();
    session::start(app.world_mut(), "mended").expect("starts");
}

#[test]
fn a_panic_in_the_facts_or_the_target_reader_keeps_the_recording() {
    for broken in [Broken::Facts, Broken::At] {
        let dir = dir("session-panics-recording");
        let mut app = app(&dir);
        app.world_mut().insert_resource(broken);
        session::start(app.world_mut(), "kept").expect("starts");
        real_move(&mut app, Vec2::new(20.0, 20.0));
        real_button(&mut app, ButtonState::Pressed);
        real_button(&mut app, ButtonState::Released);
        session::checkpoint(app.world_mut()).expect("takes a checkpoint");

        let saved = session::stop(app.world_mut()).expect("saves");

        assert!(saved.path.exists());
    }
}

#[test]
fn a_panicking_capture_fails_save_as_setup() {
    let dir = dir("session-panics-save");
    let mut app = app(&dir);
    app.world_mut().insert_resource(Broken::Capture);

    let error = save_setup(app.world_mut(), &dir, "saved", &NoiseFilter::default())
        .expect_err("the app panics");

    assert!(
        error
            .to_string()
            .contains("the app setup's `capture` panicked: the app blew up"),
        "{error}"
    );
}
