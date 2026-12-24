use crate::common::*;
use crate::support::*;
use bevy::{app::AppExit, prelude::*, window::PrimaryWindow};
use bevy_stagecraft::{
    Check, Gallery, GalleryAction, GalleryPlugin, GalleryState, Registry, Scenario, ScenarioResult,
    Step, player::ScenarioReport,
};

/// Fails for as long as the app has [`Broken`].
fn flaky() -> Scenario {
    Scenario::new("flaky")
        .tags(["slow"])
        .setup(|world| {
            spawn_app(world);
            if world.contains_resource::<Broken>() {
                world.resource_mut::<Count>().0 = 99;
            }
        })
        .window_size(640, 480)
        .expect_check(Check::resource::<Count>(".0").eq(0_u32))
}

#[derive(Resource)]
struct Broken;

fn three() -> Gallery {
    Gallery::new().group("All", [adds(1), flaky(), adds(2)])
}

fn listed_app(gallery: Gallery) -> App {
    let mut app = app_with(
        GalleryPlugin::new(gallery)
            .with_reset(reset_app)
            .with_loop_pause(2),
    );
    app.insert_resource(Broken);
    app
}

fn status_line_starts_with(app: &mut App, start: &str) -> bool {
    texts(app).iter().any(|text| text.starts_with(start))
}

fn status_line(app: &mut App) -> String {
    texts(app)
        .into_iter()
        .find(|text| text.starts_with("Run ") && text.contains(" of "))
        .unwrap_or_default()
}

fn run_to_the_end(app: &mut App, run: &str) {
    let done = format!("{run} done:");
    for _ in 0..2_000 {
        if status_line_starts_with(app, &done) {
            return;
        }
        app.update();
    }
    panic!("the run did not end: {}", status_line(app));
}

fn click_button(app: &mut App, label: &str) {
    let second = scenarios_window(app);
    settle(app);
    let at = button_center(app, label);
    move_in(app, second, at);
    app.update();
    app.update();
    click_in(app, second);
    app.update();
    app.update();
}

fn results(app: &App) -> Vec<Option<ScenarioResult>> {
    let state = app.world().resource::<GalleryState>();
    (0..3).map(|index| state.result(index)).collect()
}

const PASSED: Option<ScenarioResult> = Some(ScenarioResult::Passed);
const FAILED: Option<ScenarioResult> = Some(ScenarioResult::Failed);

#[test]
fn the_run_all_button_plays_the_list_and_leaves_the_gallery_open() {
    let mut app = listed_app(three());
    click_button(&mut app, "Run all");
    assert!(status_line_starts_with(
        &mut app,
        "Run all: 0 of 3, 0 failed"
    ));
    run_to_the_end(&mut app, "Run all");
    assert!(
        status_line(&mut app).starts_with("Run all done: 3 of 3, 1 failed. add 2: finished"),
        "{}",
        status_line(&mut app)
    );
    assert_eq!(results(&app), [PASSED, FAILED, PASSED]);
    let resets = app.world().resource::<Resets>().0;
    for _ in 0..30 {
        app.update();
    }
    assert_eq!(
        app.world().resource::<Resets>().0,
        resets,
        "nothing replays"
    );
    assert_eq!(app.should_exit(), None);
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_looping(), "the loop setting is the user's");
    assert!(!state.is_playing());
}

#[test]
fn the_run_failed_button_plays_only_what_failed_last() {
    let mut app = listed_app(three());
    ask(&mut app, GalleryAction::RunAll);
    run_to_the_end(&mut app, "Run all");
    app.world_mut().remove_resource::<Broken>();
    let resets = app.world().resource::<Resets>().0;
    click_button(&mut app, "Run failed");
    run_to_the_end(&mut app, "Run failed");
    assert!(
        status_line(&mut app).starts_with("Run failed done: 1 of 1, 0 failed. flaky:"),
        "{}",
        status_line(&mut app)
    );
    assert_eq!(app.world().resource::<Resets>().0, resets + 1);
    assert_eq!(results(&app), [PASSED, PASSED, PASSED]);

    ask(&mut app, GalleryAction::RunFailed);
    assert_eq!(
        app.world().resource::<GalleryState>().status(),
        "No scenario in the list has failed"
    );
}

#[test]
fn choosing_a_scenario_halfway_stops_the_run() {
    let mut app = listed_app(three());
    ask(&mut app, GalleryAction::RunAll);
    for _ in 0..2_000 {
        if status_line_starts_with(&mut app, "Run all: 2 of 3") {
            break;
        }
        app.update();
    }
    ask(&mut app, GalleryAction::Select(0));
    app.update();
    assert!(
        status_line(&mut app).starts_with("Run all stopped: 2 of 3, 1 failed. add 1:"),
        "{}",
        status_line(&mut app)
    );
    run_until(&mut app, 400, finished);
    for _ in 0..30 {
        app.update();
    }
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.selected(), Some(0), "the run did not go on");
    assert_eq!(state.result(2), None);
}

