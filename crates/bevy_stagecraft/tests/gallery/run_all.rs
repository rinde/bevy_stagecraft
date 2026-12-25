use crate::common::*;
use crate::support::*;
use bevy::{
    app::{AppExit, OnAppExitSystems},
    prelude::*,
    window::{ExitSystems, exit_on_all_closed},
};
use bevy_stagecraft::{
    Check, Gallery, GalleryAction, GalleryPlugin, GalleryRunReport, GalleryState, Registry,
    Scenario, ScenarioOutcome, ScenarioResult, Step, Target, Variant,
};

fn never_satisfied() -> Scenario {
    Scenario::new("never satisfied")
        .setup(spawn_app)
        .window_size(640, 480)
        .expect_check(Check::resource::<Count>(".0").eq(99_u32))
}

fn run_everything(gallery: Gallery) -> GalleryRunReport {
    let mut app = app_with(
        GalleryPlugin::new(gallery)
            .with_reset(reset_app)
            .with_run_all(),
    );
    update_until_exit(&mut app);
    app.world().resource::<GalleryRunReport>().clone()
}

fn missing_directory() -> Gallery {
    let dir = std::env::temp_dir().join(format!("rin-gallery-missing-{}", std::process::id()));
    Gallery::new().directory("Missing", dir, &Registry::default())
}

fn running_all_app() -> App {
    let mut app = app_with(
        GalleryPlugin::new(gallery())
            .with_reset(reset_app)
            .with_run_all(),
    );
    app.update();
    assert!(
        app.world().resource::<GalleryState>().is_running_all(),
        "the run is still going"
    );
    assert!(app.should_exit().is_none(), "nothing has ended the app");
    app
}

#[test]
fn running_everything_plays_every_scenario_once_and_exits_with_success() {
    let (app, exit) = run_all([adds(2), adds(3)]);
    assert_eq!(exit, AppExit::Success);
    let report = app.world().resource::<GalleryRunReport>();
    assert!(report.passed());
    let names: Vec<_> = report.outcomes.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["add 2", "add 3"]);
    assert_eq!(app.world().resource::<Resets>().0, 2, "each ran once");
    assert!(!app.world().resource::<GalleryState>().is_looping());
}

#[test]
fn a_run_of_one_scenario_words_it_in_the_singular() {
    let (app, _) = run_all([adds(1)]);
    let summary = app.world().resource::<GalleryRunReport>().summary();
    assert!(summary.starts_with("1 of 1 scenario passed"), "{summary}");
}

#[test]
fn running_everything_goes_on_after_a_failure_and_reports_every_one() {
    let (app, exit) = run_all([never_satisfied(), adds(2), never_satisfied()]);
    assert_eq!(exit, AppExit::error());
    let report = app.world().resource::<GalleryRunReport>();
    assert_eq!(report.outcomes.len(), 3, "the later scenarios still ran");
    assert!(!report.passed());
    assert_eq!(report.failed().count(), 2);
    let summary = report.summary();
    assert!(summary.starts_with("1 of 3 scenarios passed"), "{summary}");
    assert!(summary.contains("PASS add 2"), "{summary}");
    assert!(summary.contains("FAIL never satisfied"), "{summary}");
    assert!(summary.contains("`Count.0` is 0, expected 99"), "{summary}");
    assert!(
        summary.ends_with("2 failed:\n  never satisfied\n  never satisfied"),
        "{summary}"
    );
}

#[test]
fn running_everything_plays_an_empty_scenario_and_counts_it_as_a_failure() {
    let empty = Scenario::new("empty")
        .setup(spawn_app)
        .window_size(640, 480);
    let (app, exit) = run_all([empty, adds(2)]);
    assert_eq!(exit, AppExit::error());
    assert_eq!(app.world().resource::<Resets>().0, 2, "both were played");
    let report = app.world().resource::<GalleryRunReport>();
    let failures: Vec<_> = report.failed().flat_map(|o| &o.failures).collect();
    assert_eq!(
        failures,
        ["it has no steps and no checks, so it tests nothing"]
    );
}

#[test]
fn running_everything_counts_a_failed_setup_as_a_failure() {
    let broken = Scenario::new("broken setup")
        .app_setup(GallerySetup::Lost)
        .window_size(640, 480);
    let (app, exit) = run_all([broken, adds(2)]);
    assert_eq!(exit, AppExit::error());
    let report = app.world().resource::<GalleryRunReport>();
    assert_eq!(report.outcomes.len(), 2);
    assert!(report.failed().any(|outcome| {
        outcome
            .failures
            .iter()
            .any(|line| line.contains("the save is gone"))
    }));
}

