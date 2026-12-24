#![allow(
    clippy::expect_used,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

mod common;
mod responsive;

use std::fs;

use bevy::prelude::*;
use bevy_stagecraft::{
    HeadlessPlugins, Scenario, SessionPlugin, Step,
    session::{self, SavedSession},
};
use common::{button_center, dir, primary, real_click, real_move, resize_window};
use responsive::{Clicked, add_responsive_app, spawn_toolbar};

fn setup(world: &mut World) {
    world.spawn(Camera2d);
    spawn_toolbar(world);
}

fn headless() -> App {
    let mut app = App::new();
    app.add_plugins(HeadlessPlugins::default().with_window_size(800, 600));
    add_responsive_app(&mut app);
    app
}

fn recording(dir: &std::path::Path) -> App {
    let mut app = headless();
    app.add_plugins(SessionPlugin::new(dir));
    setup(app.world_mut());
    app.finish();
    app.cleanup();
    for _ in 0..3 {
        app.update();
    }
    session::start(app.world_mut(), "Resized").expect("recording starts");
    app
}

fn stop(app: &mut App) -> SavedSession {
    session::stop(app.world_mut()).expect("the session is saved")
}

fn click(app: &mut App, label: &str) {
    let at = button_center(app, label);
    real_move(app, at);
    real_click(app);
    for _ in 0..25 {
        app.update();
    }
}

fn size_and_layout(app: &mut App) -> (Vec2, Vec<Vec2>) {
    let window = primary(app);
    let size = app.world().get::<Window>(window).expect("window").size();
    let buttons = ["First", "Second"].map(|label| button_center(app, label));
    (size, buttons.to_vec())
}

fn resizes(saved: &SavedSession) -> Vec<Step> {
    saved
        .script
        .steps
        .iter()
        .filter(|step| matches!(step, Step::Resize { .. } | Step::Rescale(_)))
        .cloned()
        .collect()
}

#[test]
fn a_window_resized_while_recording_replays_to_the_same_size_and_layout() {
    let dir = dir("session-resize");
    let mut app = recording(&dir);
    click(&mut app, "Second");
    for width in [700, 600, 450, 400] {
        resize_window(&mut app, width, 600);
        app.update();
        app.update();
    }
    for _ in 0..25 {
        app.update();
    }
    click(&mut app, "Second");
    let saved = stop(&mut app);

    assert_eq!(saved.script.window_size, Some((800, 600)));
    assert_eq!(resizes(&saved), [Step::resize(400, 600)]);

    let text = fs::read_to_string(&saved.path).expect("the file was written");
    let scenario = Scenario::from_ron(&text)
        .expect("the file loads")
        .setup(setup);
    let mut replay = scenario.headless_app();
    add_responsive_app(&mut replay);
    let report = scenario.run_in(&mut replay);

    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(replay.world().resource::<Clicked>().0, ["Second", "Second"]);
    assert_eq!(size_and_layout(&mut replay), size_and_layout(&mut app));
}

#[test]
fn a_change_of_the_displays_scale_writes_no_step() {
    let dir = dir("session-rescale");
    let mut app = recording(&dir);
    let window = primary(&mut app);
    let mut window = app.world_mut().get_mut::<Window>(window).expect("window");
    window.resolution.set_scale_factor_override(Some(2.0));
    window.resolution.set_physical_resolution(1600, 1200);
    app.update();

    let saved = stop(&mut app);

    assert_eq!(resizes(&saved), []);
    assert_eq!(saved.script.scale_factor, None);
}

#[test]
fn a_minimized_window_writes_no_step() {
    let dir = dir("session-minimized");
    let mut app = recording(&dir);
    let window = primary(&mut app);
    let set = |app: &mut App, width, height| {
        app.world_mut()
            .get_mut::<Window>(window)
            .expect("window")
            .resolution
            .set_physical_resolution(width, height);
        app.update();
    };
    set(&mut app, 0, 0);
    set(&mut app, 800, 600);

    let saved = stop(&mut app);

    assert_eq!(resizes(&saved), []);
}
