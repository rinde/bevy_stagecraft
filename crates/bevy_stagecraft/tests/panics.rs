#![allow(
    clippy::expect_used,
    clippy::disallowed_methods,
    clippy::panic,
    reason = "tests may panic on a broken setup, and the app under test panics on purpose"
)]

mod app_types;
mod common;

use app_types::{UiSetup, UiView};
use bevy::{
    ecs::{
        change_detection::Tick,
        error::{ErrorContext, ErrorHandler, FallbackErrorHandler},
        schedule::ScheduleLabel,
        system::ScheduleSystem,
    },
    prelude::*,
    ui::px,
    ui_widgets::{Activate, Button},
    utils::prelude::DebugName,
};
use bevy_stagecraft::{
    AppCheck, AppTarget, Check, CheckKind, CheckResult, Outcome, Probe, ReflectAppCheck,
    ReflectAppTarget, Registry, ResolvedTarget, Scenario, ScenarioPlayer, ScenarioReport,
    ScenarioStatus, Step, Target, TargetDescriptions, files::run_ron_files,
};
use common::TestDir;

fn spawn_panicking_button(world: &mut World) {
    world.spawn(Camera2d);
    world
        .spawn((
            Button,
            Node {
                padding: UiRect::all(px(8)),
                ..Node::default()
            },
            children![Text::new("Boom")],
        ))
        .observe(|_: On<Activate>| {
            panic!("the button blew up");
        });
}

fn boom() -> Scenario {
    Scenario::new("boom")
        .window_size(200, 100)
        .setup(spawn_panicking_button)
        .steps([
            Step::move_to(Target::text("Boom")),
            Step::click(),
            Step::wait(2),
            Step::wait(2),
        ])
}

fn calm() -> Scenario {
    Scenario::new("calm").steps([Step::wait(2)])
}

fn lost_save() -> Scenario {
    Scenario::new("no save")
        .app_setup(UiSetup::MissingSave("gone".into()))
        .expect_check(Check::shows("Boom"))
}

fn assert_expect_skipped_once(report: &ScenarioReport) {
    assert_eq!(
        report
            .checks
            .iter()
            .map(|check| (check.kind, &check.outcome))
            .collect::<Vec<_>>(),
        [(CheckKind::Expect, &Outcome::Skipped)],
        "{report:?}"
    );
}

fn app_handler(_: BevyError, _: ErrorContext) {}

fn explode_at_startup() {
    panic!("startup blew up");
}

fn explode_in_update() {
    panic!("update blew up");
}

fn explode_in_update_too() {
    panic!("the other one too");
}

#[derive(Resource)]
struct Armed;

#[derive(Reflect, Debug, Clone, PartialEq)]
#[reflect(AppCheck)]
enum Exploding {
    Now,
}

impl AppCheck for Exploding {
    fn run(&self, _: &Probe) -> CheckResult {
        panic!("the check blew up");
    }
}

#[derive(Reflect, Debug, Clone, PartialEq)]
#[reflect(AppTarget)]
enum ExplodingTarget {
    Now,
}

impl AppTarget for ExplodingTarget {
    fn resolve(&self, _: &World) -> Result<ResolvedTarget, String> {
        panic!("the target blew up");
    }
}

fn run_with<M>(
    schedule: impl ScheduleLabel,
    system: impl IntoScheduleConfigs<ScheduleSystem, M>,
) -> ScenarioReport {
    let scenario = calm();
    let mut app = scenario.headless_app();
    app.add_systems(schedule, system);
    scenario.run_in(&mut app)
}

fn assert_setup_failure(report: &ScenarioReport, message: &str) {
    assert!(report.finished, "{report:?}");
    assert!(!report.passed(), "{report:?}");
    let failure = report.setup_failure.as_deref().unwrap_or_default();
    assert_eq!(failure.matches(message).count(), 1, "{report:?}");
    assert!(
        report
            .steps
            .iter()
            .all(|step| step.outcome == Outcome::Skipped),
        "{report:?}"
    );
}

