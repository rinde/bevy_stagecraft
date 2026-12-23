use core::time::Duration;

use crate::support::*;
use bevy::{prelude::*, time::TimeUpdateStrategy, ui_widgets::Activate};
use bevy_stagecraft::{
    Check, FRAME_STEP, Gallery, GalleryAction, GalleryPlugin, Scenario, Speed, Step, Target,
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
    real_key(&mut app, window, KeyCode::ArrowRight);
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
    drop(std::fs::remove_dir_all(&dir));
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