#[test]
fn pausing_halfway_stops_the_run() {
    let mut app = listed_app(three());
    ask(&mut app, GalleryAction::RunAll);
    click_button(&mut app, "Pause");
    assert!(
        status_line(&mut app).starts_with("Run all stopped: 0 of 3, 0 failed. add 1: paused"),
        "{}",
        status_line(&mut app)
    );
    ask(&mut app, GalleryAction::TogglePlay);
    app.update();
    assert!(
        status_line(&mut app).is_empty(),
        "playing on drops the totals"
    );
    run_until(&mut app, 400, finished);
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.selected(), Some(0));
    assert_eq!(state.result(1), None);
}

#[test]
fn run_all_plays_only_what_the_filter_and_the_tag_list() {
    let mut app = listed_app(three());
    ask(&mut app, GalleryAction::SelectTag(Some("slow".into())));
    ask(&mut app, GalleryAction::RunAll);
    run_to_the_end(&mut app, "Run all");
    assert!(status_line_starts_with(&mut app, "Run all done: 1 of 1"));
    assert_eq!(results(&app), [None, FAILED, None]);

    let mut app = app_with(
        GalleryPlugin::new(three())
            .with_reset(reset_app)
            .with_filter("add"),
    );
    ask(&mut app, GalleryAction::RunAll);
    run_to_the_end(&mut app, "Run all");
    assert!(status_line_starts_with(&mut app, "Run all done: 2 of 2"));
    assert_eq!(results(&app), [PASSED, None, PASSED]);
}

#[test]
fn run_all_counts_every_variant_and_the_skipped_ones() {
    let gallery = Gallery::new()
        .group("All", [adds(1), adds(2).skip("later")])
        .variants(default_and_large());
    let mut app = listed_app(gallery);
    ask(&mut app, GalleryAction::RunAll);
    run_to_the_end(&mut app, "Run all");
    assert!(
        status_line_starts_with(&mut app, "Run all done: 4 of 4, 0 failed, 2 skipped"),
        "{}",
        status_line(&mut app)
    );
    let state = app.world().resource::<GalleryState>();
    for variant in 0..2 {
        assert_eq!(state.result_in(0, variant), PASSED);
    }
}

#[test]
fn an_app_that_quits_does_not_end_a_run_from_the_window() {
    let mut app = listed_app(Gallery::new().group("All", [adds(1), adds(2)]));
    app.add_systems(
        Update,
        |count: Res<Count>, mut exits: MessageWriter<AppExit>| {
            if count.0 > 0 {
                exits.write(AppExit::Success);
            }
        },
    );
    ask(&mut app, GalleryAction::RunAll);
    run_to_the_end(&mut app, "Run all");
    assert!(status_line_starts_with(
        &mut app,
        "Run all done: 2 of 2, 0 failed"
    ));
}

#[test]
fn run_failed_plays_a_file_that_did_not_load_once_it_is_fixed() {
    let dir = scenario_dir("run-failed-fixed");
    let file = dir.join("a.ron");
    std::fs::write(&file, "not a scenario").expect("written");
    let mut app = watching_app(&dir);
    ask(&mut app, GalleryAction::RunAll);
    run_to_the_end(&mut app, "Run all");
    assert!(status_line_starts_with(
        &mut app,
        "Run all done: 1 of 1, 1 failed"
    ));

    let fixed = Scenario::new("a")
        .step(Step::wait(1))
        .to_ron()
        .expect("a scenario exports");
    std::fs::write(&file, fixed).expect("written");
    let_the_gallery_look(&mut app);
    assert_eq!(app.world().resource::<GalleryState>().result(0), None);
    ask(&mut app, GalleryAction::RunFailed);
    run_to_the_end(&mut app, "Run failed");
    assert!(status_line_starts_with(
        &mut app,
        "Run failed done: 1 of 1, 0 failed"
    ));
}

fn fails_when_large(name: &str) -> Scenario {
    Scenario::new(name)
        .setup(|world| {
            spawn_app(world);
            let width = world
                .query_filtered::<&Window, With<PrimaryWindow>>()
                .single(world)
                .expect("window")
                .width();
            if width > 700.0 {
                world.resource_mut::<Count>().0 = 99;
            }
        })
        .window_size(640, 480)
        .expect_check(Check::resource::<Count>(".0").eq(0_u32))
}

