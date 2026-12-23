#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::panic,
    reason = "tests may panic on a broken setup"
)]

use core::{
    cell::Cell,
    sync::atomic::{AtomicU32, Ordering},
};

use bevy::{
    app::AppExit,
    ecs::error::{Severity, match_severity},
    input::{
        ButtonInput, ButtonState,
        keyboard::{Key, KeyCode, KeyboardInput, NativeKey},
        mouse::{
            AccumulatedMouseMotion, MouseButton, MouseButtonInput, MouseMotion, MouseScrollUnit,
            MouseWheel,
        },
        touch::{TouchInput, TouchPhase, Touches},
    },
    picking::events::PointerOver,
    picking::input::PointerInputSettings,
    prelude::*,
    ui::InteractionDisabled,
    ui::{
        ComputedNode, ComputedUiTargetCamera, OverflowAxis, ScrollPosition, UiGlobalTransform, px,
    },
    ui_widgets::{Activate, Button},
    utils::prelude::DebugName,
    window::{
        CursorMoved, ExitSystems, PrimaryWindow, WindowEvent, WindowResolution, exit_on_all_closed,
    },
};
use bevy_stagecraft::gallery::GalleryPhase;
use bevy_stagecraft::{
    AppSetup, Check, Gallery, GalleryAction, GalleryEntry, GalleryPlugin, GalleryRunReport,
    GalleryState, GalleryTab, HeadlessPlugins, Measure, NoiseFilter, NoisePreset, Outcome, Probe,
    RECORDING_WINDOW_SIZE, ReflectAppSetup, Registry, Scenario, ScenarioOutcome, ScenarioPlayer,
    ScenarioResult, ScenariosCamera, ScenariosWindow, Script, SessionHooks, SessionRecorder, Speed,
    Step, Target, TraceWorld, Variant, WidgetRole,
    overlay::{
        OverlayCheckpointFlash, OverlayFinger, OverlayPickOutline, OverlayRoot, OverlayTouchMark,
        PickHighlight,
    },
    player::ScenarioReport,
    script::Setup,
};

#[derive(Resource, Default, Reflect)]
#[reflect(Resource)]
struct Count(u32);

#[derive(Resource, Default)]
struct Resets(u32);

#[derive(Component)]
struct AppRoot;

#[derive(Resource, Default)]
struct SeenPresses(u32);

#[derive(Resource, Default)]
struct SeenCursor(Option<Vec2>);

fn spawn_app(world: &mut World) {
    for (label, left) in [("Add", 100), ("Restart", 300)] {
        world
            .spawn((
                AppRoot,
                Button,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(left),
                    top: px(100),
                    width: px(120),
                    height: px(60),
                    ..Node::default()
                },
                BackgroundColor(Color::WHITE),
                children![Text::new(label)],
            ))
            .observe(|_: On<Activate>, mut count: ResMut<Count>| count.0 += 1);
    }
}

fn reset_app(world: &mut World) {
    let roots: Vec<Entity> = world
        .query_filtered::<Entity, With<AppRoot>>()
        .iter(world)
        .collect();
    for root in roots {
        world.despawn(root);
    }
    world.insert_resource(Count(0));
    world.resource_mut::<Resets>().0 += 1;
}

fn adds(times: u32) -> Scenario {
    let mut steps = vec![Step::glide(Target::text("Add"), 10)];
    for _ in 0..times {
        steps.push(Step::click());
        steps.push(Step::wait(2));
    }
    steps.push(Step::check(Check::resource::<Count>(".0").eq(times)));
    Scenario::new(format!("add {times}"))
        .setup(spawn_app)
        .window_size(640, 480)
        .steps(steps)
        .expect_check(Check::resource::<Count>(".0").eq(times))
}

fn spawn_form(world: &mut World) {
    spawn_app(world);
    world.spawn((
        AppRoot,
        Button,
        InteractionDisabled,
        Node {
            position_type: PositionType::Absolute,
            left: px(100),
            top: px(250),
            width: px(120),
            height: px(60),
            ..Node::default()
        },
        BackgroundColor(Color::WHITE),
        children![Text::new("Save")],
    ));
}

#[derive(Reflect, Debug, Clone, PartialEq)]
#[reflect(AppSetup)]
enum GallerySetup {
    Counted { count: u32, form: bool },
    Lost,
}

#[derive(Resource)]
struct CaptureFails;

#[derive(Resource)]
struct CaptureNothing;

impl AppSetup for GallerySetup {
    fn build(&self, world: &mut World) -> Result<(), String> {
        let Self::Counted { count, form } = self else {
            return Err("the save is gone".into());
        };
        world.spawn(Camera2d);
        world.insert_resource(Count(*count));
        if *form {
            spawn_form(world);
        } else {
            spawn_app(world);
        }
        Ok(())
    }

    fn capture(
        world: &mut World,
        _dir: &std::path::Path,
        _stem: &str,
    ) -> Result<Option<Self>, String> {
        if world.contains_resource::<CaptureFails>() {
            return Err("no way to save this app".into());
        }
        if world.contains_resource::<CaptureNothing>() {
            return Ok(None);
        }
        Ok(Some(Self::Counted {
            count: world.get_resource::<Count>().map_or(0, |count| count.0),
            form: Probe::new(world).has_text("Save"),
        }))
    }
}

fn form() -> Scenario {
    Scenario::new("form")
        .setup(spawn_form)
        .window_size(640, 480)
        .steps([Step::wait(5)])
}

fn restart_the_app_button() -> Scenario {
    Scenario::new("restart button")
        .setup(spawn_app)
        .steps([Step::glide(Target::text("Restart"), 5), Step::click()])
        .expect_check(Check::resource::<Count>(".0").eq(1_u32))
}

fn gallery() -> Gallery {
    Gallery::new()
        .group(
            "Counting",
            [
                GalleryEntry::new(adds(2)).described("Two clicks"),
                GalleryEntry::new(adds(3)),
            ],
        )
        .group("Names", [restart_the_app_button()])
        .group("Forms", [form()])
}

const FORM: usize = 3;

fn app_with(plugin: GalleryPlugin) -> App {
    let mut app = App::new();
    app.add_plugins((HeadlessPlugins::default(), plugin))
        .init_resource::<Count>()
        .init_resource::<Resets>()
        .init_resource::<SeenCursor>()
        // Headless apps have no render world to sync a despawned camera to:
        // the reset hook must not despawn cameras.
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .add_systems(
            Update,
            |windows: Query<&Window, With<PrimaryWindow>>, mut seen: ResMut<SeenCursor>| {
                seen.0 = windows.iter().next().and_then(Window::cursor_position);
            },
        );
    app.finish();
    app.cleanup();
    app.update();
    app
}

fn gallery_app() -> App {
    app_with(
        GalleryPlugin::new(gallery())
            .with_reset(reset_app)
            .with_loop_pause(2),
    )
}

fn ask(app: &mut App, action: GalleryAction) {
    app.world_mut()
        .resource_mut::<GalleryState>()
        .request(action);
    app.update();
}

fn run_until(app: &mut App, limit: usize, done: impl Fn(&World) -> bool) {
    for _ in 0..limit {
        if done(app.world()) {
            return;
        }
        app.update();
    }
    assert!(done(app.world()), "gave up after {limit} updates");
}

fn finished(world: &World) -> bool {
    world.resource::<ScenarioReport>().finished
}

fn count(world: &World) -> u32 {
    world.resource::<Count>().0
}

fn frames(world: &World) -> u32 {
    world.resource::<ScenarioReport>().frames
}

fn primary(app: &mut App) -> Entity {
    app.world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(app.world())
        .expect("a primary window")
}

fn scenarios_window(app: &mut App) -> Entity {
    app.world_mut()
        .query_filtered::<Entity, With<ScenariosWindow>>()
        .single(app.world())
        .expect("a Scenarios window")
}

fn real_move(app: &mut App, window: Entity, position: Vec2) {
    if let Some(mut window) = app.world_mut().get_mut::<Window>(window) {
        window.set_cursor_position(Some(position));
    }
    let moved = CursorMoved {
        window,
        position,
        delta: None,
    };
    app.world_mut()
        .write_message(WindowEvent::from(moved.clone()));
    app.world_mut().write_message(moved);
}

fn real_button(app: &mut App, window: Entity, state: ButtonState) {
    let input = MouseButtonInput {
        button: MouseButton::Left,
        state,
        window,
    };
    app.world_mut().write_message(WindowEvent::from(input));
    app.world_mut().write_message(input);
    app.update();
}

fn real_click(app: &mut App, window: Entity) {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        real_button(app, window, state);
    }
}

fn real_key(app: &mut App, window: Entity, key_code: KeyCode) {
    let input = KeyboardInput {
        key_code,
        logical_key: Key::Unidentified(NativeKey::Unidentified),
        state: ButtonState::Pressed,
        text: None,
        repeat: false,
        window,
    };
    app.world_mut()
        .write_message(WindowEvent::from(input.clone()));
    app.world_mut().write_message(input);
}

fn center_of_button_with(app: &mut App, text: &str) -> Vec2 {
    let world = app.world_mut();
    let label = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .find(|(_, shown)| shown.0 == text)
        .expect("a node shows the text")
        .0;
    let button = world.get::<ChildOf>(label).expect("a button").parent();
    let node = world.get::<ComputedNode>(button).expect("laid out");
    let transform = world.get::<UiGlobalTransform>(button).expect("positioned");
    transform.affine().translation * node.inverse_scale_factor
}

#[test]
fn picking_a_scenario_resets_the_app_and_plays_it_to_a_passing_result() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, finished);
    assert_eq!(count(app.world()), 2);
    assert!(app.world().resource::<ScenarioReport>().passed());
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.result(0), Some(ScenarioResult::Passed));
    assert_eq!(state.result(1), None, "the other entry has not run");
    assert_eq!(app.world().resource::<Resets>().0, 1);
}

#[test]
fn a_failing_scenario_records_a_failing_result() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(1));
    run_until(&mut app, 400, |world| frames(world) > 12);
    app.world_mut().insert_resource(Count(100));
    run_until(&mut app, 400, finished);
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.result(1), Some(ScenarioResult::Failed));
}

#[test]
fn the_window_takes_the_scenarios_size() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    let window = primary(&mut app);
    let size = app
        .world()
        .get::<Window>(window)
        .expect("window")
        .resolution
        .size();
    assert_eq!(size, Vec2::new(640.0, 480.0));
}

#[test]
fn pause_holds_the_script_and_step_frame_runs_exactly_one_frame() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 5);
    ask(&mut app, GalleryAction::TogglePlay);
    let held = frames(app.world());
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(frames(app.world()), held, "paused");
    assert!(!app.world().resource::<GalleryState>().is_playing());
    ask(&mut app, GalleryAction::StepFrame);
    assert_eq!(frames(app.world()), held + 1, "one frame");
    app.update();
    assert_eq!(frames(app.world()), held + 1, "and then paused again");
    ask(&mut app, GalleryAction::TogglePlay);
    run_until(&mut app, 400, finished);
    assert_eq!(count(app.world()), 2, "playing on from where it stopped");
}

#[test]
fn step_to_next_step_runs_to_a_step_boundary_and_pauses() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 3);
    ask(&mut app, GalleryAction::StepStep);
    for _ in 0..30 {
        app.update();
    }
    assert_eq!(frames(app.world()), 10, "the glide is over");
    assert_eq!(count(app.world()), 0, "the click has not happened");
    ask(&mut app, GalleryAction::StepStep);
    for _ in 0..30 {
        app.update();
    }
    assert_eq!(
        frames(app.world()),
        11,
        "the click is one step of one frame"
    );
    assert_eq!(count(app.world()), 1);
}

#[test]
fn slower_speeds_play_fewer_frames_per_update_and_faster_ones_more_without_stale_checks() {
    let frames_after = |speed: Speed, updates: usize| {
        let mut app = gallery_app();
        ask(&mut app, GalleryAction::ToggleLoop);
        ask(&mut app, GalleryAction::SetSpeed(speed));
        ask(&mut app, GalleryAction::Select(0));
        for _ in 0..(updates + 3) {
            app.update();
        }
        frames(app.world())
    };
    let quarter = frames_after(Speed::Quarter, 7);
    let half = frames_after(Speed::Half, 7);
    let normal = frames_after(Speed::Normal, 7);
    let double = frames_after(Speed::Double, 7);
    assert!(
        quarter < half && half < normal && normal < double,
        "{quarter} {half} {normal} {double}"
    );
    assert!(double <= normal * 2);

    let mut app = gallery_app();
    ask(&mut app, GalleryAction::SetSpeed(Speed::Double));
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, finished);
    assert!(
        app.world().resource::<ScenarioReport>().passed(),
        "{:?}",
        app.world().resource::<ScenarioReport>().failures()
    );
}

#[test]
fn a_looping_gallery_resets_and_plays_again_after_a_pause() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, finished);
    assert_eq!(app.world().resource::<Resets>().0, 1);
    run_until(&mut app, 100, |world| world.resource::<Resets>().0 == 2);
    assert_eq!(
        count(app.world()),
        0,
        "the second run starts from a fresh app"
    );
    run_until(&mut app, 400, |world| finished(world) && count(world) == 2);
}

