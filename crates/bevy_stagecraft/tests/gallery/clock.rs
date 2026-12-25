use core::time::Duration;
use std::{thread, time::Instant};

use crate::support::*;
use bevy::{prelude::*, time::TimeUpdateStrategy, ui::px, ui_widgets::Activate};
use bevy_stagecraft::{
    Check, FRAME_STEP, Gallery, GalleryAction, GalleryPlugin, GalleryState, Scenario, Speed, Step,
    Target,
    gallery::{GalleryPhase, PacedUpdate},
    player::ScenarioReport,
};

const OWN_STEP: Duration = Duration::from_millis(5);

#[derive(Resource)]
struct ClickedAt(Duration);

/// Shows "Saved" 0.4 s of the app's time after a click.
fn save_later() -> Scenario {
    Scenario::new("save later")
        .setup(|world| {
            spawn_app(world);
            world.add_observer(|_: On<Activate>, time: Res<Time>, mut commands: Commands| {
                commands.insert_resource(ClickedAt(time.elapsed()));
            });
        })
        .steps([
            Step::glide(Target::text("Add"), 5),
            Step::click(),
            Step::wait(30),
            Step::check(Check::shows("Saved")),
        ])
}

fn show_saved(mut commands: Commands, time: Res<Time>, clicked: Option<Res<ClickedAt>>) {
    if clicked.is_some_and(|at| time.elapsed() >= at.0 + Duration::from_millis(400)) {
        commands.spawn((AppRoot, Text::new("Saved")));
        commands.remove_resource::<ClickedAt>();
    }
}

fn own_clock_app() -> App {
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", [save_later()])).with_reset(reset_app),
    );
    app.insert_resource(TimeUpdateStrategy::ManualDuration(OWN_STEP))
        .add_systems(Update, show_saved);
    app
}

fn elapsed(app: &App) -> Duration {
    app.world().resource::<Time>().elapsed()
}

fn passed_time(app: &mut App, action: GalleryAction) -> Duration {
    let before = elapsed(app);
    ask(app, action);
    elapsed(app).saturating_sub(before)
}

fn update_time(app: &mut App) -> Duration {
    let before = elapsed(app);
    app.update();
    elapsed(app).saturating_sub(before)
}

#[test]
fn the_apps_clock_moves_a_sixtieth_of_a_second_for_every_script_frame() {
    let mut app = own_clock_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, finished);
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{report:?}");
}

#[test]
fn no_time_goes_by_in_the_app_while_the_script_is_paused() {
    let mut app = own_clock_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 3);
    assert_eq!(
        passed_time(&mut app, GalleryAction::TogglePlay),
        Duration::ZERO
    );
    for _ in 0..10 {
        assert_eq!(update_time(&mut app), Duration::ZERO);
    }
    assert_eq!(passed_time(&mut app, GalleryAction::StepFrame), FRAME_STEP);
    assert_eq!(update_time(&mut app), Duration::ZERO);
}

#[test]
fn the_right_key_moves_the_apps_clock_by_one_frame() {
    let mut app = own_clock_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 3);
    ask(&mut app, GalleryAction::TogglePlay);
    let window = scenarios_window(&mut app);
    let (frame, before) = (frames(app.world()), elapsed(&app));
    press_key_in(&mut app, window, KeyCode::ArrowRight);
    app.update();
    assert_eq!(frames(app.world()), frame + 1);
    assert_eq!(elapsed(&app).saturating_sub(before), FRAME_STEP);
}

#[test]
fn at_double_speed_an_update_gives_the_app_two_frames_of_time() {
    let mut app = own_clock_app();
    ask(&mut app, GalleryAction::SetSpeed(Speed::Double));
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 3);
    assert_eq!(update_time(&mut app), FRAME_STEP * 2);
}

#[test]
fn taking_over_gives_the_app_its_own_clock_back() {
    let mut app = own_clock_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 3);
    assert_eq!(passed_time(&mut app, GalleryAction::TakeOver), OWN_STEP);
    assert_eq!(update_time(&mut app), OWN_STEP);
    assert_eq!(passed_time(&mut app, GalleryAction::Resume), FRAME_STEP);
}

#[test]
fn a_recording_runs_on_the_apps_own_clock() {
    let dir = scenario_dir("clock-recording");
    let mut app = recording_app(&dir);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(OWN_STEP));
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 3);
    assert_eq!(
        passed_time(&mut app, GalleryAction::NewFromCurrent),
        OWN_STEP
    );
    assert_eq!(update_time(&mut app), OWN_STEP);
}