fn wide_fails_app() -> App {
    variant_app([fails_when_large("wide"), adds(1)], default_and_large())
}

fn run_to_variant(app: &mut App, variant: usize) {
    run_until(app, 2_000, |world| {
        world.resource::<GalleryState>().variant() == variant
    });
}

fn chosen(app: &App) -> usize {
    app.world().resource::<GalleryState>().variant()
}

#[test]
fn a_run_names_the_failed_variants_and_goes_back_to_the_chosen_one() {
    let mut app = wide_fails_app();
    ask(&mut app, GalleryAction::RunAll);
    run_to_the_end(&mut app, "Run all");
    for _ in 0..30 {
        app.update();
    }
    assert!(shows(&mut app, "Failed in: large"), "{:?}", texts(&mut app));
    assert_eq!(chosen(&app), 0);
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.selected(), Some(1));
    assert!(!state.is_playing());
    assert_eq!(app.world().resource::<ScenarioReport>().name, "add 1");
}

#[test]
fn a_scenario_chosen_during_a_run_plays_in_the_chosen_variant() {
    let mut app = wide_fails_app();
    ask(&mut app, GalleryAction::RunAll);
    run_to_variant(&mut app, 1);
    ask(&mut app, GalleryAction::Select(1));
    assert_eq!(chosen(&app), 0);
}

#[test]
fn a_variant_chosen_during_a_run_stays_chosen() {
    let mut app = wide_fails_app();
    ask(&mut app, GalleryAction::RunAll);
    ask(&mut app, GalleryAction::SelectVariant(1));
    ask(&mut app, GalleryAction::Select(1));
    assert_eq!(chosen(&app), 1);
}

#[test]
fn run_all_asked_again_halfway_keeps_the_chosen_variant() {
    let mut app = wide_fails_app();
    ask(&mut app, GalleryAction::RunAll);
    run_to_variant(&mut app, 1);
    ask(&mut app, GalleryAction::RunAll);
    run_to_the_end(&mut app, "Run all");
    assert_eq!(chosen(&app), 0);
}

#[test]
fn run_all_after_a_stopped_run_goes_back_to_the_chosen_variant() {
    let mut app = wide_fails_app();
    ask(&mut app, GalleryAction::RunAll);
    run_to_variant(&mut app, 1);
    ask(&mut app, GalleryAction::TogglePlay);
    assert_eq!(chosen(&app), 1, "a stopped run keeps the variant shown");
    ask(&mut app, GalleryAction::RunAll);
    run_to_the_end(&mut app, "Run all");
    assert_eq!(chosen(&app), 0);
}

#[test]
fn choosing_a_file_that_does_not_load_stops_the_run() {
    let dir = scenario_dir("run-all-broken-choice");
    let good = Scenario::new("a")
        .step(Step::wait(20))
        .to_ron()
        .expect("a scenario exports");
    std::fs::write(dir.join("a.ron"), good).expect("written");
    std::fs::write(dir.join("b.ron"), "not a scenario").expect("written");
    let mut app = app_with(
        GalleryPlugin::new(
            Gallery::new()
                .directory("Files", &dir, &Registry::default())
                .variants(default_and_large()),
        )
        .with_reset(reset_app),
    );
    ask(&mut app, GalleryAction::RunAll);
    run_to_variant(&mut app, 1);
    ask(&mut app, GalleryAction::Select(1));
    assert_eq!(chosen(&app), 1, "what plays on keeps its variant");
    for _ in 0..60 {
        app.update();
    }
    assert!(
        status_line(&mut app).starts_with("Run all stopped: 1 of 4, 0 failed. b does not load:"),
        "{}",
        status_line(&mut app)
    );
}

#[test]
fn restarting_for_a_changed_file_keeps_the_totals() {
    let dir = scenario_dir("run-all-reload-totals");
    let file = dir.join("a.ron");
    let write = |frames| {
        let ron = Scenario::new("a")
            .step(Step::wait(frames))
            .to_ron()
            .expect("a scenario exports");
        std::fs::write(&file, ron).expect("written");
    };
    write(20);
    let mut app = watching_app(&dir);
    ask(&mut app, GalleryAction::RunAll);
    write(100);
    run_to_the_end(&mut app, "Run all");
    let resets = app.world().resource::<Resets>().0;
    let_the_gallery_look(&mut app);
    app.update();
    assert_eq!(app.world().resource::<Resets>().0, resets + 1, "restarted");
    assert!(
        status_line(&mut app).starts_with("Run all done: 1 of 1, 0 failed. a: playing"),
        "{}",
        status_line(&mut app)
    );
}