#[test]
fn without_looping_a_finished_scenario_stays_finished_until_asked_again() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::ToggleLoop);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, finished);
    for _ in 0..30 {
        app.update();
    }
    assert_eq!(app.world().resource::<Resets>().0, 1, "no second run");
    assert!(app.world().resource::<GalleryState>().is_finished());
    ask(&mut app, GalleryAction::TogglePlay);
    assert_eq!(app.world().resource::<Resets>().0, 2, "play runs it again");
}

#[test]
fn a_finished_scenario_that_does_not_loop_is_not_playing() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::ToggleLoop);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, finished);
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_finished());
    assert!(!state.is_playing());
    ask(&mut app, GalleryAction::ToggleLoop);
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_playing(), "it starts again after the loop pause");
}

#[test]
fn restart_resets_the_app_and_starts_over() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, |world| count(world) == 1);
    ask(&mut app, GalleryAction::Restart);
    assert_eq!(count(app.world()), 0);
    assert_eq!(app.world().resource::<Resets>().0, 2);
    run_until(&mut app, 400, finished);
    assert_eq!(count(app.world()), 2);
}

#[test]
fn moving_and_clicking_the_real_mouse_over_the_app_changes_nothing_during_playback() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    assert!(
        !app.world()
            .resource::<PointerInputSettings>()
            .is_mouse_enabled,
        "Bevy's own mouse picking is off while the script plays"
    );
    let window = primary(&mut app);
    let script_cursor = app
        .world()
        .get::<Window>(window)
        .and_then(Window::cursor_position);
    let _ = script_cursor;
    let add = center_of_button_with(&mut app, "Add");
    real_move(&mut app, window, add);
    real_click(&mut app, window);
    real_key(&mut app, window, KeyCode::KeyA);
    app.update();
    assert_eq!(
        count(app.world()),
        0,
        "the real click did not reach the app"
    );
    assert!(
        !app.world()
            .resource::<ButtonInput<KeyCode>>()
            .pressed(KeyCode::KeyA)
    );
    assert!(
        !app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left),
    );
    let seen = app.world().resource::<SeenCursor>().0.expect("a cursor");
    assert!(
        seen.distance(add) > 1.0 || frames(app.world()) > 10,
        "the script's, not the mouse's: {seen} vs {add}"
    );
    run_until(&mut app, 400, finished);
    assert!(
        app.world().resource::<ScenarioReport>().passed(),
        "{:?}",
        app.world().resource::<ScenarioReport>().failures()
    );
    assert_eq!(count(app.world()), 2);
}

#[test]
fn the_real_cursor_position_is_put_back_after_the_script_cursor_was_shown() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 6);
    let window = primary(&mut app);
    real_move(&mut app, window, Vec2::new(500.0, 400.0));
    app.update();
    // The window holds the real position again after the update, so
    // `bevy_winit` never moves the operating system's pointer.
    let after = app
        .world()
        .get::<Window>(window)
        .and_then(Window::cursor_position);
    assert_eq!(after, Some(Vec2::new(500.0, 400.0)));
    let seen = app.world().resource::<SeenCursor>().0.expect("a cursor");
    assert!(seen.distance(Vec2::new(500.0, 400.0)) > 1.0, "{seen}");
}

#[test]
fn take_over_pauses_the_script_and_gives_the_app_back_to_the_real_mouse() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::TakeOver);
    assert!(app.world().resource::<GalleryState>().is_taken_over());
    app.update();
    assert!(
        app.world()
            .resource::<PointerInputSettings>()
            .is_mouse_enabled
    );
    let held = frames(app.world());
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(frames(app.world()), held, "the script is paused");
    let window = primary(&mut app);
    let add = center_of_button_with(&mut app, "Add");
    real_move(&mut app, window, add);
    app.update();
    app.update();
    real_click(&mut app, window);
    app.update();
    assert_eq!(count(app.world()), 1, "the real click reached the app");
    let seen = app.world().resource::<SeenCursor>().0.expect("a cursor");
    assert!(seen.distance(add) < 1.0, "the real cursor is back: {seen}");

    ask(&mut app, GalleryAction::Resume);
    app.update();
    assert!(
        !app.world()
            .resource::<PointerInputSettings>()
            .is_mouse_enabled
    );
    assert!(app.world().resource::<GalleryState>().is_playing());
    run_until(&mut app, 400, |world| frames(world) > held);
}

#[test]
fn taking_over_releases_what_the_script_was_holding() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 12);
    app.world_mut()
        .resource_mut::<bevy_stagecraft::SyntheticInput>()
        .press_button(MouseButton::Left);
    app.update();
    assert!(
        app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left)
    );
    ask(&mut app, GalleryAction::TakeOver);
    app.update();
    assert!(
        !app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left)
    );
}

#[derive(Resource, Default)]
struct ReleasedAt(Vec<Vec2>);

#[test]
fn restarting_releases_a_held_button_where_the_pointer_is() {
    let mut app = gallery_app();
    app.init_resource::<ReleasedAt>();
    ask(&mut app, GalleryAction::Select(FORM));
    run_until(&mut app, 100, finished);
    let at = Vec2::new(100.0, 80.0);
    // Outside `AppRoot`, so it survives the reset.
    app.world_mut()
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: px(200),
                height: px(160),
                ..Node::default()
            },
            BackgroundColor(Color::WHITE),
        ))
        .observe(
            |release: On<PointerRelease>, mut released: ResMut<ReleasedAt>| {
                released.0.push(release.pointer.position);
            },
        );
    ask(&mut app, GalleryAction::TakeOver);
    app.update();
    app.world_mut()
        .resource_mut::<bevy_stagecraft::SyntheticInput>()
        .move_cursor(at);
    app.update();
    app.update();
    app.world_mut()
        .resource_mut::<bevy_stagecraft::SyntheticInput>()
        .press_button(MouseButton::Left);
    app.update();
    ask(&mut app, GalleryAction::Restart);
    assert_eq!(app.world().resource::<ReleasedAt>().0, [at]);
}

#[derive(Resource, Default)]
struct SummedMotion(Vec2);

fn summing_motion_app() -> App {
    let mut app = gallery_app();
    app.init_resource::<SummedMotion>().add_systems(
        Update,
        |motion: Res<AccumulatedMouseMotion>, mut summed: ResMut<SummedMotion>| {
            summed.0 += motion.delta;
        },
    );
    app
}

fn summed_motion(app: &App) -> Vec2 {
    app.world().resource::<SummedMotion>().0
}

fn play_summing_motion(app: &mut App) -> Vec2 {
    app.world_mut().resource_mut::<SummedMotion>().0 = Vec2::ZERO;
    ask(app, GalleryAction::Select(0));
    run_until(app, 400, finished);
    summed_motion(app)
}

#[test]
fn a_replay_in_the_gallery_sums_the_same_mouse_motion() {
    let mut app = summing_motion_app();
    let first = play_summing_motion(&mut app);
    assert_ne!(first, Vec2::ZERO);
    assert_eq!(play_summing_motion(&mut app), first);
}

#[test]
fn real_mouse_motion_reaches_the_app_only_while_the_script_lacks_the_mouse() {
    let mut app = summing_motion_app();
    let real = MouseMotion {
        delta: Vec2::new(5.0, 7.0),
    };
    app.world_mut().write_message(real);
    app.update();
    assert_eq!(summed_motion(&app), real.delta);

    let scripted = play_summing_motion(&mut app);
    ask(&mut app, GalleryAction::Select(0));
    app.world_mut().resource_mut::<SummedMotion>().0 = Vec2::ZERO;
    for _ in 0..400 {
        if finished(app.world()) {
            break;
        }
        app.world_mut().write_message(real);
        app.update();
    }
    assert_eq!(summed_motion(&app), scripted);
}

#[test]
fn a_script_clicking_a_label_the_gallery_also_uses_finds_only_the_apps() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(2));
    run_until(&mut app, 400, finished);
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(count(app.world()), 1);
}

#[test]
fn the_scenarios_window_has_its_own_camera_and_the_overlay_stays_with_the_app() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 6);
    let world = app.world_mut();
    let scenarios_camera = world
        .query_filtered::<Entity, With<ScenariosCamera>>()
        .single(world)
        .expect("one Scenarios camera");
    let app_camera = world
        .query_filtered::<Entity, (With<Camera2d>, Without<ScenariosCamera>)>()
        .single(world)
        .expect("the app's camera");
    let overlay: Vec<_> = world
        .query_filtered::<&ComputedUiTargetCamera, With<OverlayRoot>>()
        .iter(world)
        .map(ComputedUiTargetCamera::get)
        .collect();
    assert_ne!(overlay.len(), 0);
    assert!(
        overlay.iter().all(|camera| *camera == Some(app_camera)),
        "the overlay is drawn by the app's camera, not the Scenarios one"
    );
    let on_scenarios_camera = world
        .query::<&ComputedUiTargetCamera>()
        .iter(world)
        .filter(|camera| camera.get() == Some(scenarios_camera))
        .count();
    assert!(
        on_scenarios_camera > 10,
        "the Scenarios UI is on its own camera"
    );
}

#[test]
fn the_scenarios_window_is_a_second_window_with_a_catalogue_of_results() {
    let mut app = gallery_app();
    let primary = primary(&mut app);
    let second = scenarios_window(&mut app);
    assert_ne!(primary, second);
    let title = &app.world().get::<Window>(second).expect("window").title;
    assert_eq!(title, "Scenarios");
    for name in [
        "add 2",
        "add 3",
        "restart button",
        "Counting",
        "Names",
        "Two clicks",
    ] {
        let shown = app
            .world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == name);
        assert!(shown, "the window lists {name}");
    }
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, finished);
    app.update();
    app.update();
    let marks: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    assert!(marks.iter().any(|text| text == "PASS"), "{marks:?}");
    assert!(
        marks.iter().any(|text| text == "PASS `Count.0` is 2"),
        "the live list shows each check with its mark: {marks:?}"
    );
}

#[test]
fn real_clicks_on_the_scenarios_windows_buttons_work_during_playback() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    app.update();
    app.update();
    let second = scenarios_window(&mut app);
    let pause = center_of_button_with(&mut app, "Pause");
    real_move(&mut app, second, pause);
    app.update();
    app.update();
    real_click(&mut app, second);
    app.update();
    assert!(
        !app.world().resource::<GalleryState>().is_playing(),
        "the Pause button was clicked with the real mouse"
    );
    assert!(
        !app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left),
        "and the app saw no mouse button"
    );
}

fn catalogue_scroll(app: &mut App) -> f32 {
    app.world_mut()
        .query::<&ScrollPosition>()
        .iter(app.world())
        .map(|position| position.0.y)
        .fold(0.0, f32::max)
}

fn real_wheel_down(app: &mut App, window: Entity) {
    let turn = MouseWheel {
        unit: MouseScrollUnit::Line,
        x: 0.0,
        y: -1.0,
        phase: TouchPhase::Moved,
        window,
    };
    app.world_mut().write_message(WindowEvent::from(turn));
    app.world_mut().write_message(turn);
    app.update();
}

#[test]
fn the_wheel_scrolls_the_catalogue_before_any_scenario_is_selected() {
    let many = (0..40).map(|index| {
        GalleryEntry::new(Scenario::new(format!("scenario {index}")).setup(spawn_app))
    });
    let mut app =
        app_with(GalleryPlugin::new(Gallery::new().group("Many", many)).with_reset(reset_app));
    app.update();
    assert!(
        !app.world().resource::<GalleryState>().input_is_scripted(),
        "nothing is selected yet"
    );
    let second = scenarios_window(&mut app);
    real_wheel_down(&mut app, second);
    app.update();
    assert!(
        catalogue_scroll(&mut app) > 0.0,
        "the list moved down with the wheel"
    );
}

#[test]
fn closing_the_scenarios_window_ends_the_app() {
    let mut app = gallery_app();
    assert!(app.should_exit().is_none(), "running until a window closes");
    let second = scenarios_window(&mut app);
    app.world_mut().despawn(second);
    app.update();
    assert_eq!(app.should_exit(), Some(AppExit::Success));
}

#[test]
fn closing_the_app_window_ends_the_app() {
    let mut app = gallery_app();
    let first = primary(&mut app);
    app.world_mut().despawn(first);
    app.update();
    assert_eq!(app.should_exit(), Some(AppExit::Success));
}

#[test]
fn space_and_arrow_keys_in_the_scenarios_window_drive_the_gallery_but_never_reach_the_app() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    let second = scenarios_window(&mut app);
    real_key(&mut app, second, KeyCode::Space);
    app.update();
    assert!(
        !app.world().resource::<GalleryState>().is_playing(),
        "Space pauses"
    );
    assert!(
        !app.world()
            .resource::<ButtonInput<KeyCode>>()
            .pressed(KeyCode::Space)
    );
    let held = frames(app.world());
    real_key(&mut app, second, KeyCode::ArrowRight);
    app.update();
    assert_eq!(frames(app.world()), held + 1, "Right steps a frame");
    real_key(&mut app, second, KeyCode::Space);
    app.update();
    assert!(
        app.world().resource::<GalleryState>().is_playing(),
        "Space plays"
    );

    let first = primary(&mut app);
    real_key(&mut app, first, KeyCode::Space);
    app.update();
    assert!(app.world().resource::<GalleryState>().is_playing());
}

