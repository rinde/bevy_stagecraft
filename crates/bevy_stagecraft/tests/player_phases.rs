#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    clippy::missing_assert_message,
    reason = "tests may panic on a broken setup"
)]

use bevy::prelude::*;
use bevy_stagecraft::{
    Check, Scenario, ScenarioPlayer, ScenarioPlayerPlugin, ScenarioReport, Step, Target,
};

const LIMIT: usize = 500;

fn spawn_ui(world: &mut World) {
    world.spawn(Camera2d);
    world.spawn((
        Name::new("Pad"),
        Node {
            width: px(100),
            height: px(50),
            ..Node::default()
        },
    ));
}

fn scenario() -> Scenario {
    Scenario::new("phases").setup(spawn_ui).steps([
        Step::move_to(Target::name("Pad")),
        Step::wait(3),
        Step::wait(3),
    ])
}

fn ready_app() -> App {
    let scenario = scenario();
    let mut app = scenario.headless_app();
    Plugin::build(&ScenarioPlayerPlugin, &mut app);
    scenario
        .run_setup(app.world_mut())
        .expect("the setup builds");
    app.update();
    app.update();
    app
}

fn player(app: &mut App) -> Mut<'_, ScenarioPlayer> {
    app.world_mut().resource_mut::<ScenarioPlayer>()
}

fn update_until(app: &mut App, done: impl Fn(&ScenarioPlayer) -> bool) {
    for _ in 0..LIMIT {
        if done(app.world().resource::<ScenarioPlayer>()) {
            return;
        }
        app.update();
    }
    panic!("the player never got there");
}

fn restart_runs_to_the_end(app: &mut App) {
    player(app).start(scenario());
    assert!(player(app).is_active());
    assert!(!player(app).halted());
    update_until(app, |player| !player.is_active());
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn an_idle_player_starts_before_and_after_a_run() {
    let mut app = ready_app();
    assert!(!player(&mut app).is_active());
    restart_runs_to_the_end(&mut app);
    restart_runs_to_the_end(&mut app);
    player(&mut app).stop();
    restart_runs_to_the_end(&mut app);
}

#[test]
fn a_pending_player_starts_the_newer_scenario() {
    let mut app = ready_app();
    player(&mut app).start_after_setup(scenario(), Err("stale".into()));
    restart_runs_to_the_end(&mut app);
}

#[test]
fn a_running_player_starts_over() {
    let mut app = ready_app();
    player(&mut app).start(scenario());
    update_until(&mut app, |player| player.steps_started() == 2);
    restart_runs_to_the_end(&mut app);
}

#[test]
fn a_halted_player_starts_over_and_keeps_its_halt_point() {
    let mut app = ready_app();
    player(&mut app).pause_before(Some(1));
    player(&mut app).start(scenario());
    update_until(&mut app, ScenarioPlayer::halted);

    player(&mut app).start(scenario());
    assert!(!player(&mut app).halted());
    update_until(&mut app, ScenarioPlayer::halted);
    assert_eq!(player(&mut app).steps_started(), 1);

    player(&mut app).pause_before(None);
    update_until(&mut app, |player| !player.is_active());
    assert!(app.world().resource::<ScenarioReport>().passed());
}

#[test]
fn run_in_plays_to_the_end_of_an_app_whose_player_has_a_halt_point() {
    let mut app = scenario().headless_app();
    Plugin::build(&ScenarioPlayerPlugin, &mut app);
    player(&mut app).pause_before(Some(1));
    let report = scenario().run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert!(!player(&mut app).is_active());
}

#[test]
fn a_screenshot_check_takes_a_frame_where_no_picture_is_taken() {
    let waits = scenario().run_headless().frames;
    let step = scenario().steps([Step::check(Check::screenshot("step"))]);
    assert_eq!(step.run_headless().frames, waits + 1);
    let expect = step.expect_check(Check::screenshot("end"));
    assert_eq!(expect.run_headless().frames, waits + 2);
}

#[test]
fn a_screenshot_check_in_its_frame_is_not_at_a_step_boundary() {
    let mut app = ready_app();
    let scenario = scenario().steps([Step::check(Check::screenshot("step"))]);
    let steps = scenario.script().len();
    player(&mut app).start(scenario);
    update_until(&mut app, |player| player.steps_started() == steps);
    assert!(!player(&mut app).at_step_boundary());
    app.update();
    assert!(player(&mut app).at_step_boundary());
}
