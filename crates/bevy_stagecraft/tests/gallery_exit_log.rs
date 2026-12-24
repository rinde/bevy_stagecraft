#![allow(
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

mod common;

use bevy::{app::AppExit, prelude::*};
use bevy_stagecraft::{
    Gallery, GalleryAction, GalleryPlugin, GalleryState, HeadlessPlugins, Scenario, Step,
};
use common::logged_during;

fn waiting_app(run_all: bool) -> App {
    let scenario = Scenario::new("calm").steps([Step::wait(100)]);
    let mut plugin = GalleryPlugin::new(Gallery::new().group("All", [scenario]));
    if run_all {
        plugin = plugin.with_run_all();
    }
    let mut app = App::new();
    app.add_plugins((HeadlessPlugins::default(), plugin));
    app.finish();
    app.cleanup();
    app.update();
    app
}

fn logged_when_the_app_quits(app: &mut App) -> String {
    logged_during(|| {
        app.world_mut().write_message(AppExit::Success);
        app.update();
        assert!(app.should_exit().is_none(), "the exit is ignored");
    })
}

#[test]
fn an_ignored_exit_is_logged_with_what_ends_the_ignoring() {
    let mut app = waiting_app(false);
    app.world_mut()
        .resource_mut::<GalleryState>()
        .request(GalleryAction::Select(0));
    app.update();
    app.world_mut()
        .resource_mut::<GalleryState>()
        .request(GalleryAction::TogglePlay);
    app.update();
    let text = logged_when_the_app_quits(&mut app);
    assert!(text.contains("until Take over"), "{text}");

    let text = logged_when_the_app_quits(&mut waiting_app(true));
    assert!(text.contains("during a run-all"), "{text}");
}