#[test]
fn export_writes_the_selected_scenario_as_ron_that_loads_again() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("gallery-export-test");
    drop(std::fs::remove_dir_all(&dir));
    let mut app = app_with(
        GalleryPlugin::new(gallery())
            .with_reset(reset_app)
            .with_export_dir(&dir),
    );
    ask(&mut app, GalleryAction::Export);
    assert!(
        app.world()
            .resource::<GalleryState>()
            .status()
            .contains("Select"),
        "nothing to export before a pick"
    );
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::Export);
    let path = dir.join("add_2.ron");
    let text = std::fs::read_to_string(&path).expect("the file was written");
    let registry = Registry::default();
    let loaded = Scenario::from_ron_with(&text, &registry).expect("the file loads again");
    assert_eq!(loaded.name(), "add 2");
    assert_eq!(loaded.script(), adds(2).script(), "{text}");
    assert!(
        app.world()
            .resource::<GalleryState>()
            .status()
            .contains("add_2.ron"),
        "the status says where it went"
    );
}

fn count_presses(mut reader: MessageReader<MouseButtonInput>, mut seen: ResMut<SeenPresses>) {
    seen.0 += u32::try_from(reader.read().count()).unwrap_or(u32::MAX);
}

#[test]
fn a_real_click_reaches_the_app_once_and_is_not_replayed_every_update() {
    let mut app = gallery_app();
    app.init_resource::<SeenPresses>()
        .add_systems(Update, count_presses);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::TakeOver);
    app.update();
    let window = primary(&mut app);
    let add = center_of_button_with(&mut app, "Add");
    real_move(&mut app, window, add);
    app.update();
    real_click(&mut app, window);
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(
        app.world().resource::<SeenPresses>().0,
        2,
        "one press and one release, each seen once"
    );
}

fn recording_app(dir: &std::path::Path) -> App {
    app_with(
        GalleryPlugin::new(gallery())
            .with_reset(reset_app)
            .with_export_dir(dir),
    )
}

fn fresh_dir(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    drop(std::fs::remove_dir_all(&dir));
    dir
}

#[test]
fn a_session_recorded_in_the_gallery_plays_back_to_the_same_end_state() {
    let dir = fresh_dir("gallery-record");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::Record);
    {
        let state = app.world().resource::<GalleryState>();
        assert!(state.is_recording());
        assert!(state.is_taken_over(), "the script lets go of the window");
    }
    app.update();
    app.update();

    let window = primary(&mut app);
    let add = center_of_button_with(&mut app, "Add");
    for step in 1..=8_u8 {
        let t = f32::from(step) / 8.0;
        real_move(&mut app, window, Vec2::new(20.0, 20.0).lerp(add, t));
        app.update();
    }
    for _ in 0..3 {
        real_click(&mut app, window);
        for _ in 0..10 {
            app.update();
        }
    }
    assert_eq!(count(app.world()), 3, "the real clicks reached the app");

    let second = scenarios_window(&mut app);
    let restart = center_of_button_with(&mut app, "Step frame");
    real_move(&mut app, second, restart);
    app.update();
    app.update();
    real_click(&mut app, second);
    app.update();
    assert_eq!(
        app.world().resource::<Resets>().0,
        1,
        "nothing resets the app while recording"
    );
    assert!(
        app.world()
            .resource::<GalleryState>()
            .status()
            .contains("Stop recording first")
    );

    ask(&mut app, GalleryAction::StopRecording);
    let status = app.world().resource::<GalleryState>().status().to_owned();
    assert!(status.starts_with("Saved"), "{status}");
    assert!(!app.world().resource::<GalleryState>().is_recording());

    let path = dir.join("recording.ron");
    let text = std::fs::read_to_string(&path).expect("the file was written");
    let script = Script::from_ron(&text).expect("it reads back");
    let Some(Setup::App(setup)) = &script.setup else {
        panic!("the app's setup was captured: {text}");
    };
    assert!(
        setup
            .ron()
            .is_ok_and(|ron| ron.starts_with("Counted(count:")),
        "{text}"
    );
    assert_eq!(script.window_size, Some((640, 480)));
    let clicks = script.steps.iter().filter(|s| **s == Step::click()).count();
    assert_eq!(clicks, 3, "{text}");
    assert!(
        script.steps.iter().any(|step| matches!(
            step,
            Step::Glide { target, .. } | Step::MoveTo(target)
                if *target == Target::role(WidgetRole::Button, "Add")
        )),
        "{text}"
    );
    assert!(
        !text.contains("Step frame"),
        "nothing of the gallery's window is in the script: {text}"
    );
    assert!(
        script
            .expect
            .contains(&Check::resource::<Count>(".0").eq(3_u32)),
        "{text}"
    );

    let registry = Registry::default();
    let scenario = Scenario::from_script(script, &registry).expect("the file loads");
    let mut played = scenario.headless_app();
    played.insert_resource(Resets::default());
    let report = scenario.run_in(&mut played);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(played.world().resource::<Count>().0, 3);
}

fn count_suggestion(state: &GalleryState) -> Option<usize> {
    state
        .suggestions()?
        .entries()
        .position(|(check, _)| matches!(check, Check::Resource { path, .. } if path == "Count.0"))
}

#[test]
fn stopping_a_recording_lists_the_suggested_checks_and_a_click_unticks_one_in_the_file() {
    let dir = fresh_dir("gallery-record-checklist");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::Record);
    app.update();
    let window = primary(&mut app);
    let add = center_of_button_with(&mut app, "Add");
    real_move(&mut app, window, add);
    app.update();
    app.update();
    real_click(&mut app, window);
    for _ in 0..5 {
        app.update();
    }
    ask(&mut app, GalleryAction::StopRecording);
    app.update();

    let state = app.world().resource::<GalleryState>();
    let suggestions = state.suggestions().expect("a checklist");
    assert!(!suggestions.is_empty());
    assert!(
        suggestions.entries().all(|(_, ticked)| ticked),
        "all start ticked"
    );
    let index = count_suggestion(state).expect("the count's change is suggested");
    let (check, _) = suggestions.entries().nth(index).expect("listed");
    let row = format!("[x] {check}");
    let path = suggestions.session().path.clone();
    let read = |path: &std::path::Path| {
        Script::from_ron(&std::fs::read_to_string(path).expect("written")).expect("reads back")
    };
    assert_eq!(read(&path).expect.len(), suggestions.len());

    let second = scenarios_window(&mut app);
    let at = center_of_button_with(&mut app, &row);
    real_move(&mut app, second, at);
    app.update();
    app.update();
    real_click(&mut app, second);
    app.update();
    let state = app.world().resource::<GalleryState>();
    let suggestions = state.suggestions().expect("still listed");
    assert!(!suggestions.is_ticked(index), "the click unticked it");
    assert!(state.status().starts_with("Saved"), "{}", state.status());
    let script = read(&path);
    assert_eq!(script.expect, suggestions.ticked());
    assert!(
        !script
            .expect
            .iter()
            .any(|check| matches!(check, Check::Resource { path, .. } if path == "Count.0")),
        "{:?}",
        script.expect
    );

    ask(&mut app, GalleryAction::ToggleSuggestion(index));
    assert_eq!(
        read(&path).expect.len(),
        suggestions_len(&app),
        "ticked again"
    );
    ask(&mut app, GalleryAction::Select(0));
    assert!(
        app.world()
            .resource::<GalleryState>()
            .suggestions()
            .is_none(),
        "the checklist goes once something else is picked"
    );
}

#[test]
fn a_checkpoint_while_recording_in_the_gallery_gets_its_own_checklist_and_a_click_unticks_it() {
    let dir = fresh_dir("gallery-record-checkpoint");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::Record);
    assert!(
        app.world()
            .resource::<GalleryState>()
            .status()
            .contains("F8 takes a checkpoint"),
        "the status says how to take one"
    );
    app.update();
    let window = primary(&mut app);
    let add = center_of_button_with(&mut app, "Add");
    real_move(&mut app, window, add);
    app.update();
    app.update();
    real_click(&mut app, window);
    for _ in 0..5 {
        app.update();
    }
    let start = count(app.world());

    real_key(&mut app, window, KeyCode::F8);
    app.update();
    {
        let world = app.world_mut();
        let mut flash = world.query_filtered::<&Visibility, With<OverlayCheckpointFlash>>();
        let shown = flash.single(world).expect("the overlay's flash");
        assert_ne!(*shown, Visibility::Hidden, "the overlay flashes");
    }
    assert!(
        !app.world()
            .resource::<ButtonInput<KeyCode>>()
            .pressed(KeyCode::F8),
        "the app never sees the checkpoint key"
    );
    real_click(&mut app, window);
    for _ in 0..5 {
        app.update();
    }
    ask(&mut app, GalleryAction::StopRecording);
    app.update();

    let state = app.world().resource::<GalleryState>();
    let suggestions = state.suggestions().expect("checklists");
    assert_eq!(suggestions.checkpoints(), 1);
    let at_checkpoint = Check::resource::<Count>(".0").eq(start);
    let index = suggestions
        .checkpoint_entries(0)
        .position(|(check, _)| *check == at_checkpoint)
        .expect("the count at the checkpoint is suggested there");
    assert!(
        suggestions
            .ticked()
            .contains(&Check::resource::<Count>(".0").eq(start + 1)),
        "the end's list is compared with the checkpoint"
    );
    let path = suggestions.session().path.clone();
    let read = |path: &std::path::Path| {
        Script::from_ron(&std::fs::read_to_string(path).expect("written")).expect("reads back")
    };
    let check_step = Step::check(at_checkpoint.clone());
    assert!(read(&path).steps.contains(&check_step));

    let second = scenarios_window(&mut app);
    let row = center_of_button_with(&mut app, &format!("[x] {at_checkpoint}"));
    real_move(&mut app, second, row);
    app.update();
    app.update();
    real_click(&mut app, second);
    app.update();
    let state = app.world().resource::<GalleryState>();
    let suggestions = state.suggestions().expect("still listed");
    assert!(
        !suggestions.is_checkpoint_ticked(0, index),
        "the click unticked it"
    );
    assert!(state.status().starts_with("Saved"), "{}", state.status());
    let script = read(&path);
    assert!(!script.steps.contains(&check_step), "{:#?}", script.steps);
    assert_eq!(script.expect, suggestions.ticked(), "the end's list stays");

    ask(
        &mut app,
        GalleryAction::ToggleCheckpointSuggestion {
            checkpoint: 0,
            index,
        },
    );
    assert!(read(&path).steps.contains(&check_step), "ticked again");
}

#[test]
fn the_wheel_scrolls_long_checklists_while_the_pointer_is_over_them() {
    let dir = fresh_dir("gallery-record-scroll");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Record);
    for _ in 0..16 {
        bevy_stagecraft::session::checkpoint(app.world_mut()).expect("taken");
        app.update();
    }
    ask(&mut app, GalleryAction::StopRecording);
    app.update();
    app.update();

    let label = {
        let world = app.world_mut();
        world
            .query::<(Entity, &Text)>()
            .iter(world)
            .find(|(_, text)| text.0 == "Checkpoint 1: nothing changed")
            .expect("a line per checkpoint")
            .0
    };
    let panel = app
        .world()
        .get::<ChildOf>(label)
        .expect("in the details panel")
        .parent();
    let at = center_of_button_with(&mut app, "Checkpoint 2: nothing changed");
    let second = scenarios_window(&mut app);
    real_move(&mut app, second, at);
    app.update();
    app.update();
    real_wheel_down(&mut app, second);
    app.update();
    let scrolled = |app: &App, entity: Entity| {
        app.world()
            .get::<ScrollPosition>(entity)
            .map_or(0.0, |position| position.0.y)
    };
    assert!(scrolled(&app, panel) > 0.0, "the checklists moved");
    let others = {
        let world = app.world_mut();
        world
            .query::<(Entity, &ScrollPosition)>()
            .iter(world)
            .filter(|(entity, _)| *entity != panel)
            .map(|(_, position)| position.0.y)
            .fold(0.0, f32::max)
    };
    assert!(others <= 0.0, "the catalogue stayed put");
}

fn suggestions_len(app: &App) -> usize {
    app.world()
        .resource::<GalleryState>()
        .suggestions()
        .map_or(0, bevy_stagecraft::Suggestions::len)
}

#[test]
fn the_gallerys_buttons_are_never_named_as_targets_in_a_recording() {
    let dir = fresh_dir("gallery-record-tooling");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Record);
    app.update();
    app.update();
    let window = primary(&mut app);
    real_move(&mut app, window, Vec2::new(30.0, 30.0));
    app.update();
    real_click(&mut app, window);
    ask(&mut app, GalleryAction::StopRecording);
    let text = std::fs::read_to_string(dir.join("recording.ron")).expect("written");
    assert!(!text.contains("Text("), "{text}");
}

#[test]
fn recording_can_be_started_and_stopped_without_the_buttons_and_reports_where_it_went() {
    let dir = fresh_dir("gallery-record-twice");
    let mut app = recording_app(&dir);
    for round in 1..=2 {
        ask(&mut app, GalleryAction::Record);
        ask(&mut app, GalleryAction::StopRecording);
        let status = app.world().resource::<GalleryState>().status().to_owned();
        let name = if round == 1 {
            "recording.ron".to_owned()
        } else {
            "recording-2.ron".to_owned()
        };
        assert!(status.contains(&name), "{status}");
    }
}