#[test]
fn a_finished_run_leaves_the_app_on_its_own_clock() {
    let mut app = own_clock_app();
    ask(&mut app, GalleryAction::ToggleLoop);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, finished);
    app.update();
    assert_eq!(update_time(&mut app), OWN_STEP);
}

/// Steps of every shape around a boundary: one frame, several, and none of their own.
fn short_steps() -> Scenario {
    let mut steps = vec![Step::wait(1); 10];
    steps.extend([
        Step::glide(Target::text("Add"), 5),
        Step::click(),
        Step::wait(3),
        Step::check(Check::shows("Add")),
        Step::wait(4),
    ]);
    Scenario::new("short steps").setup(spawn_app).steps(steps)
}

fn short_steps_app() -> App {
    app_with(GalleryPlugin::new(Gallery::new().group("All", [short_steps()])).with_reset(reset_app))
}

/// The app's time over a whole run, and what the script's frames and two settle updates make.
fn run_time(app: &mut App, actions: &[GalleryAction]) -> (Duration, Duration) {
    let before = elapsed(app);
    for action in actions {
        ask(app, action.clone());
        run_until(app, 200, |world| !is_playing(world));
    }
    let frames = app.world().resource::<ScenarioReport>().frames;
    (
        elapsed(app).saturating_sub(before),
        FRAME_STEP * (frames + 2),
    )
}

fn is_playing(world: &World) -> bool {
    !finished(world) && world.resource::<GalleryState>().is_playing()
}

#[test]
fn at_double_speed_a_run_gives_the_app_as_much_time_as_it_has_script_frames() {
    let mut app = short_steps_app();
    ask(&mut app, GalleryAction::SetSpeed(Speed::Double));
    let (passed, played) = run_time(&mut app, &[GalleryAction::Select(0)]);
    assert!(finished(app.world()));
    assert_eq!(passed, played);
}

/// A gallery that has played the first frame of `steps` at 2x, each update a sixtieth of a second.
fn double_speed_app(steps: Vec<Step>) -> App {
    let scenario = Scenario::new("double speed").setup(spawn_app).steps(steps);
    let mut app =
        app_with(GalleryPlugin::new(Gallery::new().group("All", [scenario])).with_reset(reset_app));
    app.insert_resource(PacedUpdate(FRAME_STEP));
    ask(&mut app, GalleryAction::SetSpeed(Speed::Double));
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 1);
    app
}

/// The script frames of each of the next `updates` updates.
fn frames_per_update(steps: Vec<Step>, updates: usize) -> Vec<u32> {
    let mut app = double_speed_app(steps);
    (0..updates)
        .map(|_| {
            let before = frames(app.world());
            app.update();
            frames(app.world()) - before
        })
        .collect()
}

/// The steps started at each point of the whole run's trace.
fn traced_at_double_speed(steps: Vec<Step>) -> Vec<usize> {
    let mut app = double_speed_app(steps);
    run_until(&mut app, 200, finished);
    app.update();
    app.world()
        .resource::<GalleryState>()
        .trace()
        .map_or_else(Vec::new, |trace| {
            trace.points().iter().map(|point| point.started).collect()
        })
}

#[test]
fn at_double_speed_every_step_of_several_frames_keeps_its_own_trace_point() {
    // The first update plays one frame, so these start out of phase with the updates.
    assert_eq!(
        traced_at_double_speed(vec![Step::wait(2); 4]),
        [0, 1, 2, 3, 4, 4]
    );
    assert_eq!(
        traced_at_double_speed(vec![Step::wait(3); 4]),
        [0, 1, 2, 3, 4, 4]
    );
}

#[test]
fn at_double_speed_at_most_two_one_frame_steps_share_a_trace_point() {
    assert_eq!(
        traced_at_double_speed(vec![Step::wait(1); 5]),
        [0, 1, 3, 5, 5]
    );
}

#[test]
fn at_double_speed_short_steps_play_two_frames_an_update() {
    let steps = [
        Step::wait(1),
        Step::caption("next"),
        Step::wait(1),
        Step::move_burst([Vec2::splat(10.0), Vec2::splat(20.0)]),
        Step::wait(0),
        Step::wait(1),
    ];
    let steps: Vec<Step> = core::iter::repeat_n(steps, 5).flatten().collect();
    assert_eq!(frames_per_update(steps, 8), [2; 8]);
}

