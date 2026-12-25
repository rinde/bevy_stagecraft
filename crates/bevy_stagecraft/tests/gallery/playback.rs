use crate::common::*;
use crate::support::*;
use bevy::{
    app::AppExit, input_focus::tab_navigation::TabIndex, picking::PickingSystems, prelude::*,
    text::EditableText, ui_widgets::TextInput, window::CursorMoved,
};
use bevy_stagecraft::{
    AppAction, Check, Gallery, GalleryAction, GalleryPlugin, GalleryState, NoiseFilter, Outcome,
    ReflectAppAction, Scenario, ScenarioPlayer, ScenarioResult, Speed, Step, SyntheticInput,
    SyntheticInputSystems, Target,
    player::{ScenarioReport, ScenarioStatus},
};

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
fn run_in_refuses_an_app_with_the_gallery_instead_of_never_returning() {
    let mut app = gallery_app();
    let scenario = adds(1).should_fail("issue 7");

    let report = scenario.run_in(&mut app);
    let (traced, trace) = scenario.run_in_traced(&mut app, NoiseFilter::default());

    assert_eq!(report.status(true), ScenarioStatus::Failed);
    let failures = report.failures().join("\n");
    assert!(failures.contains("GalleryPlugin"), "{failures}");
    assert_eq!(traced, report);
    assert_eq!(trace.points().len(), 0);
    let mut roots = app.world_mut().query::<&AppRoot>();
    assert_eq!(roots.iter(app.world()).count(), 0, "the setup did not run");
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
fn a_replay_in_the_gallery_sums_the_same_mouse_motion() {
    let mut app = summing_motion_app();
    let first = play_summing_motion(&mut app);
    assert_ne!(first, Vec2::ZERO);
    assert_eq!(play_summing_motion(&mut app), first);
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
fn the_apps_own_exit_ends_the_app_only_after_take_over() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    app.world_mut().write_message(AppExit::Success);
    app.update();
    assert!(
        app.should_exit().is_none(),
        "ignored while the script plays"
    );

    ask(&mut app, GalleryAction::TakeOver);
    app.world_mut().write_message(AppExit::Success);
    app.update();
    assert_eq!(app.should_exit(), Some(AppExit::Success));
}

#[test]
fn an_error_or_a_closed_window_ends_the_app_while_a_script_plays() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    app.world_mut().write_message(AppExit::from_code(130));
    app.update();
    assert_eq!(app.should_exit(), Some(AppExit::from_code(130)));

    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    let first = primary(&mut app);
    app.world_mut().despawn(first);
    app.update();
    assert_eq!(app.should_exit(), Some(AppExit::Success));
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

#[derive(Reflect, Debug, Clone)]
#[reflect(AppAction)]
enum CountAction {
    Set(u32),
}

impl AppAction for CountAction {
    fn apply(&self, world: &mut World) -> Result<(), String> {
        let Self::Set(count) = self;
        world.insert_resource(Count(*count));
        Ok(())
    }
}

#[test]
fn an_app_step_is_one_step_of_one_frame_and_is_listed_with_its_value() {
    let scenario = Scenario::new("set").setup(spawn_app).steps([
        Step::wait(3),
        Step::app(CountAction::Set(7)),
        Step::wait(3),
    ]);
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("Actions", [scenario])).with_reset(reset_app),
    );
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::StepStep);
    for _ in 0..10 {
        app.update();
    }
    assert_eq!((frames(app.world()), count(app.world())), (3, 0));
    ask(&mut app, GalleryAction::StepStep);
    for _ in 0..10 {
        app.update();
    }
    assert_eq!((frames(app.world()), count(app.world())), (4, 7));
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text.contains("2. App: Set(7)")),
        "{:?}",
        texts(&mut app)
    );
}