#[test]
fn a_recording_that_cannot_be_written_is_saved_by_retry_save() {
    let dir = fresh_dir("gallery-record-retry");
    let mut app = recording_app(&dir);
    let retry_shown = |app: &mut App| {
        let button = button_entity(app, "Retry save");
        app.world().get::<Node>(button).expect("a button").display != Display::None
    };
    app.update();
    assert!(!retry_shown(&mut app), "nothing to retry yet");

    ask(&mut app, GalleryAction::Record);
    drop(std::fs::remove_dir_all(&dir));
    std::fs::write(&dir, "in the way").expect("a file where the directory was");
    ask(&mut app, GalleryAction::StopRecording);
    ask(&mut app, GalleryAction::RetrySave);
    app.update();
    let unsaved = app.world().resource::<SessionRecorder>().unsaved();
    assert_eq!(unsaved.len(), 1);
    let path = unsaved.first().expect("kept").path.clone();
    let state = app.world().resource::<GalleryState>();
    assert!(state.suggestions().is_none());
    assert!(state.status().contains("Retry save"), "{}", state.status());
    assert!(retry_shown(&mut app));

    std::fs::remove_file(&dir).expect("out of the way");
    let second = scenarios_window(&mut app);
    let retry = center_of_button_with(&mut app, "Retry save");
    real_move(&mut app, second, retry);
    app.update();
    app.update();
    real_click(&mut app, second);
    app.update();
    assert_eq!(app.world().resource::<SessionRecorder>().unsaved(), []);
    let state = app.world().resource::<GalleryState>();
    assert!(state.suggestions().is_some(), "the checklist appears");
    assert!(state.status().starts_with("Saved"), "{}", state.status());
    assert!(path.exists());
    assert!(!retry_shown(&mut app));
}

#[test]
fn a_failing_capture_leaves_the_gallery_as_it_was() {
    let dir = fresh_dir("gallery-record-fails");
    let mut app = recording_app(&dir);
    app.insert_resource(CaptureFails);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::Record);
    let state = app.world().resource::<GalleryState>();
    assert!(!state.is_recording());
    assert!(state.is_playing(), "the script carries on");
    assert!(state.status().contains("no way to save this app"));
}

#[test]
fn new_from_the_current_state_records_what_is_on_screen_and_keeps_it() {
    let dir = fresh_dir("gallery-new-current");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(1));
    run_until(&mut app, 200, finished);
    assert_eq!(count(app.world()), 3);
    let resets = app.world().resource::<Resets>().0;

    ask(&mut app, GalleryAction::NewFromCurrent);
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_recording());
    assert!(state.is_taken_over(), "the script lets go of the window");
    assert_eq!(app.world().resource::<Resets>().0, resets, "no reset");
    assert_eq!(count(app.world()), 3, "the state is kept");

    ask(&mut app, GalleryAction::StopRecording);
    let text = std::fs::read_to_string(dir.join("recording.ron")).expect("written");
    let script = Script::from_ron(&text).expect("it reads back");
    let Some(Setup::App(setup)) = &script.setup else {
        panic!("the app's setup was captured: {text}");
    };
    assert!(
        setup
            .ron()
            .is_ok_and(|ron| ron.replace(' ', "").starts_with("Counted(count:3")),
        "{text}"
    );
}

#[test]
fn new_from_an_empty_world_resets_the_app_drops_the_selection_and_records_from_nothing() {
    let dir = fresh_dir("gallery-new-empty");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(1));
    run_until(&mut app, 200, finished);
    let resets = app.world().resource::<Resets>().0;

    ask(&mut app, GalleryAction::NewEmpty);
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_recording());
    assert_eq!(state.selected(), None, "no scenario is selected");
    assert_eq!(state.phase(), GalleryPhase::Idle);
    assert_eq!(app.world().resource::<Resets>().0, resets + 1);
    assert_eq!(count(app.world()), 0, "the app's state was put back");
    let left = app
        .world_mut()
        .query_filtered::<Entity, With<AppRoot>>()
        .iter(app.world())
        .count();
    assert_eq!(left, 0, "nothing of the old scenario is left");
    assert!(shows(
        &mut app,
        "Pick a scenario to see its checks and steps"
    ));
    let left_over: Vec<String> = texts(&mut app)
        .into_iter()
        .filter(|text| text.contains("Glide to"))
        .collect();
    assert!(
        left_over.is_empty(),
        "the old steps are gone: {left_over:?}"
    );
    assert!(
        !app.world().resource::<GalleryState>().input_is_scripted(),
        "the real mouse and keyboard have the app window"
    );

    ask(&mut app, GalleryAction::StopRecording);
    let text = std::fs::read_to_string(dir.join("recording.ron")).expect("written");
    let script = Script::from_ron(&text).expect("it reads back");
    let Some(Setup::App(setup)) = &script.setup else {
        panic!("the app's setup was captured: {text}");
    };
    assert!(
        setup.ron().is_ok_and(|ron| ron
            .replace(' ', "")
            .starts_with("Counted(count:0,form:false")),
        "{text}"
    );
}

#[test]
fn new_is_refused_while_recording_and_its_buttons_ask_for_it() {
    let dir = fresh_dir("gallery-new-refused");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::NewEmpty);
    let resets = app.world().resource::<Resets>().0;
    ask(&mut app, GalleryAction::NewEmpty);
    ask(&mut app, GalleryAction::NewFromCurrent);
    assert_eq!(
        app.world().resource::<Resets>().0,
        resets,
        "no second reset"
    );
    assert!(
        app.world()
            .resource::<GalleryState>()
            .status()
            .contains("Stop recording first")
    );
    ask(&mut app, GalleryAction::StopRecording);

    let second = scenarios_window(&mut app);
    let button = center_of_button_with(&mut app, "New: empty world");
    real_move(&mut app, second, button);
    app.update();
    app.update();
    real_click(&mut app, second);
    app.update();
    assert!(app.world().resource::<GalleryState>().is_recording());
}

#[derive(Resource, Default)]
struct SeenOvers(u32);

fn count_overs(
    over: On<PointerOver>,
    roots: Query<(), With<AppRoot>>,
    mut seen: ResMut<SeenOvers>,
) {
    if roots.contains(over.event_target()) {
        seen.0 += 1;
    }
}

fn button_entity(app: &mut App, text: &str) -> Entity {
    let world = app.world_mut();
    let label = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .find(|(_, shown)| shown.0 == text)
        .expect("a node shows the text")
        .0;
    world.get::<ChildOf>(label).expect("a button").parent()
}

fn pick_button(app: &mut App, text: &str) {
    ask(app, GalleryAction::TogglePick);
    assert!(
        app.world().resource::<GalleryState>().is_picking(),
        "pick mode is on"
    );
    let window = primary(app);
    let at = center_of_button_with(app, text);
    real_move(app, window, at);
    app.update();
    app.update();
    real_click(app, window);
    app.update();
}

#[test]
fn picking_a_disabled_button_while_recording_offers_disabled_and_the_recording_plays_back() {
    let dir = fresh_dir("gallery-pick-record");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(FORM));
    run_until(&mut app, 100, |world| frames(world) >= 2);
    ask(&mut app, GalleryAction::Record);
    app.update();

    pick_button(&mut app, "Save");
    let save = button_entity(&mut app, "Save");
    let highlight = app.world().resource::<PickHighlight>().clone();
    assert_eq!(
        highlight.hovered,
        Some(save),
        "the outline is on the button"
    );
    assert_eq!(highlight.selected, Some(save));
    assert_eq!(highlight.tag, "Role(role: Button, label: \"Save\")");
    let save_target = Target::role(WidgetRole::Button, "Save");
    let wanted = Check::disabled(save_target.clone());
    {
        let state = app.world().resource::<GalleryState>();
        let picked = state.picked().expect("the click picked the button");
        assert_eq!(picked.target(), Some(&save_target));
        assert!(picked.checks().contains(&wanted), "{:?}", picked.checks());
    }
    let outlines = {
        let world = app.world_mut();
        world
            .query_filtered::<&Pickable, With<OverlayPickOutline>>()
            .iter(world)
            .copied()
            .collect::<Vec<_>>()
    };
    assert_eq!(outlines.len(), 2);
    assert!(
        outlines
            .iter()
            .all(|pickable| *pickable == Pickable::IGNORE)
    );

    let second = scenarios_window(&mut app);
    let spelled = ron::to_string(&wanted).expect("the check is written as RON");
    let row = center_of_button_with(&mut app, &format!("[+] {spelled}"));
    real_move(&mut app, second, row);
    app.update();
    app.update();
    real_click(&mut app, second);
    app.update();
    let status = app.world().resource::<GalleryState>().status().to_owned();
    assert!(status.starts_with("Added"), "{status}");
    ask(&mut app, GalleryAction::TogglePick);
    ask(&mut app, GalleryAction::StopRecording);

    let path = dir.join("recording.ron");
    let text = std::fs::read_to_string(&path).expect("the file was written");
    assert!(text.contains("Check(Disabled(Role("), "{text}");
    let script = Script::from_ron(&text).expect("it reads back");
    assert!(script.steps.contains(&Step::check(wanted)), "{text}");
    assert!(
        !script.steps.iter().any(|step| *step == Step::click()),
        "the pick click is not part of the recording: {text}"
    );
    let scenario = Scenario::from_script(script, &Registry::default()).expect("the file loads");
    let mut played = scenario.headless_app();
    played.insert_resource(Resets::default());
    let report = scenario.run_in(&mut played);
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn picking_does_not_change_the_apps_state() {
    let dir = fresh_dir("gallery-pick-unchanged");
    let mut app = recording_app(&dir);
    app.init_resource::<SeenPresses>()
        .init_resource::<SeenOvers>()
        .add_systems(Update, count_presses)
        .add_observer(count_overs);
    ask(&mut app, GalleryAction::Select(FORM));
    run_until(&mut app, 100, |world| frames(world) >= 2);
    ask(&mut app, GalleryAction::Record);
    app.update();
    let before = bevy_stagecraft::WorldSnapshot::take(app.world(), &NoiseFilter::default());

    pick_button(&mut app, "Add");
    for _ in 0..5 {
        app.update();
    }
    assert!(
        app.world().resource::<GalleryState>().picked().is_some(),
        "the click picked the button"
    );
    assert_eq!(count(app.world()), 0, "the click did not reach the app");
    assert_eq!(app.world().resource::<SeenPresses>().0, 0);
    assert_eq!(
        app.world().resource::<SeenOvers>().0,
        0,
        "the pointer never went over the app's nodes"
    );
    assert_eq!(
        app.world().resource::<SeenCursor>().0,
        None,
        "the app saw no cursor in its window"
    );
    let after = bevy_stagecraft::WorldSnapshot::take(app.world(), &NoiseFilter::default());
    assert_eq!(before, after);

    let window = primary(&mut app);
    real_key(&mut app, window, KeyCode::Escape);
    app.update();
    assert!(!app.world().resource::<GalleryState>().is_picking());
    assert!(
        !app.world()
            .resource::<ButtonInput<KeyCode>>()
            .pressed(KeyCode::Escape),
        "nor did it see the key"
    );
    app.update();
    assert_eq!(
        app.world().resource::<PickHighlight>(),
        &PickHighlight::default()
    );
    let add = center_of_button_with(&mut app, "Add");
    real_move(&mut app, window, add);
    app.update();
    app.update();
    real_click(&mut app, window);
    app.update();
    assert_eq!(count(app.world()), 1, "clicks reach the app again");
    ask(&mut app, GalleryAction::StopRecording);
}

#[test]
fn a_check_picked_while_paused_is_added_to_the_scenarios_expect_and_runs_at_its_end() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::ToggleLoop);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);

    pick_button(&mut app, "Add");
    assert!(
        !app.world().resource::<GalleryState>().is_playing(),
        "pick mode pauses the script"
    );
    let wanted = !Check::disabled(Target::role(WidgetRole::Button, "Add"));
    let index = app
        .world()
        .resource::<GalleryState>()
        .picked()
        .expect("picked")
        .checks()
        .iter()
        .position(|check| *check == wanted)
        .expect("an enabled button offers that it is not disabled");
    ask(&mut app, GalleryAction::AddPickedCheck(index));
    let expects = app
        .world()
        .resource::<Gallery>()
        .get(0)
        .expect("the entry")
        .scenario
        .expects();
    assert!(expects.contains(&wanted), "{expects:?}");
    assert!(
        app.world()
            .resource::<GalleryState>()
            .status()
            .contains("expect"),
        "the status says where it went"
    );

    ask(&mut app, GalleryAction::TogglePlay);
    assert!(!app.world().resource::<GalleryState>().is_picking());
    run_until(&mut app, 400, finished);
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{:?}", report.failures());
    assert!(
        report
            .checks
            .iter()
            .any(|check| check.name == wanted.to_string()),
        "the picked check ran at the end: {:?}",
        report.checks
    );
}

#[test]
fn pick_mode_needs_a_recording_or_a_selected_scenario() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::TogglePick);
    let state = app.world().resource::<GalleryState>();
    assert!(!state.is_picking());
    assert!(
        state.status().contains("Select a scenario"),
        "{}",
        state.status()
    );
}