#[test]
fn a_should_fail_scenario_passes_in_the_gallery_only_by_a_failed_step_or_check() {
    let broken = Scenario::new("broken")
        .app_setup(GallerySetup::Lost)
        .window_size(640, 480);
    let refused = Scenario::new("refused")
        .setup(spawn_app)
        .step(Step::move_to(Target::screen(Vec2::splat(10.0))));
    let bug = never_satisfied();
    let fixed = adds(2);
    let scenarios = [broken, refused, bug, fixed].map(|scenario| scenario.should_fail("issue 7"));
    let gallery = Gallery::new()
        .group("All", scenarios)
        .variants([Variant::new("narrow").window_size(800, 600)]);
    let mut app = app_with(
        GalleryPlugin::new(gallery)
            .with_reset(reset_app)
            .with_run_all(),
    );
    run_until(&mut app, 2_000, |world| {
        world.contains_resource::<GalleryRunReport>()
    });
    let report = app.world().resource::<GalleryRunReport>();
    let failed: Vec<bool> = report
        .outcomes
        .iter()
        .map(ScenarioOutcome::failed)
        .collect();
    assert_eq!(failed, [true, true, false, true], "{}", report.summary());
    let summary = report.summary();
    assert!(summary.contains("the save is gone"), "{summary}");
    assert!(summary.contains("Screen"), "{summary}");
    assert!(summary.contains("remove should_fail"), "{summary}");
    let state = app.world().resource::<GalleryState>();
    let results: Vec<_> = (0..4).map(|index| state.result(index)).collect();
    assert_eq!(
        results,
        [
            Some(ScenarioResult::Failed),
            Some(ScenarioResult::Failed),
            Some(ScenarioResult::Passed),
            Some(ScenarioResult::Failed),
        ]
    );
}

#[test]
fn the_controls_do_nothing_while_everything_runs() {
    let mut app = app_with(
        GalleryPlugin::new(gallery())
            .with_reset(reset_app)
            .with_run_all(),
    );
    ask(&mut app, GalleryAction::ToggleLoop);
    ask(&mut app, GalleryAction::TogglePlay);
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_running_all());
    assert!(!state.is_looping());
    assert!(state.is_playing(), "pause was refused");
}

#[test]
fn running_everything_skips_annotated_scenarios_and_flips_should_fail() {
    let still_broken = adds(2)
        .expect_check(Check::shows("never shown"))
        .should_fail("bug");
    let report = run_everything(
        Gallery::new().group("All", [adds(3), adds(2).fixme("later"), still_broken]),
    );
    assert!(report.passed(), "{}", report.summary());
    assert_eq!(
        report.outcomes.iter().filter(|o| o.skipped()).count(),
        1,
        "{}",
        report.summary()
    );
    let fixed = adds(2).should_fail("bug");
    let report = run_everything(Gallery::new().group("All", [fixed]));
    assert!(!report.passed(), "{}", report.summary());
    assert!(
        report
            .summary()
            .contains("expected to fail (bug) but passed"),
        "{}",
        report.summary()
    );
}

#[test]
fn running_an_empty_gallery_exits_with_an_error() {
    let (exit, status) = run_to_exit(GalleryPlugin::new(Gallery::new()));
    assert_eq!(exit, AppExit::error());
    assert_eq!(status, "The gallery has no scenarios to run");
}

#[test]
fn running_a_directory_that_cannot_be_read_exits_with_an_error() {
    let (exit, status) = run_to_exit(GalleryPlugin::new(missing_directory()));
    assert_eq!(exit, AppExit::error());
    assert_eq!(status, "The gallery has no scenarios to run");
}

#[test]
fn a_directory_that_cannot_be_read_does_not_fail_a_run_with_other_scenarios() {
    let gallery = missing_directory().group("All", [adds(2)]);
    let (exit, _) = run_to_exit(GalleryPlugin::new(gallery));
    assert_eq!(exit, AppExit::Success);
}

#[test]
fn a_run_with_every_scenario_skipped_on_purpose_succeeds() {
    let gallery = Gallery::new().group("All", [adds(2).skip("flaky"), adds(3).fixme("later")]);
    let (exit, _) = run_to_exit(GalleryPlugin::new(gallery));
    assert_eq!(exit, AppExit::Success);

    let gallery = Gallery::new()
        .group("All", [adds(2).variants(["absent"])])
        .variants(default_and_large());
    let (exit, _) = run_to_exit(GalleryPlugin::new(gallery));
    assert_eq!(exit, AppExit::Success);
}

#[test]
fn closing_the_scenarios_window_during_a_run_fails_it() {
    let mut app = running_all_app();
    let second = scenarios_window(&mut app);
    app.world_mut().despawn(second);
    app.update();
    assert_eq!(app.should_exit(), Some(AppExit::error()));
    let report = app.world().resource::<GalleryRunReport>();
    assert!(!report.passed(), "{}", report.summary());
}

#[test]
fn closing_the_app_window_during_a_run_fails_it() {
    let mut app = running_all_app();
    let first = primary(&mut app);
    app.world_mut().despawn(first);
    app.update();
    assert_eq!(app.should_exit(), Some(AppExit::error()));
}