/// What the app did on a release of `A`, each with the resets made before it.
#[derive(Resource, Default)]
struct Heard(Vec<(&'static str, u32)>);

#[derive(Resource)]
struct Shortcut;

/// Acts again in the update after the release, as a state change does.
fn hear_release(
    keys: Res<ButtonInput<KeyCode>>,
    pending: Option<Res<Shortcut>>,
    resets: Res<Resets>,
    mut heard: ResMut<Heard>,
    mut commands: Commands,
) {
    if pending.is_some() {
        heard.0.push(("shortcut", resets.0));
        commands.remove_resource::<Shortcut>();
    }
    if keys.just_released(KeyCode::KeyA) {
        heard.0.push(("released", resets.0));
        commands.insert_resource(Shortcut);
    }
}

fn hold_a(app: &mut App) {
    ask(app, GalleryAction::Select(0));
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_key(KeyCode::KeyA);
    app.update();
    app.update();
}

fn app_holding_a() -> App {
    let mut app = gallery_app();
    app.init_resource::<Heard>()
        .add_systems(Update, hear_release);
    hold_a(&mut app);
    app
}

#[test]
fn select_releases_what_is_held_before_the_next_reset() {
    let mut app = app_holding_a();
    ask(&mut app, GalleryAction::Select(1));
    assert_eq!(app.world().resource::<GalleryState>().selected(), Some(1));
    assert!(!finished(app.world()));
    run_until(&mut app, 400, finished);
    assert_eq!(
        app.world().resource::<Heard>().0,
        [("released", 1), ("shortcut", 1)]
    );
    assert_eq!(app.world().resource::<Resets>().0, 2);
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn selecting_again_during_the_release_releases_once() {
    let mut app = app_holding_a();
    ask(&mut app, GalleryAction::Select(1));
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, finished);
    assert_eq!(
        app.world().resource::<Heard>().0,
        [("released", 1), ("shortcut", 1)]
    );
    assert_eq!(app.world().resource::<Resets>().0, 2);
    assert_eq!(count(app.world()), 2);
}

#[test]
fn a_jump_and_a_take_over_during_the_release_outlast_it() {
    let mut app = app_holding_a();
    ask(&mut app, GalleryAction::JumpTo(2));
    for _ in 0..30 {
        app.update();
    }
    assert_eq!(frames(app.world()), 11, "paused before the third step");
    assert!(!app.world().resource::<GalleryState>().is_playing());

    hold_a(&mut app);
    ask(&mut app, GalleryAction::Select(1));
    ask(&mut app, GalleryAction::TakeOver);
    for _ in 0..5 {
        app.update();
    }
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_taken_over());
    assert_eq!(state.selected(), Some(1));
    assert_eq!(app.world().resource::<Resets>().0, 4);
}

#[test]
fn record_waits_for_the_setup_that_follows_a_release() {
    let mut app = app_holding_a();
    ask(&mut app, GalleryAction::Select(1));
    ask(&mut app, GalleryAction::Record);
    let state = app.world().resource::<GalleryState>();
    assert!(!state.is_recording());
    assert!(
        state.status().contains("Cannot record"),
        "{}",
        state.status()
    );
}

#[test]
fn a_panic_on_the_release_fails_the_next_setup() {
    let mut app = gallery_app();
    app.add_systems(Update, |keys: Res<ButtonInput<KeyCode>>| {
        assert!(!keys.just_released(KeyCode::KeyA), "the release broke");
    });
    hold_a(&mut app);
    ask(&mut app, GalleryAction::Select(1));
    run_until(&mut app, 400, finished);
    let report = app.world().resource::<ScenarioReport>();
    assert!(
        report
            .setup_failure
            .as_ref()
            .is_some_and(|failure| failure.contains("the release broke")),
        "{report:?}"
    );
}

fn step_once(app: &mut App) {
    ask(app, GalleryAction::StepStep);
    for _ in 0..20 {
        app.update();
    }
}

fn spawn_short_field(world: &mut World) {
    let mut text = EditableText::new("");
    text.max_characters = Some(3);
    world.spawn((
        AppRoot,
        Name::new("Short"),
        TextInput,
        TabIndex(0),
        text,
        Node {
            width: px(200),
            height: px(40),
            ..Node::default()
        },
    ));
}

fn spawn_pad(world: &mut World) {
    world.spawn((
        AppRoot,
        Name::new("Pad"),
        Node {
            width: px(100),
            height: px(50),
            ..Node::default()
        },
    ));
}

fn selected(scenario: Scenario) -> App {
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("Steps", [scenario])).with_reset(reset_app),
    );
    ask(&mut app, GalleryAction::Select(0));
    app
}

