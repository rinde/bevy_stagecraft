use core::{
    cell::Cell,
    sync::atomic::{AtomicU32, Ordering},
};

use crate::support::*;
use bevy::{
    ecs::error::{Severity, match_severity},
    prelude::*,
    utils::prelude::DebugName,
};
use bevy_stagecraft::{
    Gallery, GalleryAction, GalleryPlugin, GalleryRunReport, GalleryState, Outcome, Scenario,
    ScenarioResult, SessionRecorder, Step, SyntheticInput, player::ScenarioReport,
};

thread_local! {
    static HANDLED: Cell<u32> = const { Cell::new(0) };
}

/// Counts, then does as Bevy's default does, so a panic that reaches it ends the app.
fn app_handler(error: BevyError, ctx: bevy::ecs::error::ErrorContext) {
    HANDLED.set(HANDLED.get() + 1);
    match_severity(error, ctx);
}

#[derive(Resource)]
struct Armed;

/// Panics in the first frame after a setup has armed it, and only there.
fn explode_when_armed(armed: Option<Res<Armed>>, mut commands: Commands) {
    if armed.is_some() {
        commands.remove_resource::<Armed>();
        panic!("the first frame blew up");
    }
}

fn arms() -> Scenario {
    Scenario::new("arms")
        .setup(|world| {
            world.insert_resource(Armed);
        })
        .steps([Step::wait(2)])
}

fn queues_a_panic() -> Scenario {
    Scenario::new("queues")
        .setup(|world| {
            world.commands().queue(|_: &mut World| -> () {
                panic!("the queued command blew up");
            });
        })
        .steps([Step::wait(2)])
}

fn setup_panics() -> Scenario {
    Scenario::new("setup panics")
        .setup(|_| panic!("the setup closure blew up"))
        .steps([Step::wait(2)])
}

fn view_panics() -> Scenario {
    Scenario::new("view panics")
        .view(|_| panic!("the view closure blew up"))
        .steps([Step::wait(2)])
}

fn panicking_app(scenarios: impl IntoIterator<Item = Scenario>) -> App {
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", scenarios))
            .with_reset(reset_app)
            .with_loop_pause(2),
    );
    app.add_systems(Update, explode_when_armed)
        .insert_resource(bevy::ecs::error::FallbackErrorHandler(app_handler));
    app
}

/// Between runs the gallery holds the handler, and passes errors on to the app's.
fn assert_app_handler(app: &mut App) {
    let before = HANDLED.get();
    app.world_mut()
        .commands()
        .queue(|_: &mut World| -> Result { Err(BevyError::new(Severity::Warning, "gave up")) });
    app.world_mut().flush();
    assert_eq!(HANDLED.get(), before + 1, "the app's handler should get it");
}

fn assert_failed_setup(app: &mut App, message: &str) {
    run_until(app, 20, finished);
    let report = app.world().resource::<ScenarioReport>();
    let failure = report.setup_failure.as_deref().unwrap_or_default();
    assert!(failure.contains(message), "{report:?}");
    assert!(
        report
            .steps
            .iter()
            .all(|step| step.outcome == Outcome::Skipped),
        "{report:?}"
    );
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.result(0), Some(ScenarioResult::Failed), "{report:?}");
    assert!(state.status().contains(message), "{}", state.status());
}

/// Panics on every frame for as long as a setup has armed it.
fn explode_while_armed(armed: Option<Res<Armed>>) {
    assert!(armed.is_none(), "still armed");
}

fn disarming_app(plugin: impl FnOnce(GalleryPlugin) -> GalleryPlugin) -> App {
    let gallery = Gallery::new().group("All", [adds(2), arms()]);
    let mut app = app_with(plugin(GalleryPlugin::new(gallery).with_reset(|world| {
        world.remove_resource::<Armed>();
        reset_app(world);
    })));
    app.add_systems(Update, explode_while_armed)
        .insert_resource(bevy::ecs::error::FallbackErrorHandler(app_handler));
    app
}

static LENIENT: AtomicU32 = AtomicU32::new(0);

fn lenient_handler(_: BevyError, _: bevy::ecs::error::ErrorContext) {
    LENIENT.fetch_add(1, Ordering::Relaxed);
}

#[test]
fn a_panic_in_a_frame_before_the_script_starts_fails_the_setup() {
    let mut app = panicking_app([arms()]);
    ask(&mut app, GalleryAction::Select(0));
    assert_failed_setup(&mut app, "the first frame blew up");
    app.update();
    assert_app_handler(&mut app);
}

#[test]
fn a_panicking_command_queued_by_a_setup_fails_the_setup() {
    let mut app = panicking_app([queues_a_panic()]);
    ask(&mut app, GalleryAction::Select(0));
    assert_failed_setup(&mut app, "the queued command blew up");
}