#[test]
fn closing_both_windows_at_once_during_a_run_fails_it() {
    let mut app = running_all_app();
    let close_both = |mut commands: Commands, windows: Query<Entity, With<Window>>| {
        for window in &windows {
            commands.entity(window).despawn();
        }
    };
    // What `DefaultPlugins` adds, and `HeadlessPlugins` leaves out.
    app.add_systems(
        Last,
        (
            close_both.before(ExitSystems),
            exit_on_all_closed.in_set(ExitSystems),
        ),
    );
    app.update();
    assert_eq!(app.should_exit(), Some(AppExit::error()));
}

fn exits_when_it_counts(app: &mut App, exit: AppExit) {
    app.add_systems(
        Update,
        move |count: Option<Res<Count>>, mut exits: MessageWriter<AppExit>| {
            if count.is_some_and(|count| count.0 > 0) {
                exits.write(exit.clone());
            }
        },
    );
}

fn run_all_of_an_app_that_exits(exit: AppExit, scenarios: [Scenario; 2]) -> (App, AppExit) {
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", scenarios))
            .with_reset(reset_app)
            .with_run_all(),
    );
    exits_when_it_counts(&mut app, exit);
    let exit = update_until_exit(&mut app).expect("the run ends");
    (app, exit)
}

#[test]
fn a_run_goes_on_when_the_app_quits() {
    let (app, exit) = run_all_of_an_app_that_exits(AppExit::Success, [adds(1), never_satisfied()]);
    assert_eq!(exit, AppExit::error());
    let summary = app.world().resource::<GalleryRunReport>().summary();
    assert!(summary.starts_with("1 of 2 scenarios passed"), "{summary}");
    assert!(summary.contains("`Count.0` is 0, expected 99"), "{summary}");

    let (_, exit) = run_all_of_an_app_that_exits(AppExit::Success, [adds(1), adds(2)]);
    assert_eq!(exit, AppExit::Success, "the gallery's own exit is kept");
}

#[test]
fn a_run_the_app_ends_with_an_error_lists_what_was_not_played() {
    let skipped = adds(2).skip("flaky");
    let gallery = Gallery::new().group("All", [adds(1), skipped, adds(3)]);
    let mut app = app_with(
        GalleryPlugin::new(gallery)
            .with_reset(reset_app)
            .with_run_all(),
    );
    exits_when_it_counts(&mut app, AppExit::from_code(130));
    let exit = update_until_exit(&mut app).expect("the run ends");
    assert_eq!(exit, AppExit::from_code(130));
    assert_eq!(app.should_exit(), Some(AppExit::from_code(130)));
    let report = app.world().resource::<GalleryRunReport>();
    let summary = report.summary();
    assert!(summary.contains("FAIL add 1"), "{summary}");
    assert!(summary.contains("not finished"), "{summary}");
    assert!(summary.contains("FAIL add 3"), "{summary}");
    assert!(summary.contains("not played"), "{summary}");
    assert_eq!(report.failed().count(), 2, "{summary}");
    assert_eq!(report.outcomes.len(), 3, "{summary}");
}

#[test]
fn a_run_the_app_ends_after_the_gallery_looked_fails_with_a_summary() {
    let gallery = Gallery::new().group("All", [adds(1), adds(2)]);
    let mut app = app_with(
        GalleryPlugin::new(gallery)
            .with_reset(reset_app)
            .with_run_all(),
    );
    app.add_systems(
        Last,
        (|count: Option<Res<Count>>, mut exits: MessageWriter<AppExit>| {
            if count.is_some_and(|count| count.0 > 0) {
                exits.write(AppExit::Success);
            }
        })
        .after(OnAppExitSystems),
    );
    update_until_exit(&mut app).expect("the run ends");
    assert_eq!(app.should_exit(), Some(AppExit::error()));
    let summary = app.world().resource::<GalleryRunReport>().summary();
    assert!(summary.contains("FAIL add 1"), "{summary}");
    assert!(summary.contains("not finished"), "{summary}");
    assert!(summary.contains("FAIL add 2"), "{summary}");
    assert!(summary.contains("not played"), "{summary}");
}

#[test]
fn a_run_goes_on_when_the_app_quits_in_last_before_exit_systems() {
    // Where an unordered system lands moves with the length of the chain before it.
    for links in 0..=16 {
        let gallery = Gallery::new().group("All", [adds(1), adds(2)]);
        let mut app = app_with(
            GalleryPlugin::new(gallery)
                .with_reset(reset_app)
                .with_run_all(),
        );
        let mut quit = (|mut exits: MessageWriter<AppExit>| {
            exits.write(AppExit::Success);
        })
        .into_configs();
        for _ in 0..links {
            quit = (|_: &mut World| {}, quit).chain().into_configs();
        }
        app.add_systems(Last, quit.before(ExitSystems));
        for _ in 0..4_000 {
            if app.world().contains_resource::<GalleryRunReport>() {
                break;
            }
            app.update();
        }
        let report = app.world().resource::<GalleryRunReport>();
        assert!(report.passed(), "links {links}: {}", report.summary());
    }
}