#[test]
fn at_double_speed_a_step_that_reads_the_app_starts_in_an_update_of_its_own() {
    let steps = vec![
        Step::wait(2),
        Step::check(Check::shows("Add")),
        Step::wait(2),
        Step::click(),
        Step::wait(2),
    ];
    // The first frame is played before counting starts.
    assert_eq!(frames_per_update(steps, 5), [1, 1, 1, 1, 2]);
}

#[test]
fn a_jump_gives_the_app_no_time_for_the_frame_it_stops_before() {
    let mut app = short_steps_app();
    ask(&mut app, GalleryAction::Select(0));
    let (passed, played) = run_time(&mut app, &[GalleryAction::JumpTo(13)]);
    assert!(!finished(app.world()));
    assert_eq!(passed, played);
}

#[test]
fn playing_on_from_a_jump_past_a_check_gives_the_app_no_extra_time() {
    let mut app = short_steps_app();
    ask(&mut app, GalleryAction::Select(0));
    let actions = [GalleryAction::JumpTo(14), GalleryAction::TogglePlay];
    let (passed, played) = run_time(&mut app, &actions);
    assert!(finished(app.world()));
    assert_eq!(passed, played);
}

#[derive(Resource, Default)]
struct ClickCounts(Vec<u8>);

fn spawn_pad(world: &mut World) {
    world.init_resource::<ClickCounts>();
    world
        .spawn((
            AppRoot,
            Node {
                width: px(100),
                height: px(100),
                ..Node::default()
            },
        ))
        .observe(|click: On<PointerClick>, mut counts: ResMut<ClickCounts>| {
            counts.0.push(click.count);
        });
}

fn two_clicks(frames_apart: u16) -> App {
    let scenario = Scenario::new("two clicks").setup(spawn_pad).steps([
        Step::move_to(Target::screen(Vec2::splat(50.0))),
        Step::click(),
        Step::wait(frames_apart - 1),
        Step::click(),
    ]);
    let mut app =
        app_with(GalleryPlugin::new(Gallery::new().group("All", [scenario])).with_reset(reset_app));
    // Longer than a frame, so the app drifts far from the script on real time.
    app.add_systems(Last, || thread::sleep(Duration::from_millis(30)));
    app
}

fn click_counts(app: &App) -> &[u8] {
    app.world()
        .get_resource::<ClickCounts>()
        .map_or(&[], |counts| &counts.0)
}

#[test]
fn a_double_click_in_the_gallery_goes_by_script_frames() {
    for (frames_apart, count) in [(28, 2), (32, 1)] {
        let mut app = two_clicks(frames_apart);
        ask(&mut app, GalleryAction::Select(0));
        run_until(&mut app, 200, finished);
        assert_eq!(
            click_counts(&app),
            [1, count],
            "{frames_apart} frames apart"
        );
    }
}

#[test]
fn pausing_the_script_does_not_split_a_double_click() {
    let mut app = two_clicks(10);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| {
        world
            .get_resource::<ClickCounts>()
            .is_some_and(|counts| counts.0.len() == 1)
    });
    ask(&mut app, GalleryAction::TogglePlay);
    thread::sleep(Duration::from_millis(600));
    app.update();
    ask(&mut app, GalleryAction::TogglePlay);
    run_until(&mut app, 100, finished);
    assert_eq!(click_counts(&app), [1, 2]);
}

fn long_wait_app() -> App {
    let scenario = Scenario::new("long wait")
        .setup(spawn_app)
        .steps([Step::wait(1000)]);
    app_with(GalleryPlugin::new(Gallery::new().group("All", [scenario])).with_reset(reset_app))
}

fn play_long_wait(app: &mut App) {
    ask(app, GalleryAction::Select(0));
    run_until(app, 100, |world| {
        world.resource::<GalleryState>().phase() == GalleryPhase::Running
    });
}

fn automatic_clock_app() -> App {
    let mut app = long_wait_app();
    app.insert_resource(TimeUpdateStrategy::Automatic);
    play_long_wait(&mut app);
    app
}

fn real_time(app: &App) -> Time<Real> {
    *app.world().resource::<Time<Real>>()
}

#[test]
fn an_automatic_clock_comes_back_without_the_time_of_a_pause() {
    const PAUSE: Duration = Duration::from_millis(500);
    let mut app = automatic_clock_app();
    ask(&mut app, GalleryAction::TogglePlay);
    thread::sleep(PAUSE);
    app.update();
    let before = real_time(&app).elapsed();
    ask(&mut app, GalleryAction::TakeOver);
    let back = real_time(&app);
    assert!(back.delta() < PAUSE / 2, "{:?}", back.delta());
    assert_eq!(back.elapsed(), before + back.delta());
}

