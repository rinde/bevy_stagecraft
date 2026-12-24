use crate::common::*;
use crate::support::*;
use bevy::{app::AppExit, prelude::*};
use bevy_stagecraft::{
    Gallery, GalleryAction, GalleryPlugin, GalleryRunReport, GalleryState, Scenario,
    ScenarioResult, Step, Target, Variant, player::ScenarioReport,
};

fn window_size_of(app: &mut App) -> Vec2 {
    let window = primary(app);
    app.world()
        .get::<Window>(window)
        .expect("window")
        .resolution
        .size()
}

#[test]
fn the_variant_picker_runs_the_selected_scenario_in_that_variant() {
    let mut app = variant_app([adds(2)], default_and_large());
    ask(&mut app, GalleryAction::Select(0));
    assert_eq!(window_size_of(&mut app), Vec2::new(640.0, 480.0));
    ask(&mut app, GalleryAction::SelectVariant(1));
    assert_eq!(app.world().resource::<GalleryState>().variant(), 1);
    assert_eq!(window_size_of(&mut app), Vec2::new(800.0, 600.0));
    run_until(&mut app, 600, finished);
    let report = app.world().resource::<ScenarioReport>();
    assert_eq!(report.name, "add 2 [large]");
    assert!(report.passed(), "{report:#?}");
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.result_in(0, 1), Some(ScenarioResult::Passed));
    assert_eq!(state.result_in(0, 0), None, "the default has not run");
}

#[test]
fn going_back_to_the_default_variant_puts_the_scenarios_window_back() {
    let mut app = variant_app([adds(2)], default_and_large());
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::SelectVariant(1));
    ask(&mut app, GalleryAction::SelectVariant(0));
    assert_eq!(window_size_of(&mut app), Vec2::new(640.0, 480.0));
    assert_eq!(app.world().resource::<ScenarioReport>().name, "add 2");
}

#[test]
fn a_variant_that_does_not_exist_is_ignored() {
    let mut app = variant_app([adds(2)], default_and_large());
    ask(&mut app, GalleryAction::SelectVariant(7));
    assert_eq!(app.world().resource::<GalleryState>().variant(), 0);
}

#[test]
fn running_everything_plays_each_scenario_in_each_variant() {
    let mut app = app_with(
        GalleryPlugin::new(
            Gallery::new()
                .group("All", [adds(2), adds(3)])
                .variants(default_and_large()),
        )
        .with_reset(reset_app)
        .with_run_all(),
    );
    update_until_exit(&mut app);
    let report = app.world().resource::<GalleryRunReport>();
    assert!(report.passed(), "{}", report.summary());
    let names: Vec<_> = report.outcomes.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["add 2", "add 2 [large]", "add 3", "add 3 [large]"]);
}

#[test]
fn a_screen_step_in_a_variant_fails_the_run_naming_the_step() {
    let fixed = Scenario::new("fixed")
        .setup(spawn_app)
        .window_size(640, 480)
        .step(Step::move_to(Target::screen(Vec2::new(10.0, 10.0))));
    let mut app = app_with(
        GalleryPlugin::new(
            Gallery::new()
                .group("All", [fixed])
                .variants(default_and_large()),
        )
        .with_reset(reset_app)
        .with_run_all(),
    );
    update_until_exit(&mut app);
    let report = app.world().resource::<GalleryRunReport>();
    let failed: Vec<_> = report.failed().collect();
    assert_eq!(failed.len(), 1, "{}", report.summary());
    let outcome = failed.first().expect("one failure");
    assert_eq!(outcome.name, "fixed [large]");
    assert!(
        outcome.failures.iter().any(|line| line.contains("step 1")),
        "{:?}",
        outcome.failures
    );
}

#[test]
fn a_scenario_restricted_to_another_variant_is_skipped_not_played() {
    let restricted = adds(2).variants(["default"]);
    let mut app = variant_app([restricted], default_and_large());
    ask(&mut app, GalleryAction::SelectVariant(1));
    ask(&mut app, GalleryAction::Select(0));
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.result_in(0, 1), Some(ScenarioResult::Skipped));
    assert!(!state.is_playing(), "the player never starts");
    assert!(state.status().contains("Skipped"), "{}", state.status());
    let report = app.world().resource::<ScenarioReport>();
    assert_eq!(report.name, "add 2 [large]");
    assert_eq!(report.frames, 0, "no frame played");
    assert_eq!(count(app.world()), 0, "the app was not played");
}

#[test]
fn running_everything_skips_a_scenario_that_does_not_name_the_variant() {
    let restricted = adds(2).variants(["default"]);
    let mut app = app_with(
        GalleryPlugin::new(
            Gallery::new()
                .group("All", [restricted, adds(3)])
                .variants(default_and_large()),
        )
        .with_reset(reset_app)
        .with_run_all(),
    );
    update_until_exit(&mut app);
    let report = app.world().resource::<GalleryRunReport>();
    assert!(report.passed(), "{}", report.summary());
    let names: Vec<_> = report.outcomes.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["add 2", "add 2 [large]", "add 3", "add 3 [large]"]);
    let skipped = report
        .outcomes
        .iter()
        .filter(|outcome| outcome.skipped())
        .count();
    assert_eq!(skipped, 1, "{}", report.summary());
    let summary = report.summary();
    assert!(
        summary.starts_with("3 of 4 scenarios passed, 1 skipped"),
        "{summary}"
    );
    assert!(summary.contains("SKIP add 2 [large]"), "{summary}");
}

fn narrow_twice() -> Gallery {
    Gallery::new()
        .group("All", [adds(2)])
        .variants([Variant::new("narrow"), Variant::new("narrow")])
}

#[test]
fn two_variants_with_one_name_fail_a_run_of_everything_before_anything_plays() {
    let (exit, status) = run_to_exit(GalleryPlugin::new(narrow_twice()).with_reset(reset_app));
    assert_eq!(exit, AppExit::error());
    assert!(status.contains("`narrow`"), "{status}");
}

#[test]
fn two_variants_with_one_name_leave_nothing_playable_and_say_why() {
    let mut app = app_with(GalleryPlugin::new(narrow_twice()).with_reset(reset_app));
    app.update();
    for action in [
        None,
        Some(GalleryAction::Select(0)),
        Some(GalleryAction::SelectVariant(1)),
        Some(GalleryAction::RunAll),
    ] {
        if let Some(action) = action.clone() {
            ask(&mut app, action);
        }
        let state = app.world().resource::<GalleryState>();
        assert!(
            state.status().contains("`narrow`"),
            "{action:?}: {}",
            state.status()
        );
        assert!(!state.is_playing(), "{action:?}");
        assert_eq!(app.world().resource::<Resets>().0, 0, "{action:?}");
    }
}