#[test]
fn a_panicking_observer_fails_the_click_step_and_skips_the_rest() {
    let report = boom().run_headless();

    assert!(!report.passed());
    assert_eq!(
        report.steps.first().map(|step| step.outcome.is_pass()),
        Some(true)
    );
    let Some(Outcome::Fail(message)) = report.steps.get(1).map(|step| step.outcome.clone()) else {
        panic!("the click step should have failed: {report:?}");
    };
    assert!(message.contains("the button blew up"), "{message}");
    assert!(message.contains("failed"), "{message}");
    assert_eq!(
        report.steps.get(2).map(|step| &step.outcome),
        Some(&Outcome::Skipped)
    );
    assert_eq!(
        report.steps.get(3).map(|step| &step.outcome),
        Some(&Outcome::Skipped)
    );
}

/// Plays two files, the first with `panicking`, and returns whether each passed.
fn play_two_files(dir_name: &str, panicking: fn() -> ScenarioReport) -> Vec<(String, bool)> {
    let dir = TestDir::new(dir_name);
    // Named so that the panicking file is played first.
    for name in ["a_boom", "b_calm"] {
        std::fs::write(
            dir.join(format!("{name}.ron")),
            format!("(format_version: 3, name: \"{name}\", steps: [])"),
        )
        .expect("the file should be writable");
    }

    let results = run_ron_files(&dir, &Registry::default(), "", |scenario| {
        if scenario.name() == "a_boom" {
            panicking()
        } else {
            calm().run_headless()
        }
    })
    .expect("the directory should be readable");

    results
        .iter()
        .map(|result| (result.name.clone(), result.passed()))
        .collect()
}

#[test]
fn the_runner_goes_on_to_the_file_after_a_panicking_one() {
    assert_eq!(
        play_two_files("rin-tester-panics", || boom().run_headless()),
        [("a_boom".into(), false), ("b_calm".into(), true)]
    );
}

#[test]
fn the_runner_goes_on_to_the_file_after_one_that_panics_at_startup() {
    assert_eq!(
        play_two_files("rin-tester-startup-panics", || run_with(
            Startup,
            explode_at_startup
        )),
        [("a_boom".into(), false), ("b_calm".into(), true)]
    );
}

#[test]
fn a_panicking_startup_system_is_a_setup_failure() {
    assert_setup_failure(&run_with(Startup, explode_at_startup), "startup blew up");
}

#[test]
fn a_panic_in_the_first_update_is_a_setup_failure() {
    let report = run_with(Update, explode_in_update.run_if(run_once));

    assert_setup_failure(&report, "update blew up");
}

#[test]
fn a_system_that_panics_every_frame_is_named_once() {
    assert_setup_failure(&run_with(Update, explode_in_update), "update blew up");
}

#[test]
fn systems_that_take_turns_panicking_are_each_named_once() {
    let report = run_with(Update, (explode_in_update, explode_in_update_too).chain());

    assert_setup_failure(&report, "update blew up");
    assert_setup_failure(&report, "the other one too");
}

#[test]
fn a_panic_before_the_start_is_reported_beside_the_setups_own_failure() {
    let scenario = lost_save();
    let mut app = scenario.headless_app();
    app.add_systems(Startup, explode_at_startup);

    let report = scenario.run_in(&mut app);

    assert_setup_failure(&report, "startup blew up");
    assert_setup_failure(&report, "there is no save `gone`");
    assert_expect_skipped_once(&report);
}

#[test]
fn a_panic_that_starts_after_a_setup_failure_is_named_too() {
    let scenario = lost_save();
    let mut app = scenario.headless_app();
    // The third update is the player's first, after the two settle frames.
    app.add_systems(
        Update,
        explode_in_update.run_if(|mut updates: Local<u32>| {
            *updates += 1;
            *updates >= 3
        }),
    );

    let report = scenario.run_in(&mut app);

    assert_setup_failure(&report, "there is no save `gone`");
    assert_setup_failure(&report, "update blew up");
    assert_expect_skipped_once(&report);
}