#[test]
fn a_panic_before_the_start_is_not_carried_into_the_next_selection() {
    let mut app = panicking_app([arms(), adds(2)]);
    ask(&mut app, GalleryAction::Select(0));
    assert!(!finished(app.world()), "still settling");
    ask(&mut app, GalleryAction::Select(1));
    run_until(&mut app, 400, finished);
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{report:?}");
    app.update();
    assert_app_handler(&mut app);
}

#[test]
fn running_everything_goes_on_after_a_panic_before_a_scenario_starts() {
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", [queues_a_panic(), adds(2)]))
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
        .map(|outcome| !outcome.failures.is_empty())
        .collect();
    assert_eq!(failed, [true, false], "{}", report.summary());
}

#[test]
fn a_system_that_keeps_panicking_after_its_scenario_ends_leaves_the_gallery_running() {
    let mut app = disarming_app(|plugin| plugin.with_loop_pause(u16::MAX));
    ask(&mut app, GalleryAction::Select(1));
    run_until(&mut app, 400, finished);
    for _ in 0..10 {
        app.update();
    }
    assert_app_handler(&mut app);

    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, finished);
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{report:?}");
}

#[test]
fn a_panic_that_starts_between_runs_leaves_the_report_and_the_gallery_alone() {
    let mut app = disarming_app(|plugin| plugin);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, finished);
    app.update();

    app.world_mut().insert_resource(Armed);
    for _ in 0..10 {
        app.update();
    }

    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{report:?}");
}

#[test]
fn running_everything_survives_a_last_scenario_that_keeps_panicking() {
    let mut app = disarming_app(GalleryPlugin::with_run_all);
    run_until(&mut app, 2_000, |world| {
        world.contains_resource::<GalleryRunReport>()
    });
    for _ in 0..10 {
        app.update();
    }

    let report = app.world().resource::<GalleryRunReport>();
    let failed: Vec<bool> = report
        .outcomes
        .iter()
        .map(|outcome| !outcome.failures.is_empty())
        .collect();
    assert_eq!(failed, [false, true], "{}", report.summary());
}

#[test]
fn between_runs_an_error_on_another_thread_reaches_the_apps_handler() {
    let mut app = disarming_app(|plugin| plugin);
    app.insert_resource(bevy::ecs::error::FallbackErrorHandler(lenient_handler));
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, finished);
    app.update();

    let installed = app
        .world()
        .resource::<bevy::ecs::error::FallbackErrorHandler>()
        .0;
    let before = LENIENT.load(Ordering::Relaxed);
    std::thread::spawn(move || {
        installed(
            "gave up".into(),
            bevy::ecs::error::ErrorContext::Command {
                name: DebugName::borrowed("from_a_pool_thread"),
            },
        );
    })
    .join()
    .expect("the app's handler does not panic");

    assert_eq!(LENIENT.load(Ordering::Relaxed), before + 1);
}

#[test]
fn a_panicking_setup_or_view_closure_fails_the_setup() {
    for (scenario, message) in [
        (setup_panics(), "the setup closure blew up"),
        (view_panics(), "the view closure blew up"),
    ] {
        let mut app = panicking_app([scenario]);
        ask(&mut app, GalleryAction::Select(0));
        assert_failed_setup(&mut app, message);
    }
}

#[derive(Resource)]
struct BrokenReset;

fn breaking_reset(world: &mut World) {
    reset_app(world);
    assert!(
        world.remove_resource::<BrokenReset>().is_none(),
        "the reset blew up"
    );
}

const RESET_PANIC: &str = "the gallery's reset closure panicked: the reset blew up";

fn breaking_app() -> App {
    app_with(
        GalleryPlugin::new(Gallery::new().group("All", [adds(1)]))
            .with_reset(breaking_reset)
            .with_loop_pause(u16::MAX),
    )
}

#[test]
fn a_panicking_reset_fails_the_setup_and_the_next_run_is_clean() {
    let mut app = breaking_app();
    app.world_mut().insert_resource(BrokenReset);

    ask(&mut app, GalleryAction::Select(0));

    assert_failed_setup(&mut app, RESET_PANIC);
    ask(&mut app, GalleryAction::Restart);
    run_until(&mut app, 200, finished);
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{report:?}");
}

#[test]
fn a_panicking_reset_starts_no_new_recording() {
    let mut app = breaking_app();
    app.world_mut().insert_resource(BrokenReset);

    ask(&mut app, GalleryAction::NewEmpty);

    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.status(), format!("Reset failed: {RESET_PANIC}"));
    assert!(!app.world().resource::<SessionRecorder>().is_recording());
}

#[test]
fn a_skipped_selection_during_a_release_hands_the_app_its_handler_back() {
    let skipped = Scenario::new("off").skip("issue 7");
    let mut app = panicking_app([adds(1), adds(2), skipped]);
    ask(&mut app, GalleryAction::Select(0));
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_key(KeyCode::KeyA);
    app.update();
    ask(&mut app, GalleryAction::Select(1));
    ask(&mut app, GalleryAction::Select(2));
    for _ in 0..5 {
        app.update();
    }
    assert_app_handler(&mut app);
}
