use crate::support::*;
use bevy::prelude::*;
use bevy_stagecraft::{
    Check, Gallery, GalleryAction, GalleryPlugin, GalleryTab, Scenario, Step,
    player::ScenarioReport,
};

fn one_scenario(scenario: Scenario) -> App {
    app_with(
        GalleryPlugin::new(Gallery::new().group("All", [scenario]))
            .with_reset(reset_app)
            .with_loop_pause(u16::MAX),
    )
}

/// The line of the headless report must be on screen on both tabs.
fn assert_reason_shown(app: &mut App, start: &str) {
    run_until(app, 500, finished);
    app.update();
    let line = app
        .world()
        .resource::<ScenarioReport>()
        .failures()
        .into_iter()
        .find(|line| line.starts_with(start))
        .expect("the report has the reason");
    assert!(shows(app, &line), "{:?}", texts(app));
    ask(app, GalleryAction::ShowTab(GalleryTab::Trace));
    app.update();
    assert!(shows(app, &line), "{:?}", texts(app));
}

#[test]
fn a_refused_scenario_says_why_in_the_details_panel() {
    let refused = Scenario::new("no scale")
        .setup(spawn_app)
        .scale_factor(0.0)
        .steps([Step::wait(2)]);
    let mut app = one_scenario(refused);
    ask(&mut app, GalleryAction::Select(0));
    assert_reason_shown(&mut app, "setup: the scale factor");
}

fn explode_during_the_run(report: Res<ScenarioReport>) {
    assert!(
        report.frames == 0 || report.finished,
        "the app blew up in the run"
    );
}

#[test]
fn a_panic_outside_any_step_says_why_in_the_details_panel() {
    let no_steps = Scenario::new("no steps")
        .setup(spawn_app)
        .expect_check(Check::within(30, Check::shows("never")));
    let mut app = one_scenario(no_steps);
    app.add_systems(Update, explode_during_the_run);
    ask(&mut app, GalleryAction::Select(0));
    assert_reason_shown(&mut app, "run: ");
}