/// Fails from the third update on: the player's first, after the two settle frames.
fn fail_once_started(mut updates: Local<u32>) -> Result {
    *updates += 1;
    if *updates >= 3 {
        return Err("the app gave up".into());
    }
    Ok(())
}

#[test]
fn an_error_in_a_run_with_no_steps_is_a_run_error() {
    let scenario = Scenario::new("no steps").expect_check(Check::shows("never"));
    let mut app = scenario.headless_app();
    app.add_systems(Update, fail_once_started);

    let report = scenario.run_in(&mut app);

    assert_eq!(report.setup_failure, None, "{report:?}");
    let error = report.run_error.as_deref().unwrap_or_default();
    assert!(error.contains("fail_once_started"), "{report:?}");
    assert!(
        report
            .failures()
            .iter()
            .any(|line| line.starts_with("run: ")),
        "{report:?}"
    );
    assert_eq!(report.status(false), ScenarioStatus::Failed);
    assert_eq!(report.status(true), ScenarioStatus::FailedAsExpected);
}

#[test]
fn an_error_in_a_run_with_no_steps_skips_the_expected_checks_still_waiting() {
    let scenario = Scenario::new("no steps")
        .expect_check(!Check::shows("never"))
        .expect_check(Check::within(30, Check::shows("never")));
    let mut app = scenario.headless_app();
    app.add_systems(Update, fail_once_started);

    let report = scenario.run_in(&mut app);

    assert!(report.run_error.is_some(), "{report:?}");
    let outcomes: Vec<_> = report.checks.iter().map(|check| &check.outcome).collect();
    assert_eq!(outcomes, [&Outcome::Pass, &Outcome::Skipped], "{report:?}");
}

#[test]
fn an_error_alone_fails_a_run_with_no_steps() {
    let scenario = Scenario::new("no steps").expect_check(!Check::shows("never"));
    let mut app = scenario.headless_app();
    app.add_systems(Update, fail_once_started);

    let report = scenario.run_in(&mut app);

    assert!(report.run_error.is_some(), "{report:?}");
    assert_eq!(report.status(true), ScenarioStatus::FailedAsExpected);
}

#[test]
fn a_run_left_active_on_the_app_does_not_take_the_panics_of_the_next() {
    let scenario = calm().setup(|world| {
        world.insert_resource(Armed);
    });
    let mut app = scenario.headless_app();
    // Gives the app its player.
    assert!(calm().run_in(&mut app).passed());
    app.add_systems(
        Update,
        explode_in_update.run_if(|armed: Option<Res<Armed>>, mut fired: Local<bool>| {
            let fire = armed.is_some() && !*fired;
            *fired |= fire;
            fire
        }),
    );
    app.world_mut()
        .resource_mut::<ScenarioPlayer>()
        .start(Scenario::new("left behind").steps([Step::wait(100)]));
    app.update();

    let report = scenario.run_in(&mut app);

    assert_setup_failure(&report, "update blew up");
}

#[test]
fn the_apps_own_error_handler_is_restored_after_a_panic_at_startup() {
    let scenario = calm();
    let mut app = scenario.headless_app();
    app.insert_resource(FallbackErrorHandler(app_handler));
    app.add_systems(Startup, explode_at_startup);

    assert!(!scenario.run_in(&mut app).passed());

    let handler = app.world().resource::<FallbackErrorHandler>().0;
    let expected: ErrorHandler = app_handler;
    assert!(core::ptr::fn_addr_eq(handler, expected));
}

