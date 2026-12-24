use crate::common::*;
use crate::support::*;
use bevy::{input::ButtonState, prelude::*};
use bevy_stagecraft::{
    Check, Gallery, GalleryAction, GalleryPlugin, GalleryState, GalleryTab, NoiseFilter, Scenario,
    Step, Target, TraceWorld, player::ScenarioReport,
};

fn jumped_to(app: &mut App, step: usize) {
    ask(app, GalleryAction::Select(0));
    ask(app, GalleryAction::JumpTo(step));
    run_until(app, 500, |world| {
        let state = world.resource::<GalleryState>();
        state.jumping_to().is_none() && !state.is_playing()
    });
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

/// A step's outcome is set as it starts, so this is the boundary after the glide.
fn second_step_started(world: &World) -> bool {
    world
        .resource::<ScenarioReport>()
        .steps
        .get(1)
        .is_some_and(|step| step.outcome.is_pass())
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
    let dir = dir("gallery-jump-recording");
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
    let dir = dir("gallery-record-during-jump");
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
    let dir = dir("gallery-refused-restart");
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
    let row = button_center(&mut app, &words);
    move_in(&mut app, second, row);
    app.update();
    app.update();
    assert!(!second_step_started(app.world()), "pressed during step 1");
    button_in(&mut app, second, ButtonState::Pressed);
    run_until(&mut app, 100, second_step_started);
    app.update();
    assert!(app.world().resource::<GalleryState>().is_playing());
    button_in(&mut app, second, ButtonState::Released);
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
    let center = button_center(&mut app, &words);
    move_in(&mut app, second, center);
    app.update();
    app.update();
    button_in(&mut app, second, ButtonState::Pressed);
    assert!(!finished(app.world()), "pressed during the run");
    run_until(&mut app, 500, finished);
    app.update();
    app.update();
    assert_eq!(step_row(&mut app, 4), row);
    button_in(&mut app, second, ButtonState::Released);
    run_until(&mut app, 500, |world| {
        let state = world.resource::<GalleryState>();
        state.jumping_to().is_none() && !state.is_playing()
    });
    let status = app.world().resource::<GalleryState>().status().to_owned();
    assert!(status.contains("Paused before step 4"), "{status}");
}

fn inspected(app: &App) -> (Option<usize>, TraceWorld) {
    let state = app.world().resource::<GalleryState>();
    (state.trace_step(), state.trace_world())
}

#[test]
fn a_jump_that_ends_at_a_failure_names_and_inspects_the_step_that_failed() {
    let scenario = Scenario::new("fails in step 2")
        .setup(spawn_app)
        .window_size(640, 480)
        .steps([
            Step::wait(2),
            Step::move_to(Target::text("Missing")).with_timeout(3),
            Step::wait(2),
            Step::wait(2),
        ]);
    let mut app =
        app_with(GalleryPlugin::new(Gallery::new().group("All", [scenario])).with_reset(reset_app));
    for target in [3, 2] {
        jumped_to(&mut app, target);
        let status = app.world().resource::<GalleryState>().status().to_owned();
        let number = target + 1;
        assert_eq!(
            status,
            format!("Step 2 failed, so step {number} was not reached")
        );
        assert_eq!(inspected(&app), (Some(1), TraceWorld::Before));
        ask(&mut app, GalleryAction::ShowTab(GalleryTab::Trace));
        ask(&mut app, GalleryAction::ShowTraceWorld(TraceWorld::After));
        app.update();
        let shown = texts(&mut app);
        assert!(
            shown
                .iter()
                .any(|text| text.starts_with("UI after the step (")),
            "{shown:?}"
        );
    }
}

#[test]
fn a_jump_past_a_failed_check_says_that_it_failed() {
    let scenario = Scenario::new("fails a check")
        .setup(spawn_app)
        .window_size(640, 480)
        .steps([
            Step::check(Check::resource::<Count>(".0").eq(1_u32)),
            Step::wait(2),
        ]);
    let mut app =
        app_with(GalleryPlugin::new(Gallery::new().group("All", [scenario])).with_reset(reset_app));
    jumped_to(&mut app, 1);
    let status = app.world().resource::<GalleryState>().status().to_owned();
    assert_eq!(status, "Paused before step 2, step 1 failed");
    assert_eq!(inspected(&app), (Some(1), TraceWorld::Before));
}

#[test]
fn the_message_of_a_jump_is_dropped_as_soon_as_playback_goes_on() {
    for action in [GalleryAction::TogglePlay, GalleryAction::StepFrame] {
        let mut app = gallery_app();
        jumped_to(&mut app, 3);
        ask(&mut app, action);
        assert_eq!(app.world().resource::<GalleryState>().status(), "");
    }
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::ToggleLoop);
    jumped_to(&mut app, 3);
    ask(&mut app, GalleryAction::TogglePlay);
    run_until(&mut app, 500, finished);
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text.starts_with("add 2: finished, passed")),
        "{:?}",
        texts(&mut app)
    );
}