#[test]
fn a_scenario_whose_setup_fails_says_so_and_plays_no_step() {
    let lost = Scenario::new("lost save")
        .app_setup(GallerySetup::Lost)
        .window_size(640, 480)
        .steps([Step::wait(2), Step::check(Check::shows("Add"))]);
    let mut app =
        app_with(GalleryPlugin::new(Gallery::new().group("Broken", [lost])).with_reset(reset_app));
    ask(&mut app, GalleryAction::Select(0));
    let status = app.world().resource::<GalleryState>().status().to_owned();
    assert_eq!(
        status,
        "Setup failed: the setup `Lost` failed: the save is gone"
    );
    run_until(&mut app, 100, |world| {
        world.resource::<ScenarioReport>().finished
    });
    let report = app.world().resource::<ScenarioReport>();
    assert!(!report.passed());
    assert!(report.setup_failure.is_some(), "{report:?}");
    assert!(report.checks.is_empty(), "no step played: {report:?}");
}

fn never_satisfied() -> Scenario {
    Scenario::new("never satisfied")
        .setup(spawn_app)
        .window_size(640, 480)
        .expect_check(Check::resource::<Count>(".0").eq(99_u32))
}

fn exit_asked(app: &App) -> Option<AppExit> {
    app.world()
        .resource::<Messages<AppExit>>()
        .iter_current_update_messages()
        .next()
        .cloned()
}

fn run_all(scenarios: impl IntoIterator<Item = Scenario>) -> (App, AppExit) {
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", scenarios))
            .with_reset(reset_app)
            .with_run_all(),
    );
    for _ in 0..2_000 {
        if let Some(exit) = exit_asked(&app) {
            return (app, exit);
        }
        app.update();
    }
    panic!("the run never ended");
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

fn jumped_to(app: &mut App, step: usize) {
    ask(app, GalleryAction::Select(0));
    ask(app, GalleryAction::JumpTo(step));
    run_until(app, 500, |world| {
        let state = world.resource::<GalleryState>();
        state.jumping_to().is_none() && !state.is_playing()
    });
}

#[test]
fn jumping_to_a_step_lands_on_the_frame_a_straight_run_reaches_before_it() {
    let scenario = adds(2);
    let mut headless = scenario.headless_app();
    headless
        .init_resource::<Count>()
        .world_mut()
        .spawn(Camera2d);
    let (report, trace) = scenario.run_in_traced(&mut headless, NoiseFilter::default());
    assert!(report.passed(), "{report:?}");
    for step in [1, 3, 5] {
        let mut app = gallery_app();
        jumped_to(&mut app, step);
        let point = trace.before(step).expect("a point before the step");
        assert_eq!(frames(app.world()), point.frame, "step {step}");
        let held = app.world().resource::<GalleryState>().status().to_owned();
        assert!(
            held.contains(&format!("Paused before step {}", step + 1)),
            "{held}"
        );
    }
}

#[test]
fn jumping_to_a_step_leaves_the_app_as_the_steps_before_it_made_it() {
    let mut app = gallery_app();
    jumped_to(&mut app, 3);
    assert_eq!(
        count(app.world()),
        1,
        "the first click happened, not the second"
    );
    for _ in 0..30 {
        app.update();
    }
    assert_eq!(count(app.world()), 1);
}

#[test]
fn playing_on_after_a_jump_finishes_the_scenario_from_there() {
    let mut app = gallery_app();
    jumped_to(&mut app, 3);
    ask(&mut app, GalleryAction::TogglePlay);
    run_until(&mut app, 500, finished);
    assert_eq!(count(app.world()), 2);
    assert!(app.world().resource::<ScenarioReport>().passed());
}

#[test]
fn jumping_from_the_middle_of_a_run_restarts_it_first() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 500, finished);
    assert_eq!(count(app.world()), 2);
    ask(&mut app, GalleryAction::JumpTo(1));
    run_until(&mut app, 500, |world| {
        world.resource::<GalleryState>().jumping_to().is_none()
    });
    assert_eq!(
        count(app.world()),
        0,
        "the app was put back before the jump"
    );
}

#[test]
fn a_jump_is_refused_while_recording() {
    let dir = fresh_dir("gallery-jump-recording");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::Record);
    ask(&mut app, GalleryAction::JumpTo(1));
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_recording(), "the recording went on");
    assert_eq!(state.jumping_to(), None);
}

#[test]
fn picking_during_a_jump_pauses_it() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::JumpTo(5));
    run_until(&mut app, 100, |world| frames(world) >= 6);
    ask(&mut app, GalleryAction::TogglePick);
    let held = frames(app.world());
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(frames(app.world()), held);
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.jumping_to(), None);
    assert!(state.is_picking());
}

#[test]
fn recording_during_a_jump_drops_the_jump() {
    let dir = fresh_dir("gallery-record-during-jump");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::JumpTo(3));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::Record);
    assert_eq!(app.world().resource::<GalleryState>().jumping_to(), None);
    ask(&mut app, GalleryAction::StopRecording);
    ask(&mut app, GalleryAction::Resume);
    run_until(&mut app, 500, finished);
}

#[test]
fn a_refused_restart_keeps_the_suggested_checks() {
    let dir = fresh_dir("gallery-refused-restart");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::NewEmpty);
    ask(&mut app, GalleryAction::StopRecording);
    assert!(
        app.world()
            .resource::<GalleryState>()
            .suggestions()
            .is_some()
    );
    ask(&mut app, GalleryAction::Restart);
    assert!(
        app.world()
            .resource::<GalleryState>()
            .suggestions()
            .is_some(),
        "nothing is selected to restart"
    );
}

/// The text entity and the button around it of the `number`th step, from 1.
fn step_row(app: &mut App, number: usize) -> (Entity, Entity) {
    let wanted = format!(" {number}. ");
    let world = app.world_mut();
    let line = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .find(|(_, shown)| shown.0.contains(&wanted))
        .expect("a step row")
        .0;
    (line, world.get::<ChildOf>(line).expect("a button").parent())
}

fn text_of(app: &App, entity: Entity) -> String {
    app.world()
        .get::<Text>(entity)
        .expect("still there")
        .0
        .clone()
}

/// A step's outcome is set as it starts, so this is the boundary after the glide.
fn second_step_started(world: &World) -> bool {
    world
        .resource::<ScenarioReport>()
        .steps
        .get(1)
        .is_some_and(|step| step.outcome.is_pass())
}

#[test]
fn a_step_row_keeps_its_entity_while_the_script_plays() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    app.update();
    let row = step_row(&mut app, 2);
    let before = text_of(&app, row.0);
    let start = frames(app.world());
    run_until(&mut app, 100, second_step_started);
    app.update();
    assert!(
        frames(app.world()) > start + 3,
        "several frames were played"
    );
    assert_eq!(step_row(&mut app, 2), row);
    assert_ne!(text_of(&app, row.0), before, "its mark changed in place");
}

#[test]
fn a_real_click_on_a_step_row_jumps_to_it_across_a_step_boundary_during_playback() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 2);
    let second = scenarios_window(&mut app);
    let (line, _) = step_row(&mut app, 4);
    let words = text_of(&app, line);
    let row = center_of_button_with(&mut app, &words);
    real_move(&mut app, second, row);
    app.update();
    app.update();
    assert!(!second_step_started(app.world()), "pressed during step 1");
    real_button(&mut app, second, ButtonState::Pressed);
    run_until(&mut app, 100, second_step_started);
    app.update();
    assert!(app.world().resource::<GalleryState>().is_playing());
    real_button(&mut app, second, ButtonState::Released);
    run_until(&mut app, 500, |world| {
        let state = world.resource::<GalleryState>();
        state.jumping_to().is_none() && !state.is_playing()
    });
    let status = app.world().resource::<GalleryState>().status().to_owned();
    assert!(status.contains("Paused before step 4"), "{status}");
}

#[test]
fn a_click_held_across_the_end_of_a_run_jumps_because_the_row_survives() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 2);
    let second = scenarios_window(&mut app);
    let row = step_row(&mut app, 4);
    let words = text_of(&app, row.0);
    let center = center_of_button_with(&mut app, &words);
    real_move(&mut app, second, center);
    app.update();
    app.update();
    real_button(&mut app, second, ButtonState::Pressed);
    assert!(!finished(app.world()), "pressed during the run");
    run_until(&mut app, 500, finished);
    app.update();
    app.update();
    assert_eq!(step_row(&mut app, 4), row);
    real_button(&mut app, second, ButtonState::Released);
    run_until(&mut app, 500, |world| {
        let state = world.resource::<GalleryState>();
        state.jumping_to().is_none() && !state.is_playing()
    });
    let status = app.world().resource::<GalleryState>().status().to_owned();
    assert!(status.contains("Paused before step 4"), "{status}");
}

/// The text and color of each check line for `check`, leaving out its step row.
fn check_lines_shown(app: &mut App, check: &str) -> Vec<(Entity, String, Color)> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Text, &TextColor)>()
        .iter(world)
        .filter(|(_, text, _)| text.0.ends_with(check) && !text.0.contains("Check:"))
        .map(|(entity, text, color)| (entity, text.0.clone(), color.0))
        .collect()
}

#[test]
fn the_check_lines_change_mark_and_color_in_place_as_the_run_reaches_them() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    app.update();
    let check = Check::resource::<Count>(".0").eq(2_u32).to_string();
    let before = check_lines_shown(&mut app, &check);
    assert_eq!(before.len(), 2, "the step check and the expect: {before:?}");
    run_until(&mut app, 500, finished);
    app.update();
    assert!(app.world().resource::<ScenarioReport>().passed());
    for (line, words, color) in before {
        assert_ne!(text_of(&app, line), words, "the mark changed");
        let now = app.world().get::<TextColor>(line).expect("still there").0;
        assert_ne!(now, color, "and so did the color");
    }
}

fn texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect()
}

fn shows(app: &mut App, wanted: &str) -> bool {
    texts(app).iter().any(|text| text == wanted)
}

fn on_the_trace_tab(app: &mut App) {
    ask(app, GalleryAction::Select(0));
    ask(app, GalleryAction::ShowTab(GalleryTab::Trace));
}

#[test]
fn the_trace_tab_says_there_is_nothing_to_trace_before_a_scenario_is_picked() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::ShowTab(GalleryTab::Trace));
    assert!(shows(&mut app, "Pick a scenario to trace it"));
}

#[test]
fn the_trace_tab_follows_the_step_the_script_is_at_while_it_plays() {
    let mut app = gallery_app();
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ShowTraceWorld(TraceWorld::Before));
    assert!(app.world().resource::<GalleryState>().is_following_trace());
    run_until(&mut app, 500, |world| frames(world) >= 14);
    ask(&mut app, GalleryAction::TogglePlay);
    app.update();
    let player = app.world().resource::<ScenarioPlayer>();
    let step = player
        .steps_started()
        .checked_sub(1)
        .expect("a step has started");
    assert!(step >= 1, "the script is past its first step");
    let frame = player
        .trace()
        .and_then(|trace| trace.before(step))
        .expect("the step has a point before it")
        .frame;
    assert!(
        shows(&mut app, &format!("UI before the step (frame {frame})")),
        "{:?}",
        texts(&mut app)
    );
}

#[test]
fn the_trace_tab_shows_the_first_failing_step_once_the_run_is_over() {
    let failing = Scenario::new("fails in the middle")
        .setup(spawn_app)
        .window_size(640, 480)
        .steps([
            Step::wait(2),
            Step::check(Check::resource::<Count>(".0").eq(99_u32)),
            Step::wait(2),
        ]);
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", [failing]))
            .with_reset(reset_app)
            .with_loop_pause(2),
    );
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 500, finished);
    app.update();
    let report = app.world().resource::<ScenarioReport>();
    let why = report
        .steps
        .iter()
        .find_map(|record| match &record.outcome {
            Outcome::Fail(why) => Some(why.clone()),
            Outcome::Pass | Outcome::Skipped => None,
        })
        .expect("a step failed");
    let all = texts(&mut app);
    assert!(all.iter().any(|text| text == &why), "{all:?}");
    assert!(
        all.iter().any(|text| text.starts_with("FAIL 2.")),
        "the failing step is titled with its mark: {all:?}"
    );
}

#[test]
fn the_trace_tab_lists_what_the_step_looked_at_captured() {
    let capturing = Scenario::new("captures a value")
        .setup(spawn_app)
        .window_size(640, 480)
        .steps([
            Step::wait(2),
            Step::capture("clicks", Measure::resource::<Count>(".0")),
            Step::wait(2),
        ]);
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", [capturing]))
            .with_reset(reset_app)
            .with_loop_pause(2),
    );
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 500, finished);
    app.update();
    ask(&mut app, GalleryAction::InspectStep(1));
    let all = texts(&mut app);
    assert!(
        all.iter()
            .any(|text| text.starts_with("captured \"clicks\" = 0 (")),
        "{all:?}"
    );
}

#[test]
fn a_jump_keeps_the_trace_and_looks_at_the_step_jumped_to() {
    let mut app = gallery_app();
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 500, finished);
    assert!(app.world().resource::<GalleryState>().trace().is_some());
    ask(&mut app, GalleryAction::JumpTo(3));
    run_until(&mut app, 500, |world| {
        let state = world.resource::<GalleryState>();
        state.jumping_to().is_none() && !state.is_playing()
    });
    let state = app.world().resource::<GalleryState>();
    assert!(state.trace().is_some(), "the trace of the run is kept");
    assert_eq!(state.trace_step(), Some(3));
    assert!(!state.is_following_trace());
    assert_eq!(state.trace_world(), TraceWorld::Before);
}

