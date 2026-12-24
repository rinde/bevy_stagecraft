#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

mod common;
mod responsive;

use bevy::{prelude::*, window::PrimaryWindow};
use bevy_stagecraft::{Check, LoadError, Scenario, ScenarioReport, Step, Target};
use common::primary;
use responsive::{Clicked, Rescales, add_responsive_app, spawn_toolbar};

/// Inside the second button only when the two are in one column.
const SECOND_IN_A_COLUMN: Vec2 = Vec2::new(100.0, 150.0);
/// Inside the second button only when the two are in a row.
const SECOND_IN_A_ROW: Vec2 = Vec2::new(300.0, 50.0);

fn toolbar(name: &str) -> Scenario {
    Scenario::new(name)
        .setup(|world| {
            world.spawn(Camera2d);
            spawn_toolbar(world);
        })
        .window_size(800, 600)
}

const fn click(at: Vec2) -> [Step; 2] {
    [Step::move_to(Target::screen(at)), Step::click()]
}

fn run(scenario: &Scenario) -> (App, ScenarioReport) {
    let mut app = scenario.headless_app();
    add_responsive_app(&mut app);
    let report = scenario.run_in(&mut app);
    (app, report)
}

fn window(app: &mut App) -> Window {
    let entity = primary(app);
    app.world().get::<Window>(entity).expect("window").clone()
}

#[test]
fn a_resized_app_switches_to_one_column_and_takes_a_click_there() {
    let scenario = toolbar("narrow")
        .steps(click(SECOND_IN_A_ROW))
        .steps([Step::resize(400, 600)])
        .steps(click(SECOND_IN_A_COLUMN));

    let (mut app, report) = run(&scenario);

    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(app.world().resource::<Clicked>().0, ["Second", "Second"]);
    assert_eq!(window(&mut app).size(), Vec2::new(400.0, 600.0));
}

#[test]
fn resizing_back_restores_the_row() {
    let scenario = toolbar("there and back")
        .steps([Step::resize(400, 600), Step::resize(800, 600)])
        .steps(click(SECOND_IN_A_ROW));

    let (app, report) = run(&scenario);

    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(app.world().resource::<Clicked>().0, ["Second"]);
}

#[test]
fn rescaling_keeps_the_logical_size_and_tells_the_app() {
    let scenario = toolbar("rescaled")
        .steps([Step::resize(400, 600), Step::rescale(2.0)])
        .steps(click(SECOND_IN_A_COLUMN))
        .steps([Step::check(Check::shows("Second"))]);

    let (mut app, report) = run(&scenario);

    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(app.world().resource::<Clicked>().0, ["Second"]);
    assert_eq!(app.world().resource::<Rescales>().0, [2.0]);
    let window = window(&mut app);
    assert_eq!(window.size(), Vec2::new(400.0, 600.0));
    assert_eq!(window.physical_size(), UVec2::new(800, 1200));
    let button = app
        .world_mut()
        .query_filtered::<&ComputedNode, With<bevy::ui_widgets::Button>>()
        .iter(app.world())
        .next()
        .map(ComputedNode::size);
    assert_eq!(
        button,
        Some(Vec2::new(400.0, 200.0)),
        "laid out at the new scale"
    );
}

#[test]
fn the_cursor_stays_at_its_logical_position_through_a_rescale() {
    let scenario = toolbar("held pointer")
        .steps([Step::move_to(Target::screen(SECOND_IN_A_ROW))])
        .steps([Step::rescale(1.5), Step::click()]);

    let (mut app, report) = run(&scenario);

    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(app.world().resource::<Clicked>().0, ["Second"]);
    let cursor = app
        .world_mut()
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .single(app.world())
        .expect("window")
        .cursor_position();
    assert_eq!(cursor, Some(SECOND_IN_A_ROW));
}

#[test]
fn resize_and_rescale_load_from_a_script() {
    let scenario = Scenario::from_ron(
        r#"(format_version: 3, name: "n", steps: [Resize(width: 400, height: 600), Rescale(2.0)])"#,
    )
    .expect("loads");

    assert_eq!(
        scenario.script(),
        [Step::resize(400, 600), Step::rescale(2.0)]
    );
}

#[test]
fn a_bad_size_or_scale_is_refused_when_the_script_loads() {
    for (field, said) in [
        (
            "steps: [Resize(width: 0, height: 600)]",
            "the window size is 0 x 600",
        ),
        (
            "steps: [Resize(width: 400, height: 0)]",
            "the window size is 400 x 0",
        ),
        ("steps: [Rescale(0.0)]", "the scale factor is 0"),
        ("steps: [Rescale(inf)]", "the scale factor is inf"),
        ("window_size: (0, 0), steps: []", "the window size is 0 x 0"),
    ] {
        let text = format!(r#"(format_version: 3, name: "n", {field})"#);

        let loaded = Scenario::from_ron(&text);

        assert!(
            matches!(&loaded, Err(error @ LoadError::Invalid { .. }) if error.to_string().contains(said)),
            "{field}: {loaded:?}"
        );
    }
}

#[test]
fn a_bad_size_or_scale_built_in_rust_fails_the_setup() {
    for step in [Step::resize(0, 600), Step::rescale(-1.0)] {
        let report = Scenario::new("bad").steps([step]).run_headless();

        assert!(report.setup_failure.is_some(), "{report:?}");
    }
}

#[test]
fn a_resize_cannot_wait_for_a_target() {
    let report = Scenario::new("wrapped")
        .steps([Step::resize(400, 600).with_timeout(5)])
        .run_headless();

    assert!(report.setup_failure.is_some(), "{report:?}");
}