#[test]
fn an_automatic_clock_comes_back_running_when_the_script_ran_ahead_of_real_time() {
    let mut app = long_wait_app();
    app.insert_resource(TimeUpdateStrategy::Automatic)
        .insert_resource(PacedUpdate(FRAME_STEP));
    play_long_wait(&mut app);
    // 5 s of the script, in far less real time.
    for _ in 0..300 {
        app.update();
    }
    ask(&mut app, GalleryAction::TakeOver);
    assert!(real_time(&app).delta() > Duration::ZERO);
}

/// Script frames of `updates` updates, each as long as `update` says.
fn frames_in(mut app: App, update: Duration, updates: usize, speed: Speed) -> u32 {
    app.insert_resource(PacedUpdate(update));
    ask(&mut app, GalleryAction::SetSpeed(speed));
    play_long_wait(&mut app);
    // The first update of a run has only one frame it is sure may play.
    app.update();
    let before = frames(app.world());
    for _ in 0..updates {
        app.update();
    }
    frames(app.world()) - before
}

// Rounded up, so that a second's worth of updates adds up to at least a second.
const AT_144_HZ: Duration = Duration::from_nanos(6_944_445);
const AT_30_HZ: Duration = Duration::from_nanos(33_333_334);

#[test]
fn the_script_plays_at_the_same_pace_whatever_the_update_rate() {
    for (speed, at_fast, at_slow) in [
        (Speed::Quarter, 15, 15),
        (Speed::Half, 30, 30),
        (Speed::Normal, 60, 30),
        (Speed::Double, 120, 60),
    ] {
        let label = speed.label();
        let fast = frames_in(long_wait_app(), AT_144_HZ, 144, speed);
        assert_eq!(fast, at_fast, "{label} at 144 Hz");
        let slow = frames_in(long_wait_app(), AT_30_HZ, 30, speed);
        assert_eq!(slow, at_slow, "{label} at 30 Hz");
    }
}

#[test]
fn the_apps_own_time_strategy_does_not_change_the_pace() {
    for step in [FRAME_STEP, Duration::from_millis(1), Duration::ZERO] {
        let mut app = long_wait_app();
        app.insert_resource(TimeUpdateStrategy::ManualDuration(step));
        assert_eq!(
            frames_in(app, AT_144_HZ, 144, Speed::Normal),
            60,
            "{step:?}"
        );
    }
}

#[test]
fn on_the_wall_clock_an_update_plays_a_frame_only_once_one_is_due() {
    for strategy in [
        TimeUpdateStrategy::Automatic,
        TimeUpdateStrategy::ManualDuration(FRAME_STEP),
        TimeUpdateStrategy::ManualDuration(Duration::ZERO),
    ] {
        let mut app = long_wait_app();
        app.world_mut().remove_resource::<PacedUpdate>();
        app.insert_resource(strategy);
        play_long_wait(&mut app);

        let (before, start) = (frames(app.world()), Instant::now());
        for _ in 0..200 {
            app.update();
        }
        let due = start.elapsed().as_nanos() / FRAME_STEP.as_nanos() + 1;
        assert!(u128::from(frames(app.world()) - before) <= due);

        app.add_systems(Last, || thread::sleep(Duration::from_millis(20)));
        app.update();
        let before = frames(app.world());
        for _ in 0..10 {
            app.update();
        }
        assert_eq!(frames(app.world()) - before, 10);
    }
}

#[derive(Resource)]
struct PressDelta(Duration);

#[test]
fn the_press_after_a_stepped_hover_check_still_comes_with_its_frame_of_time() {
    let scenario = Scenario::new("press").setup(spawn_app).steps([
        Step::move_to(Target::text("Add")),
        Step::click(),
        Step::wait(3),
    ]);
    let mut app =
        app_with(GalleryPlugin::new(Gallery::new().group("All", [scenario])).with_reset(reset_app));
    app.add_systems(
        Update,
        |buttons: Res<ButtonInput<MouseButton>>, time: Res<Time>, mut commands: Commands| {
            if buttons.just_pressed(MouseButton::Left) {
                commands.insert_resource(PressDelta(time.delta()));
            }
        },
    );
    ask(&mut app, GalleryAction::Select(0));

    for _ in 0..2 {
        ask(&mut app, GalleryAction::StepStep);
        for _ in 0..20 {
            app.update();
        }
    }

    assert_eq!(app.world().resource::<PressDelta>().0, FRAME_STEP);
}