#[test]
fn the_trace_tab_redraws_when_the_step_or_the_world_looked_at_changes() {
    let mut app = gallery_app();
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 500, finished);
    app.update();
    ask(&mut app, GalleryAction::InspectStep(1));
    ask(&mut app, GalleryAction::ShowTraceWorld(TraceWorld::After));
    let after = app
        .world()
        .resource::<GalleryState>()
        .trace()
        .and_then(|trace| trace.after(1))
        .expect("the step finished")
        .frame;
    assert!(shows(
        &mut app,
        &format!("UI after the step (frame {after})")
    ));
    ask(&mut app, GalleryAction::ShowTraceWorld(TraceWorld::Before));
    let before = app
        .world()
        .resource::<GalleryState>()
        .trace()
        .and_then(|trace| trace.before(1))
        .expect("the step has a point before it")
        .frame;
    assert!(shows(
        &mut app,
        &format!("UI before the step (frame {before})")
    ));
    assert!(!shows(
        &mut app,
        &format!("UI after the step (frame {after})")
    ));
}

#[test]
fn the_tabs_swap_the_step_list_between_playing_up_to_a_step_and_looking_at_one() {
    let mut app = gallery_app();
    on_the_trace_tab(&mut app);
    run_until(&mut app, 500, |world| frames(world) >= 14);
    ask(&mut app, GalleryAction::TogglePlay);
    app.update();
    assert!(shows(&mut app, "Steps (click to look at one)"));
    ask(&mut app, GalleryAction::ShowTab(GalleryTab::Scenario));
    assert!(shows(&mut app, "Steps (click to play up to one and pause)"));
    assert!(!shows(&mut app, "Steps (click to look at one)"));
    ask(&mut app, GalleryAction::ShowTab(GalleryTab::Trace));
    assert!(shows(&mut app, "Steps (click to look at one)"));
}

#[test]
fn selecting_another_entry_forgets_the_trace() {
    let mut app = gallery_app();
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 500, finished);
    assert!(app.world().resource::<GalleryState>().trace().is_some());
    ask(&mut app, GalleryAction::Select(1));
    assert!(app.world().resource::<GalleryState>().trace().is_none());
}

#[test]
fn running_everything_traces_nothing() {
    let (app, _) = run_all([adds(2)]);
    assert!(app.world().resource::<GalleryState>().trace().is_none());
    assert!(app.world().resource::<ScenarioPlayer>().trace().is_none());
}

fn lists_change(app: &mut App, prefix: &str) -> bool {
    texts(app).iter().any(|text| text.starts_with(prefix))
}

fn hidden_count(app: &mut App) -> Option<usize> {
    texts(app).iter().find_map(|text| {
        text.strip_prefix("Hidden by the filter (")?
            .strip_suffix(')')?
            .parse()
            .ok()
    })
}

fn at_the_step_that_counted(app: &mut App) -> usize {
    on_the_trace_tab(app);
    ask(app, GalleryAction::ToggleLoop);
    run_until(app, 500, finished);
    app.update();
    // The last one: the first also resets the glide's mouse motion, which `ToggleType(0)` would hit.
    let step = (0..8)
        .rev()
        .find(|step| {
            ask(app, GalleryAction::InspectStep(*step));
            lists_change(app, "resource Count.0")
        })
        .expect("a step changed the count");
    ask(app, GalleryAction::InspectStep(step));
    step
}

#[test]
fn the_trace_tab_lists_the_apps_changes_under_the_apps_filter_and_everything_on_request() {
    let mut app = gallery_app();
    let step = at_the_step_that_counted(&mut app);
    assert!(
        !lists_change(&mut app, "resource Time<Virtual>."),
        "the app's filter leaves Bevy's time out: {:?}",
        texts(&mut app)
    );
    assert!(hidden_count(&mut app).is_some_and(|hidden| hidden > 0));
    ask(&mut app, GalleryAction::UseNoise(NoisePreset::Everything));
    assert!(lists_change(&mut app, "resource Count.0"));
    assert!(
        lists_change(&mut app, "resource Time<Virtual>."),
        "everything lists Bevy's time: {:?}",
        texts(&mut app)
    );
    assert_eq!(hidden_count(&mut app), None);
    assert!(finished(app.world()));
    ask(&mut app, GalleryAction::UseNoise(NoisePreset::App));
    ask(&mut app, GalleryAction::InspectStep(step));
    assert!(!lists_change(&mut app, "resource Time<Virtual>."));
}

#[test]
fn hiding_a_type_in_the_trace_tab_moves_its_changes_to_the_hidden_list_and_showing_brings_them_back()
 {
    let mut app = gallery_app();
    at_the_step_that_counted(&mut app);
    let hidden = hidden_count(&mut app).unwrap_or(0);
    ask(&mut app, GalleryAction::ToggleType(0));
    assert!(!lists_change(&mut app, "resource Count.0"));
    assert_eq!(hidden_count(&mut app), Some(hidden + 1));
    assert_eq!(
        app.world().resource::<GalleryState>().noise_preset(),
        None,
        "the filter is the app's with an edit"
    );
    assert!(
        lists_change(&mut app, "As code: NoiseFilter::default().ignore("),
        "{:?}",
        texts(&mut app)
    );
    ask(&mut app, GalleryAction::ToggleHiddenChanges);
    assert!(lists_change(&mut app, "resource Count.0"));
    assert!(shows(&mut app, "Show"));
    ask(&mut app, GalleryAction::ToggleType(0));
    ask(&mut app, GalleryAction::ToggleHiddenChanges);
    assert!(lists_change(&mut app, "resource Count.0"));
    assert_eq!(hidden_count(&mut app), Some(hidden));
}

#[test]
fn the_trace_tabs_filter_survives_selecting_another_scenario() {
    let mut app = gallery_app();
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::UseNoise(NoisePreset::Everything));
    ask(&mut app, GalleryAction::Select(1));
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.noise_preset(), Some(NoisePreset::Everything));
    assert_eq!(state.noise(), &NoiseFilter::nothing());
}

#[test]
fn the_trace_tab_shows_the_filter_in_force_as_code() {
    let mut app = gallery_app();
    at_the_step_that_counted(&mut app);
    assert!(lists_change(&mut app, "As code: NoiseFilter::default()"));
    ask(&mut app, GalleryAction::UseNoise(NoisePreset::Everything));
    assert!(lists_change(&mut app, "As code: NoiseFilter::nothing()"));
}

#[test]
fn a_filter_change_is_accepted_while_recording() {
    let dir = fresh_dir("gallery-noise-recording");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::Record);
    ask(&mut app, GalleryAction::UseNoise(NoisePreset::Everything));
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_recording());
    assert_eq!(state.noise_preset(), Some(NoisePreset::Everything));
}

#[test]
fn a_type_a_keep_pattern_of_the_app_matches_cannot_be_hidden() {
    let hooks = SessionHooks::default().noise_filter(NoiseFilter::default().keep("Count"));
    let mut app = app_with(
        GalleryPlugin::new(gallery())
            .with_reset(reset_app)
            .with_session_hooks(hooks)
            .with_loop_pause(2),
    );
    at_the_step_that_counted(&mut app);
    ask(&mut app, GalleryAction::ToggleType(0));
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.status(), "Kept by a keep pattern of the app");
    assert_eq!(state.noise_preset(), Some(NoisePreset::App));
}

fn default_and_large() -> [Variant; 2] {
    [
        Variant::default(),
        Variant::new("large").window_size(800, 600),
    ]
}