fn first_outcome(app: &App) -> Outcome {
    app.world().resource::<ScenarioReport>().steps[0]
        .outcome
        .clone()
}

#[test]
fn step_pauses_only_after_a_fill_has_been_checked() {
    let scenario = Scenario::new("short")
        .setup(spawn_short_field)
        .steps([Step::fill("3456", Target::name("Short")), Step::wait(3)]);
    let mut app = selected(scenario);

    step_once(&mut app);

    let outcome = first_outcome(&app);
    assert!(matches!(outcome, Outcome::Fail(_)), "{outcome:?}");
    assert!(finished(app.world()), "a failure ends the run");
}

#[test]
fn step_pauses_only_after_a_hover_has_been_checked() {
    let scenario = Scenario::new("dodge")
        .setup(spawn_pad)
        .steps([Step::move_to(Target::name("Pad")), Step::wait(3)]);
    let mut app = selected(scenario);
    app.add_systems(
        PreUpdate,
        ignore_picking_once_moved
            .after(SyntheticInputSystems::Drain)
            .before(PickingSystems::Backend),
    );

    step_once(&mut app);

    let outcome = first_outcome(&app);
    assert!(matches!(outcome, Outcome::Fail(_)), "{outcome:?}");
    assert!(finished(app.world()), "a failure ends the run");
}

fn ignore_picking_once_moved(
    mut moves: MessageReader<CursorMoved>,
    pads: Query<(Entity, &Name), With<AppRoot>>,
    mut commands: Commands,
) {
    if moves.read().count() > 0 {
        for (pad, _) in pads.iter().filter(|(_, name)| name.as_str() == "Pad") {
            commands.entity(pad).insert(Pickable::IGNORE);
        }
    }
}

#[test]
fn step_checking_a_hover_leaves_the_next_step_unstarted_and_the_frames_as_they_are() {
    let scenario = || {
        Scenario::new("hover")
            .setup(spawn_pad)
            .steps([Step::move_to(Target::name("Pad")), Step::wait(3)])
    };
    let mut app = selected(scenario());
    let progress = |app: &App| {
        let player = app.world().resource::<ScenarioPlayer>();
        (player.steps_started(), frames(app.world()))
    };

    step_once(&mut app);
    assert_eq!(progress(&app), (1, 1), "only the move has played");
    step_once(&mut app);
    assert_eq!(progress(&app), (2, 4));

    ask(&mut app, GalleryAction::TogglePlay);
    run_until(&mut app, 400, finished);
    let mut straight = selected(scenario());
    run_until(&mut straight, 400, finished);
    let played = app.world().resource::<ScenarioReport>();
    assert!(played.passed(), "{:?}", played.failures());
    assert_eq!(played, straight.world().resource::<ScenarioReport>());
}

#[test]
fn step_over_a_queued_check_runs_the_check_alone() {
    let scenario = Scenario::new("hover")
        .setup(spawn_pad)
        .steps([Step::move_to(Target::name("Pad")), Step::wait(3)]);
    let mut app = selected(scenario);
    ask(&mut app, GalleryAction::TogglePlay);
    for _ in 0..20 {
        if frames(app.world()) == 0 {
            ask(&mut app, GalleryAction::StepFrame);
        }
    }
    assert_eq!(frames(app.world()), 1, "the move has played, unchecked");

    step_once(&mut app);

    let started = app.world().resource::<ScenarioPlayer>().steps_started();
    assert_eq!((started, frames(app.world())), (1, 1));
}

#[test]
fn a_new_empty_world_during_a_selections_release_releases_once() {
    let mut app = app_holding_a();
    ask(&mut app, GalleryAction::Select(1));
    ask(&mut app, GalleryAction::NewEmpty);
    for _ in 0..5 {
        app.update();
    }
    assert_eq!(
        app.world().resource::<Heard>().0,
        [("released", 1), ("shortcut", 1)]
    );
    assert!(app.world().resource::<GalleryState>().is_recording());
    assert_eq!(app.world().resource::<Resets>().0, 2);
}