#[test]
fn an_error_handler_the_app_sets_at_startup_outlasts_the_run() {
    let scenario = calm();
    let mut app = scenario.headless_app();
    app.add_systems(Startup, |mut commands: Commands| {
        commands.insert_resource(FallbackErrorHandler(app_handler));
    });

    assert!(scenario.run_in(&mut app).passed());

    let handler = app.world().resource::<FallbackErrorHandler>().0;
    let expected: ErrorHandler = app_handler;
    assert!(core::ptr::fn_addr_eq(handler, expected));
}

#[test]
fn the_apps_own_error_handler_is_restored_after_a_run() {
    let scenario = boom();
    let mut app = scenario.headless_app();
    app.insert_resource(FallbackErrorHandler(app_handler));

    assert!(!scenario.run_in(&mut app).passed());

    let handler = app.world().resource::<FallbackErrorHandler>().0;
    let expected: ErrorHandler = app_handler;
    assert!(core::ptr::fn_addr_eq(handler, expected));
}

/// Does what Bevy's `multi_threaded` executor does with a system that panics on a pool thread.
fn report_from_another_thread(handler: ErrorHandler) {
    std::thread::spawn(move || {
        handler(
            BevyError::panic("System panicked", Box::new("a worker blew up")),
            ErrorContext::System {
                name: DebugName::borrowed("worker_system"),
                last_run: Tick::new(0),
            },
        );
    })
    .join()
    .expect("the player's handler should keep the panic, not repeat it");
}

#[test]
fn a_panic_on_another_thread_fails_the_step_of_its_own_world_only() {
    let start = || {
        let mut app = calm().headless_app();
        assert!(calm().run_in(&mut app).passed());
        app.world_mut()
            .resource_mut::<ScenarioPlayer>()
            .start(calm());
        app.update();
        app
    };
    let mut failing = start();
    let mut other = start();

    report_from_another_thread(failing.world().resource::<FallbackErrorHandler>().0);
    for _ in 0..3 {
        failing.update();
        other.update();
    }

    let report = failing.world().resource::<ScenarioReport>();
    let failure = report.failures().join("\n");
    assert!(failure.contains("a worker blew up"), "{report:?}");
    assert!(failure.contains("worker_system"), "{report:?}");
    let report = other.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{report:?}");
}

const CHECK_PANIC: &str = "the app check `Now` panicked: the check blew up";
const TARGET_PANIC: &str = "the app target `Now` panicked: the target blew up";

fn step_outcome(report: &ScenarioReport, index: usize) -> Option<&Outcome> {
    report.steps.get(index).map(|record| &record.outcome)
}

fn check_outcomes(report: &ScenarioReport) -> Vec<&Outcome> {
    report.checks.iter().map(|check| &check.outcome).collect()
}

#[test]
fn a_panicking_app_check_fails_its_step_and_the_run_goes_on() {
    let report = Scenario::new("exploding check")
        .steps([Step::check(Check::app(Exploding::Now)), Step::wait(1)])
        .run_headless();

    assert_eq!(report.name, "exploding check");
    assert!(report.finished, "{report:?}");
    assert_eq!(
        step_outcome(&report, 0),
        Some(&Outcome::Fail(CHECK_PANIC.into())),
        "{report:?}"
    );
    assert_eq!(step_outcome(&report, 1), Some(&Outcome::Pass), "{report:?}");
}

#[test]
fn a_panicking_app_check_fails_within_and_not_and_each_expected_check() {
    let panics = Check::app(Exploding::Now);
    let report = Scenario::new("exploding expectations")
        .steps([Step::wait(1)])
        .expect_check(!Check::shows("nothing"))
        .expect_check(!panics.clone())
        .expect_check(Check::within(5, panics))
        .run_headless();

    assert!(report.finished, "{report:?}");
    assert_eq!(
        check_outcomes(&report),
        [
            &Outcome::Pass,
            &Outcome::Fail(CHECK_PANIC.into()),
            &Outcome::Fail(CHECK_PANIC.into()),
        ],
        "{report:?}"
    );
}