fn variant_app(scenarios: impl IntoIterator<Item = Scenario>, variants: [Variant; 2]) -> App {
    app_with(
        GalleryPlugin::new(Gallery::new().group("All", scenarios).variants(variants))
            .with_reset(reset_app)
            .with_loop_pause(2),
    )
}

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
    for _ in 0..4_000 {
        if exit_asked(&app).is_some() {
            break;
        }
        app.update();
    }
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
    for _ in 0..2_000 {
        if exit_asked(&app).is_some() {
            break;
        }
        app.update();
    }
    let report = app.world().resource::<GalleryRunReport>();
    let failed: Vec<_> = report.failed().collect();
    assert_eq!(failed.len(), 1, "{}", report.summary());
    let outcome = failed.first().expect("one failure");
    assert_eq!(outcome.name, "fixed [large]");
    assert!(
        outcome.failures.iter().any(|line| line.contains("step 0")),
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
    for _ in 0..4_000 {
        if exit_asked(&app).is_some() {
            break;
        }
        app.update();
    }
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

fn run_everything(gallery: Gallery) -> GalleryRunReport {
    let mut app = app_with(
        GalleryPlugin::new(gallery)
            .with_reset(reset_app)
            .with_run_all(),
    );
    for _ in 0..4_000 {
        if exit_asked(&app).is_some() {
            break;
        }
        app.update();
    }
    app.world().resource::<GalleryRunReport>().clone()
}

#[test]
fn a_skipped_or_fixme_scenario_is_not_played_and_says_why() {
    let mut app = variant_app([adds(2).skip("flaky")], default_and_large());
    ask(&mut app, GalleryAction::Select(0));
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.result(0), Some(ScenarioResult::Skipped));
    assert!(!state.is_playing(), "the player never starts");
    assert!(state.status().contains("skip: flaky"), "{}", state.status());
    assert_eq!(count(app.world()), 0, "the app was not played");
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
fn the_tag_filter_limits_a_run_to_the_entries_carrying_the_tag() {
    let gallery = Gallery::new().group(
        "All",
        [adds(2).tags(["bridge"]), adds(3).tags(["slow"]), adds(4)],
    );
    assert_eq!(gallery.tags(), ["bridge", "slow"]);
    let mut app = app_with(
        GalleryPlugin::new(gallery)
            .with_reset(reset_app)
            .with_tag("bridge")
            .with_run_all(),
    );
    for _ in 0..4_000 {
        if exit_asked(&app).is_some() {
            break;
        }
        app.update();
    }
    let report = app.world().resource::<GalleryRunReport>();
    let skipped: Vec<_> = report
        .outcomes
        .iter()
        .filter(|o| o.skipped())
        .map(|o| o.name.as_str())
        .collect();
    assert_eq!(skipped, ["add 3", "add 4"], "{}", report.summary());
}

/// The exit and the status line of a run-all that is expected to end by itself.
fn run_to_exit(plugin: GalleryPlugin) -> (AppExit, String) {
    let mut app = app_with(plugin.with_reset(reset_app).with_run_all());
    for _ in 0..2_000 {
        if let Some(exit) = exit_asked(&app) {
            let status = app.world().resource::<GalleryState>().status().to_owned();
            return (exit, status);
        }
        app.update();
    }
    panic!("the run never ended");
}

#[test]
fn running_an_empty_gallery_exits_with_an_error() {
    let (exit, status) = run_to_exit(GalleryPlugin::new(Gallery::new()));
    assert_eq!(exit, AppExit::error());
    assert_eq!(status, "The gallery has no scenarios to run");
}

fn missing_directory() -> Gallery {
    let dir = std::env::temp_dir().join(format!("rin-gallery-missing-{}", std::process::id()));
    Gallery::new().directory("Missing", dir, &Registry::default())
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
fn a_filter_and_a_tag_with_nothing_in_common_fail_the_run() {
    let gallery = Gallery::new().group("All", [adds(2).tags(["bridge"]), adds(3)]);
    let (exit, status) = run_to_exit(
        GalleryPlugin::new(gallery)
            .with_tag("bridge")
            .with_filter("add 3"),
    );
    assert_eq!(exit, AppExit::error());
    assert_eq!(
        status,
        "No scenario matches the filter \"add 3\" and the tag \"bridge\""
    );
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
fn closing_the_scenarios_window_during_a_run_fails_it() {
    let mut app = running_all_app();
    let second = scenarios_window(&mut app);
    app.world_mut().despawn(second);
    app.update();
    assert_eq!(app.should_exit(), Some(AppExit::error()));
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

fn type_text(app: &mut App, window: Entity, text: &str) {
    for character in text.chars() {
        let input = KeyboardInput {
            key_code: KeyCode::KeyA,
            logical_key: Key::Character(character.to_string().into()),
            state: ButtonState::Pressed,
            text: Some(character.to_string().into()),
            repeat: false,
            window,
        };
        app.world_mut()
            .write_message(WindowEvent::from(input.clone()));
        app.world_mut().write_message(input);
        app.update();
    }
}

fn text_shown(app: &mut App, name: &str) -> bool {
    let world = app.world_mut();
    let mut texts = world.query::<(Entity, &Text)>();
    let found = texts.iter(world).find(|(_, text)| text.0 == name);
    let Some((label, _)) = found else {
        return false;
    };
    world
        .get::<Node>(label)
        .is_some_and(|node| node.display != Display::None)
}

fn entry_shown(app: &mut App, name: &str) -> bool {
    let world = app.world_mut();
    let mut texts = world.query::<(Entity, &Text)>();
    let label = texts
        .iter(world)
        .find(|(_, text)| text.0 == name)
        .expect("the catalogue lists the entry")
        .0;
    let head = world.get::<ChildOf>(label).expect("a head").parent();
    let item = world.get::<ChildOf>(head).expect("an entry").parent();
    world
        .get::<Node>(item)
        .is_some_and(|node| node.display != Display::None)
}

#[test]
fn an_entry_matches_every_word_of_the_filter_in_its_name_or_description() {
    let entry = GalleryEntry::new(adds(2)).described("Two clicks");
    assert!(entry.matches("Group", ""));
    assert!(entry.matches("Group", "ADD"));
    assert!(entry.matches("Group", "two"));
    assert!(entry.matches("Group", "add  clicks"));
    assert!(!entry.matches("Group", "add three"));
}

#[test]
fn typing_in_the_filter_field_hides_the_entries_and_groups_that_do_not_match() {
    let mut app = gallery_app();
    let second = scenarios_window(&mut app);
    app.update();
    app.update();
    let field = center_of_button_with(&mut app, "Filter scenarios by name, description or group");
    real_move(&mut app, second, field);
    app.update();
    app.update();
    real_click(&mut app, second);
    app.update();
    assert!(app.world().resource::<GalleryState>().is_filter_focused());

    type_text(&mut app, second, "two");
    app.update();
    assert_eq!(app.world().resource::<GalleryState>().filter(), "two");
    assert!(entry_shown(&mut app, "add 2"), "its description matches");
    assert!(!entry_shown(&mut app, "add 3"));
    assert!(!entry_shown(&mut app, "restart button"));
    assert!(text_shown(&mut app, "Counting"));
    assert!(!text_shown(&mut app, "Names"));
    assert!(!text_shown(&mut app, "Forms"));

    real_key(&mut app, second, KeyCode::Backspace);
    real_key(&mut app, second, KeyCode::Backspace);
    real_key(&mut app, second, KeyCode::Backspace);
    app.update();
    assert_eq!(app.world().resource::<GalleryState>().filter(), "");
    assert!(entry_shown(&mut app, "restart button"));
    assert!(text_shown(&mut app, "Names"));
}

#[test]
fn keys_go_to_the_filter_field_while_it_has_focus_and_the_shortcuts_return_after() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    let second = scenarios_window(&mut app);
    ask(&mut app, GalleryAction::FocusFilter);
    type_text(&mut app, second, "a b");
    real_key(&mut app, second, KeyCode::Space);
    app.update();
    assert!(
        app.world().resource::<GalleryState>().is_playing(),
        "Space did not pause"
    );
    real_key(&mut app, second, KeyCode::Escape);
    app.update();
    let state = app.world().resource::<GalleryState>();
    assert!(!state.is_filter_focused());
    assert_eq!(state.filter(), "a b");
    real_key(&mut app, second, KeyCode::Space);
    app.update();
    assert!(
        !app.world().resource::<GalleryState>().is_playing(),
        "Space pauses again"
    );
}

#[test]
fn a_click_elsewhere_in_the_scenarios_window_takes_the_focus_from_the_filter_field() {
    let mut app = gallery_app();
    let second = scenarios_window(&mut app);
    app.update();
    app.update();
    ask(&mut app, GalleryAction::FocusFilter);
    let pause = center_of_button_with(&mut app, "Play");
    real_move(&mut app, second, pause);
    app.update();
    app.update();
    real_click(&mut app, second);
    app.update();
    assert!(!app.world().resource::<GalleryState>().is_filter_focused());
}

#[test]
fn choosing_a_tag_in_the_gallery_filters_the_catalogue_and_none_clears_it() {
    let mut app = variant_app([adds(2).tags(["bridge"]), adds(3)], default_and_large());
    ask(&mut app, GalleryAction::SelectTag(Some("bridge".into())));
    assert_eq!(app.world().resource::<GalleryState>().tag(), Some("bridge"));
    assert!(entry_shown(&mut app, "add 2"));
    assert!(!entry_shown(&mut app, "add 3"));
    ask(&mut app, GalleryAction::SelectTag(None));
    assert_eq!(app.world().resource::<GalleryState>().tag(), None);
    assert!(entry_shown(&mut app, "add 2"));
    assert!(entry_shown(&mut app, "add 3"));
}

fn write_tagged(dir: &std::path::Path, name: &str, tags: &[&str]) {
    let ron = Scenario::new(name)
        .tags(tags.iter().copied())
        .steps([Step::wait(2)])
        .to_ron()
        .expect("a scenario exports");
    std::fs::write(dir.join(format!("{name}.ron")), ron).expect("written");
}

fn any_text_starts_with(app: &mut App, start: &str) -> bool {
    let world = app.world_mut();
    let mut texts = world.query::<&Text>();
    texts.iter(world).any(|text| text.0.starts_with(start))
}

fn click_button(app: &mut App, label: &str) {
    let second = scenarios_window(app);
    settle(app);
    let at = center_of_button_with(app, label);
    real_move(app, second, at);
    app.update();
    app.update();
    real_click(app, second);
    app.update();
    app.update();
}

#[test]
fn a_reload_that_adds_an_earlier_tag_keeps_the_filter_and_gives_the_tag_a_button() {
    let dir = scenario_dir("tag-added");
    write_tagged(&dir, "plain", &[]);
    write_tagged(&dir, "sluggish", &["slow"]);
    let mut app = watching_app(&dir);
    ask(&mut app, GalleryAction::SelectTag(Some("slow".into())));

    write_tagged(&dir, "zebra", &["alpha"]);
    let_the_gallery_look(&mut app);
    app.update();
    assert_eq!(app.world().resource::<GalleryState>().tag(), Some("slow"));
    assert!(entry_shown(&mut app, "sluggish"));
    assert!(!entry_shown(&mut app, "zebra"));
    assert!(!entry_shown(&mut app, "plain"));

    click_button(&mut app, "alpha");
    assert_eq!(app.world().resource::<GalleryState>().tag(), Some("alpha"));
    assert!(entry_shown(&mut app, "zebra"));
    assert!(!entry_shown(&mut app, "sluggish"));
}

#[test]
fn a_reload_that_removes_the_chosen_tag_says_so_and_shows_every_entry() {
    let notice = "No scenario is tagged #slow, showing all.";
    let dir = scenario_dir("tag-removed");
    write_tagged(&dir, "plain", &[]);
    write_tagged(&dir, "sluggish", &["slow"]);
    let mut app = watching_app(&dir);
    ask(&mut app, GalleryAction::Select(1));
    ask(&mut app, GalleryAction::SelectTag(Some("slow".into())));
    assert!(!any_text_starts_with(&mut app, notice));

    // The selected file restarts on reload, which must not lose the notice.
    write_tagged(&dir, "sluggish", &[]);
    let_the_gallery_look(&mut app);
    settle(&mut app);
    assert!(any_text_starts_with(&mut app, notice));
    assert!(entry_shown(&mut app, "plain"));
    assert!(entry_shown(&mut app, "sluggish"));

    write_tagged(&dir, "sluggish", &["slow"]);
    let_the_gallery_look(&mut app);
    settle(&mut app);
    assert!(!any_text_starts_with(&mut app, notice));
    assert!(!entry_shown(&mut app, "plain"), "the tag applies again");

    write_tagged(&dir, "sluggish", &[]);
    let_the_gallery_look(&mut app);
    click_button(&mut app, "all");
    assert_eq!(app.world().resource::<GalleryState>().tag(), None);
    assert!(!any_text_starts_with(&mut app, notice));
}

#[test]
fn save_as_setup_while_recording_writes_the_apps_own_setup() {
    let dir = fresh_dir("gallery-save-own");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Record);
    ask(&mut app, GalleryAction::SaveAsSetup);
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_recording(), "saving does not stop the recording");
    assert!(state.status().contains("Saved setup"), "{}", state.status());
    assert!(state.status().contains("Counted"), "{}", state.status());
    let scenes = std::fs::read_dir(&dir).map_or(0, |files| {
        files
            .filter_map(Result::ok)
            .filter(|file| file.file_name().to_string_lossy().ends_with(".scene.ron"))
            .count()
    });
    assert_eq!(scenes, 0, "the app's capture wrote its own format");
}

#[test]
fn save_as_setup_writes_the_world_for_an_app_without_a_save_format() {
    let dir = fresh_dir("gallery-save-scene");
    let mut app = recording_app(&dir);
    app.world_mut().insert_resource(CaptureNothing);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::TakeOver);
    assert!(app.world().resource::<GalleryState>().can_save_as_setup());
    let count = app.world().resource::<Count>().0;
    ask(&mut app, GalleryAction::SaveAsSetup);
    let path = dir.join("add_2.scene.ron");
    let text = std::fs::read_to_string(&path).expect("the world was written");
    assert!(text.contains("Count"), "{text}");
    assert!(
        !text.contains("Button") && !text.contains("Node"),
        "the app's UI is not saved: {text}"
    );
    let status = app.world().resource::<GalleryState>().status().to_owned();
    assert!(status.contains("add_2.scene.ron"), "{status}");
    assert!(status.contains("Scene("), "{status}");

    ask(&mut app, GalleryAction::SaveAsSetup);
    assert!(dir.join("add_2-2.scene.ron").exists());

    app.world_mut().resource_mut::<Count>().0 = 99;
    let scenario = Scenario::new("from the save")
        .scene_setup("add_2.scene.ron")
        .with_base_dir(&dir);
    scenario.run_setup(app.world_mut()).expect("loads");
    assert_eq!(app.world().resource::<Count>().0, count);
}

#[test]
fn save_as_setup_does_nothing_while_a_script_plays() {
    let dir = fresh_dir("gallery-save-playing");
    let mut app = recording_app(&dir);
    app.world_mut().insert_resource(CaptureNothing);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    assert!(!finished(app.world()), "the script is still playing");
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_script_playing());
    assert!(!state.can_save_as_setup());

    ask(&mut app, GalleryAction::SaveAsSetup);
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_playing(), "the request does not pause the script");
    assert!(
        !state.status().contains("Saved setup"),
        "{}",
        state.status()
    );
    assert!(
        state.status().contains("Pause the script"),
        "{}",
        state.status()
    );
    assert!(!dir.exists(), "nothing was written");

    ask(&mut app, GalleryAction::TogglePlay);
    let state = app.world().resource::<GalleryState>();
    assert!(!state.is_script_playing());
    assert!(state.can_save_as_setup());
    ask(&mut app, GalleryAction::SaveAsSetup);
    assert!(dir.join("add_2.scene.ron").exists());

    ask(&mut app, GalleryAction::TogglePlay);
    run_until(&mut app, 400, finished);
    run_until(&mut app, 10, |world| {
        world.resource::<GalleryState>().is_finished()
    });
    assert!(app.world().resource::<GalleryState>().can_save_as_setup());
}

#[test]
fn save_as_setup_says_why_it_failed() {
    let dir = fresh_dir("gallery-save-fails");
    let mut app = recording_app(&dir);
    app.world_mut().insert_resource(CaptureFails);
    ask(&mut app, GalleryAction::SaveAsSetup);
    let status = app.world().resource::<GalleryState>().status().to_owned();
    assert!(status.contains("Save as setup failed"), "{status}");
    assert!(status.contains("no way to save this app"), "{status}");
}

fn long_scenario() -> Scenario {
    let steps: Vec<Step> = (0..40).map(|_| Step::wait(1)).collect();
    Scenario::new("long").setup(spawn_app).steps(steps)
}

fn gallery_of(entries: u32) -> Gallery {
    let mut all = vec![GalleryEntry::new(long_scenario())];
    all.extend((1..entries).map(|at| GalleryEntry::new(adds(at))));
    Gallery::new().group("All", all)
}

fn panel_heights(app: &mut App) -> (f32, f32) {
    let world = app.world_mut();
    let mut lists: Vec<(f32, f32)> = world
        .query::<(&Node, &ComputedNode, &UiGlobalTransform)>()
        .iter(world)
        .filter(|(style, ..)| style.overflow.y == OverflowAxis::Scroll)
        .map(|(_, node, transform)| {
            (
                transform.affine().translation.y,
                node.size().y * node.inverse_scale_factor(),
            )
        })
        .collect();
    lists.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(lists.len(), 2, "the catalogue and the details panel");
    (lists[0].1, lists[1].1)
}

fn settle(app: &mut App) {
    for _ in 0..6 {
        app.update();
    }
}

#[test]
fn a_long_catalogue_and_a_long_list_of_steps_share_the_window_half_and_half() {
    let mut app = app_with(GalleryPlugin::new(gallery_of(60)).with_reset(reset_app));
    ask(&mut app, GalleryAction::Select(0));
    settle(&mut app);
    let (catalogue, details) = panel_heights(&mut app);
    assert!(
        catalogue > 100.0 && details > 100.0,
        "{catalogue} {details}"
    );
    assert!(
        (catalogue - details).abs() < 2.0,
        "{catalogue} vs {details}"
    );
}

#[test]
fn a_long_catalogue_leaves_a_selected_scenarios_details_a_fifth_at_least() {
    let mut app = app_with(GalleryPlugin::new(gallery_of(60)).with_reset(reset_app));
    settle(&mut app);
    let (catalogue, details) = panel_heights(&mut app);
    let share = details / (catalogue + details);
    assert!((share - 0.2).abs() < 0.01, "the details panel had {share}");
}

#[test]
fn a_short_catalogue_gives_the_rest_to_a_long_list_of_steps() {
    let mut app = app_with(GalleryPlugin::new(gallery_of(2)).with_reset(reset_app));
    ask(&mut app, GalleryAction::Select(0));
    settle(&mut app);
    let (catalogue, details) = panel_heights(&mut app);
    assert!(details > catalogue * 1.5, "{catalogue} vs {details}");
    let share = catalogue / (catalogue + details);
    assert!(share >= 0.19, "the catalogue had {share}");
}

fn scenario_file(count: u32) -> String {
    Scenario::new("from a file")
        .steps([Step::wait(2)])
        .expect_check(Check::resource::<Count>(".0").eq(count))
        .to_ron()
        .expect("a scenario exports")
}

fn scenario_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rin-gallery-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).expect("a temp directory");
    dir
}

fn watching_app(dir: &std::path::Path) -> App {
    app_with(
        GalleryPlugin::new(Gallery::new().directory("Files", dir, &Registry::default()))
            .with_reset(reset_app)
            .with_loop_pause(2),
    )
}

fn let_the_gallery_look(app: &mut App) {
    for _ in 0..bevy_stagecraft::gallery::WATCH_INTERVAL {
        app.update();
    }
}

#[test]
fn saving_a_scenario_file_shows_its_new_result_without_restarting_the_gallery() {
    let dir = scenario_dir("edit");
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    let mut app = watching_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, |world| {
        world.resource::<GalleryState>().result(0) == Some(ScenarioResult::Passed)
    });
    std::fs::write(dir.join("a.ron"), scenario_file(15)).expect("written");
    let_the_gallery_look(&mut app);
    run_until(&mut app, 400, |world| {
        world.resource::<GalleryState>().result(0) == Some(ScenarioResult::Failed)
    });
    assert!(
        app.world()
            .resource::<Gallery>()
            .get(0)
            .is_some_and(|entry| entry.error().is_none())
    );
}

#[test]
fn a_file_with_a_syntax_error_shows_the_error_and_keeps_the_previous_version() {
    let dir = scenario_dir("broken");
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    let mut app = watching_app(&dir);
    std::fs::write(dir.join("a.ron"), "(this is not a scenario").expect("written");
    let_the_gallery_look(&mut app);
    let gallery = app.world().resource::<Gallery>();
    let entry = gallery.get(0).expect("the entry stays");
    assert!(
        entry.error().is_some(),
        "the error is kept for the catalogue"
    );
    assert!(!entry.is_unloaded(), "the previous version is still there");
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, |world| {
        world.resource::<GalleryState>().result(0) == Some(ScenarioResult::Passed)
    });
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    let_the_gallery_look(&mut app);
    assert!(
        app.world()
            .resource::<Gallery>()
            .get(0)
            .is_some_and(|entry| entry.error().is_none())
    );
}

#[test]
fn a_file_that_never_loaded_has_an_entry_that_cannot_be_played() {
    let dir = scenario_dir("never");
    std::fs::write(dir.join("a.ron"), "nonsense").expect("written");
    let mut app = watching_app(&dir);
    let entry = app.world().resource::<Gallery>().get(0).cloned();
    assert!(entry.is_some_and(|entry| entry.is_unloaded() && entry.error().is_some()));
    ask(&mut app, GalleryAction::Select(0));
    assert_eq!(app.world().resource::<GalleryState>().selected(), None);
}

#[test]
fn selecting_a_file_that_does_not_load_keeps_the_trace() {
    let dir = scenario_dir("refused-selection");
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    std::fs::write(dir.join("b.ron"), "nonsense").expect("written");
    let mut app = watching_app(&dir);
    ask(&mut app, GalleryAction::ToggleLoop);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 500, finished);
    assert!(app.world().resource::<GalleryState>().trace().is_some());
    ask(&mut app, GalleryAction::Select(1));
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.selected(), Some(0));
    assert!(state.trace().is_some());
}

#[test]
fn a_new_scenario_file_is_added_to_the_catalogue_and_the_selection_keeps_its_entry() {
    let dir = scenario_dir("added");
    std::fs::write(dir.join("b.ron"), scenario_file(0)).expect("written");
    let mut app = watching_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    let_the_gallery_look(&mut app);
    assert_eq!(app.world().resource::<Gallery>().len(), 2);
    assert_eq!(app.world().resource::<GalleryState>().selected(), Some(0));
}

#[test]
fn the_catalogue_entry_of_a_file_that_does_not_load_shows_why() {
    let dir = scenario_dir("shown");
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    let mut app = watching_app(&dir);
    std::fs::write(dir.join("a.ron"), "(this is not a scenario").expect("written");
    let_the_gallery_look(&mut app);
    app.update();
    app.update();
    let shown = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| {
            text.0
                .starts_with("Does not load, the previous version stays")
        });
    assert!(shown);
}

#[test]
fn a_directory_that_cannot_be_read_keeps_the_entries_and_recovers_on_a_later_scan() {
    let dir = scenario_dir("unreadable");
    let away = dir.with_extension("away");
    drop(std::fs::remove_dir_all(&away));
    std::fs::write(dir.join("a.ron"), scenario_file(0)).expect("written");
    std::fs::write(dir.join("b.ron"), scenario_file(0)).expect("written");
    let mut app = watching_app(&dir);
    std::fs::rename(&dir, &away).expect("moved");
    let_the_gallery_look(&mut app);
    let gallery = app.world().resource::<Gallery>();
    assert_eq!(gallery.len(), 2, "no entry is dropped");
    for at in 0..2 {
        let entry = gallery.get(at).expect("the entry stays");
        assert!(!entry.is_unloaded(), "the last version is kept");
        assert!(
            entry
                .error()
                .is_some_and(|error| error.starts_with("The directory could not be read")),
            "the failed scan is named: {:?}",
            entry.error()
        );
    }
    std::fs::rename(&away, &dir).expect("moved back");
    let_the_gallery_look(&mut app);
    let gallery = app.world().resource::<Gallery>();
    assert_eq!(gallery.len(), 2);
    assert!((0..2).all(|at| gallery.get(at).is_some_and(|entry| entry.error().is_none())));
}

#[test]
fn a_file_moved_away_and_back_unchanged_is_loaded_again_and_its_error_clears() {
    let dir = scenario_dir("restored");
    let away = dir.join("elsewhere");
    drop(std::fs::remove_dir_all(&away));
    let file = dir.join("a.ron");
    std::fs::write(&file, scenario_file(0)).expect("written");
    let mut app = watching_app(&dir);
    assert!(
        app.world()
            .resource::<Gallery>()
            .get(0)
            .is_some_and(|entry| entry.error().is_none())
    );
    // Renaming keeps the modification time and length, so the restored
    // file's stamp is the one of the last good read.
    std::fs::rename(&file, &away).expect("moved away");
    let_the_gallery_look(&mut app);
    let gallery = app.world().resource::<Gallery>();
    assert_eq!(
        gallery.get(0).and_then(|entry| entry.error()),
        Some("The file is gone")
    );
    std::fs::rename(&away, &file).expect("moved back");
    let_the_gallery_look(&mut app);
    let gallery = app.world().resource::<Gallery>();
    assert_eq!(gallery.len(), 1);
    assert!(
        gallery.get(0).is_some_and(|entry| entry.error().is_none()),
        "the error clears: {:?}",
        gallery.get(0).and_then(|entry| entry.error())
    );
}

fn touch_gallery_app() -> App {
    let scenario = Scenario::new("touch")
        .setup(spawn_app)
        .steps([
            Step::touch_down(Target::text("Add")),
            Step::wait(30),
            Step::touch_up(),
            Step::wait(2),
            Step::touch_tap(Target::text("Add")),
        ])
        .expect_check(Check::resource::<Count>(".0").eq(2_u32));
    app_with(
        GalleryPlugin::new(Gallery::new().group("Touch", [scenario]))
            .with_reset(reset_app)
            .with_loop_pause(2),
    )
}

fn fingers_drawn(app: &mut App) -> usize {
    let world = app.world_mut();
    world.query::<&OverlayFinger>().iter(world).count()
}

#[test]
fn a_touch_scenario_plays_in_the_gallery_and_real_touch_to_the_app_is_removed() {
    let mut app = touch_gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| {
        world.resource::<Touches>().iter().count() == 1
    });
    app.update();
    assert_eq!(fingers_drawn(&mut app), 1, "the finger is drawn while down");
    assert!(
        !app.world()
            .resource::<PointerInputSettings>()
            .is_touch_enabled,
        "Bevy's own touch picking is off while the script plays"
    );
    let window = primary(&mut app);
    app.world_mut().write_message(TouchInput {
        phase: TouchPhase::Started,
        position: Vec2::new(500.0, 500.0),
        window,
        force: None,
        id: 7,
    });
    app.update();
    assert_eq!(
        app.world().resource::<Touches>().iter().count(),
        1,
        "only the script's finger is down"
    );
    run_until(&mut app, 400, finished);
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(count(app.world()), 2, "the tap was an activation too");
}

#[test]
fn taking_over_cancels_a_finger_the_script_holds_and_hands_touch_back() {
    let mut app = touch_gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| {
        world.resource::<Touches>().iter().count() == 1
    });
    ask(&mut app, GalleryAction::TakeOver);
    app.update();
    app.update();
    assert_eq!(app.world().resource::<Touches>().iter().count(), 0);
    assert_eq!(fingers_drawn(&mut app), 0);
    assert!(
        app.world()
            .resource::<PointerInputSettings>()
            .is_touch_enabled
    );
    let marks = {
        let world = app.world_mut();
        world.query::<&OverlayTouchMark>().iter(world).count()
    };
    assert!(marks <= 2, "{marks}");
}

fn filtered(filter: &str) -> GalleryPlugin {
    GalleryPlugin::new(gallery())
        .with_reset(reset_app)
        .with_loop_pause(2)
        .with_filter(filter)
}

fn listed(app: &mut App, name: &str) -> bool {
    let world = app.world_mut();
    let mut texts = world.query::<(Entity, &Text)>();
    let found: Vec<Entity> = texts
        .iter(world)
        .filter(|(_, text)| text.0 == name)
        .map(|(entity, _)| entity)
        .collect();
    assert!(!found.is_empty(), "no row named {name}");
    found.into_iter().any(|mut at| {
        loop {
            if world
                .get::<Node>(at)
                .is_some_and(|node| node.display == Display::None)
            {
                break false;
            }
            match world.get::<ChildOf>(at) {
                Some(parent) => at = parent.parent(),
                None => break true,
            }
        }
    })
}

#[test]
fn a_word_found_only_in_a_group_title_matches_every_entry_of_the_group() {
    let gallery = gallery();
    assert_eq!(gallery.matching("counting"), [0, 1]);
    assert_eq!(gallery.matching("FORMS"), [FORM]);
}

#[test]
fn a_word_split_across_name_and_group_title_matches() {
    let gallery = gallery();
    assert_eq!(gallery.matching("counting add 3"), [1]);
    assert_eq!(gallery.matching("counting nothing"), Vec::<usize>::new());
}

#[test]
fn a_starting_filter_narrows_the_list_and_shows_in_the_field() {
    let mut app = app_with(filtered("counting"));
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.filter(), "counting");
    assert_eq!(state.selected(), None, "several match, none is picked");
    assert!(shows(&mut app, "counting"), "the field shows the text");
    assert!(listed(&mut app, "add 2"));
    assert!(listed(&mut app, "add 3"));
    assert!(!listed(&mut app, "restart button"));
}

#[test]
fn a_starting_filter_with_one_match_plays_it_at_once() {
    let mut app = app_with(filtered("add 3"));
    assert_eq!(app.world().resource::<GalleryState>().selected(), Some(1));
    run_until(&mut app, 500, finished);
    assert_eq!(count(app.world()), 3);
}

#[test]
fn run_all_with_a_filter_plays_only_the_matches() {
    let mut app = app_with(filtered("counting").with_run_all());
    for _ in 0..2_000 {
        if exit_asked(&app).is_some() {
            break;
        }
        app.update();
    }
    assert_eq!(exit_asked(&app), Some(AppExit::Success));
    let report = app.world().resource::<GalleryRunReport>();
    let names: Vec<_> = report.outcomes.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["add 2", "add 3"]);
}

#[test]
fn run_all_with_a_filter_matching_nothing_exits_with_an_error() {
    let mut app = app_with(filtered("zzz").with_run_all());
    for _ in 0..200 {
        if exit_asked(&app).is_some() {
            break;
        }
        app.update();
    }
    assert_eq!(exit_asked(&app), Some(AppExit::error()));
    assert_eq!(app.world().resource::<GalleryRunReport>().outcomes, []);
}

#[test]
fn a_recording_only_gallery_shrinks_the_window_and_lists_only_the_record_button() {
    let mut app = app_with(GalleryPlugin::new(gallery()).with_recording_only());
    let window = scenarios_window(&mut app);
    let resolution = app
        .world()
        .get::<Window>(window)
        .map(|window| window.resolution.clone());
    assert_eq!(
        resolution,
        Some(WindowResolution::new(
            RECORDING_WINDOW_SIZE.0,
            RECORDING_WINDOW_SIZE.1
        ))
    );
    let texts: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    assert!(texts.iter().any(|text| text == "Record"), "{texts:?}");
    for hidden in ["Counting", "Two clicks", "Play", "Filter"] {
        assert!(!texts.iter().any(|text| text == hidden), "{hidden}");
    }
}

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

static LENIENT: AtomicU32 = AtomicU32::new(0);

fn lenient_handler(_: BevyError, _: bevy::ecs::error::ErrorContext) {
    LENIENT.fetch_add(1, Ordering::Relaxed);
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