#[test]
fn a_panicking_app_target_fails_the_step_at_once() {
    let target = Target::app(ExplodingTarget::Now);
    for step in [
        Step::move_to(target.clone()),
        Step::move_to(target).forced(),
    ] {
        let report = Scenario::new("exploding target")
            .steps([step, Step::wait(1)])
            .run_headless();

        assert!(report.finished, "{report:?}");
        assert_eq!(
            step_outcome(&report, 0),
            Some(&Outcome::Fail(TARGET_PANIC.into())),
            "{report:?}"
        );
        assert_eq!(
            step_outcome(&report, 1),
            Some(&Outcome::Skipped),
            "{report:?}"
        );
    }
}

#[test]
fn a_panicking_app_target_is_named_as_the_app_describes_it() {
    let report = Scenario::new("described exploding target")
        .setup(|world| {
            world
                .get_resource_or_init::<TargetDescriptions>()
                .add(|target| matches!(target, Target::App(_)).then(|| "the station".to_owned()));
        })
        .step(Step::move_to(Target::app(ExplodingTarget::Now)))
        .run_headless();

    assert_eq!(
        report.failures(),
        ["step 1 (Move to the station): the app target `the station` panicked: the target blew up"]
    );
}

#[test]
fn a_negated_check_does_not_pass_on_a_panicking_app_target() {
    let target = Target::app(ExplodingTarget::Now);
    let report = Scenario::new("exploding target in a check")
        .steps([Step::wait(1)])
        .expect_check(!Check::exists(target.clone()))
        .expect_check(!Check::visible(Target::within(
            target.clone(),
            Target::text("Boom"),
        )))
        .expect_check(!Check::hovered(target))
        .run_headless();

    assert!(report.finished, "{report:?}");
    assert_eq!(
        check_outcomes(&report),
        [&Outcome::Fail(TARGET_PANIC.into()); 3],
        "{report:?}"
    );
}

#[test]
fn a_panicking_app_setup_is_a_setup_failure() {
    let report = calm()
        .app_setup(UiSetup::Panics)
        .expect_check(Check::shows("Boom"))
        .run_headless();

    assert_setup_failure(
        &report,
        "the setup `Panics` panicked: the app setup blew up",
    );
    assert_expect_skipped_once(&report);
}

#[test]
fn a_panicking_setup_closure_is_a_setup_failure() {
    let report = calm()
        .setup(|_| panic!("the closure blew up"))
        .run_headless();

    assert_setup_failure(&report, "the setup closure panicked: the closure blew up");
}

#[test]
fn a_panicking_view_is_returned_as_an_error() {
    let mut world = World::new();
    let app_view = calm().app_view(UiView::Panics).run_view(&mut world);
    let closure = calm()
        .view(|_| panic!("the closure blew up"))
        .run_view(&mut world);

    assert_eq!(
        app_view,
        Err("the view `Panics` panicked: the app view blew up".into())
    );
    assert_eq!(
        closure,
        Err("the view closure panicked: the closure blew up".into())
    );
}

#[test]
fn a_file_whose_setup_panics_fails_alone() {
    let dir = TestDir::new("setup-panics");
    for (name, setup) in [("a_boom", "Panics"), ("b_calm", "PlainUi")] {
        std::fs::write(
            dir.join(format!("{name}.ron")),
            format!("(format_version: 3, name: \"{name}\", setup: App({setup}), steps: [Wait(1)])"),
        )
        .expect("the file should be writable");
    }

    let results = run_ron_files(&dir, &Registry::default(), "", Scenario::run_headless)
        .expect("the directory should be readable");

    let passed: Vec<_> = results
        .iter()
        .map(|result| (result.name.as_str(), result.passed()))
        .collect();
    assert_eq!(passed, [("a_boom", false), ("b_calm", true)], "{results:?}");
}
