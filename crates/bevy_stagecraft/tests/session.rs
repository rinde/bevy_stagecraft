#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::panic,
    reason = "tests may panic on a broken setup"
)]

mod common;

use core::time::Duration;
use std::fs;

use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyCode, KeyboardInput},
        mouse::{MouseButtonInput, MouseScrollPixelsPerLine, MouseScrollUnit, MouseWheel},
        touch::{TouchInput, TouchPhase},
    },
    input_focus::tab_navigation::TabIndex,
    prelude::*,
    text::EditableText,
    time::TimeUpdateStrategy,
    ui::{ComputedNode, ScrollPosition, UiGlobalTransform, px},
    ui_widgets::{Activate, Button, ScrollArea, Slider, TextInput},
    window::ExitSystems,
};
use bevy_stagecraft::{
    AppSetup, AppTarget, AppView, Check, HeadlessPlugins, Modifiers, NoiseFilter, ReflectAppSetup,
    ReflectAppTarget, ReflectAppView, Registry, ResolvedTarget, Scenario, Script, SessionError,
    SessionHooks, SessionPlugin, SessionRecorder, Step, Target, WidgetRole,
    headless::FRAME_STEP,
    script::{Setup, View},
    session::{self, SessionConfig, SessionSystems},
};
use common::{
    button_center, dir, only_scenario_in, primary, real_button, real_click, real_key, real_move,
    real_touch, write_window_input,
};

#[derive(Resource, Default, Reflect)]
#[reflect(Resource)]
struct Count(u32);

fn spawn_ui(world: &mut World) {
    world.init_resource::<Count>();
    for (label, left) in [("+1", 100), ("Other", 400)] {
        world
            .spawn((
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
            .observe(move |_: On<Activate>, mut count: ResMut<Count>| {
                if label == "+1" {
                    count.0 += 1;
                }
            });
    }
}

#[derive(Reflect, Debug, Clone, PartialEq)]
#[reflect(AppSetup)]
enum SessionSetup {
    Saved(String),
}

#[derive(Resource)]
struct SaveFails;

#[derive(Resource)]
struct SavesTwoFiles;

impl AppSetup for SessionSetup {
    fn build(&self, world: &mut World) -> Result<(), String> {
        let Self::Saved(path) = self;
        let saved = fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
        let count = saved
            .trim()
            .parse()
            .map_err(|_| format!("{path} holds no count"))?;
        spawn_ui(world);
        world.insert_resource(Count(count));
        world.spawn(Camera2d);
        Ok(())
    }

    fn capture(
        world: &mut World,
        dir: &std::path::Path,
        stem: &str,
    ) -> Result<Option<Self>, String> {
        if world.contains_resource::<SaveFails>() {
            return Err("the save failed".into());
        }
        let count = world.get_resource::<Count>().map_or(0, |count| count.0);
        let file = dir.join(format!("{stem}.setup.txt"));
        fs::write(&file, count.to_string()).map_err(|error| error.to_string())?;
        if world.contains_resource::<SavesTwoFiles>() {
            let extra = dir.join(format!("{stem}.extra.txt"));
            fs::write(extra, "extra").map_err(|error| error.to_string())?;
        }
        Ok(Some(Self::Saved(file.display().to_string())))
    }
}

#[derive(Reflect, Debug, Clone, PartialEq)]
#[reflect(AppView)]
enum SessionView {
    Overview,
}

impl AppView for SessionView {
    fn arrange(&self, _world: &mut World) {}

    fn current(_world: &World) -> Option<Self> {
        Some(Self::Overview)
    }
}

#[derive(Resource)]
struct Lattice;

#[derive(Reflect, Debug, Clone, PartialEq)]
#[reflect(AppTarget)]
enum SessionTarget {
    Cell(i32, i32),
}

impl AppTarget for SessionTarget {
    fn resolve(&self, _world: &World) -> Result<ResolvedTarget, String> {
        let Self::Cell(column, row) = self;
        let center =
            |cell: &i32| f32::mul_add(f32::from(i16::try_from(*cell).unwrap_or(0)), 100.0, 50.0);
        Ok(ResolvedTarget::at(Vec2::new(center(column), center(row))))
    }

    fn at(world: &World, position: Vec2) -> Option<Self> {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a cell of the test window is a small whole number"
        )]
        let cell = |at: f32| (at / 100.0).floor() as i32;
        world
            .contains_resource::<Lattice>()
            .then(|| Self::Cell(cell(position.x), cell(position.y)))
    }
}

fn app(dir: &std::path::Path) -> App {
    let mut app = App::new();
    app.add_plugins((
        HeadlessPlugins::default().with_window_size(640, 480),
        SessionPlugin::new(dir),
    ));
    spawn_ui(app.world_mut());
    app.world_mut().spawn(Camera2d);
    app.finish();
    app.cleanup();
    for _ in 0..3 {
        app.update();
    }
    app
}

fn real_glide(app: &mut App, from: Vec2, to: Vec2) {
    for frame in 1..=12_u8 {
        let t = f32::from(frame) / 12.0;
        let bend = Vec2::new(0.0, (t * core::f32::consts::PI).sin() * 30.0);
        real_move(app, from.lerp(to, t) + bend);
    }
}

fn use_the_app(app: &mut App) {
    let button = button_center(app, "+1");
    real_glide(app, Vec2::new(10.0, 10.0), button);
    for _ in 0..3 {
        real_click(app);
        for _ in 0..25 {
            app.update();
        }
    }
}

fn play(path: &std::path::Path) -> Result<(bevy_stagecraft::ScenarioReport, u32), String> {
    let text = fs::read_to_string(path).expect("the file was written");
    let script = Script::from_ron(&text).expect("the file reads back");
    if script.setup.is_none() {
        return Err(format!("the script has no setup: {text}"));
    }
    let registry = Registry::default();
    let scenario = Scenario::from_script(script, &registry).map_err(|error| error.to_string())?;
    let mut app = scenario.headless_app();
    let report = scenario.run_in(&mut app);
    let count = app.world().resource::<Count>().0;
    Ok((report, count))
}

#[test]
fn a_recorded_session_plays_back_to_the_same_end_state() {
    let dir = dir("session-roundtrip");
    let mut app = app(&dir);
    session::start(app.world_mut(), "Three clicks").expect("recording starts");
    assert!(app.world().resource::<SessionRecorder>().is_recording());
    use_the_app(&mut app);
    let saved = session::stop(app.world_mut()).expect("the session is saved");
    assert_eq!(
        app.world().resource::<Count>().0,
        3,
        "the app saw the clicks"
    );

    let (report, count) = play(&saved.path).expect("the file plays");
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(count, 3, "playback reaches the same end state");
}

#[derive(Resource)]
struct Closing;

fn close(mut exit: MessageWriter<AppExit>) {
    exit.write(AppExit::Success);
}

#[test]
fn an_app_that_exits_during_a_recording_saves_it() {
    let dir = dir("session-exit");
    let mut app = app(&dir);
    // Bevy writes a closed window's exit in `ExitSystems`, so the save must run after that set.
    app.add_systems(
        Last,
        close.in_set(ExitSystems).run_if(resource_exists::<Closing>),
    );
    session::start(app.world_mut(), "Three clicks").expect("recording starts");
    use_the_app(&mut app);
    app.insert_resource(Closing);
    app.update();
    assert!(app.should_exit().is_some());
    assert!(!app.world().resource::<SessionRecorder>().is_recording());

    let (report, count) = play(&only_scenario_in(&dir)).expect("the file plays");
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(count, 3, "playback reaches the same end state");
}

#[test]
fn what_was_held_down_before_a_recording_has_no_release_step() {
    let dir = dir("session-held-before");
    let mut app = app(&dir);
    real_move(&mut app, Vec2::new(500.0, 400.0));
    real_key(
        &mut app,
        KeyCode::ShiftLeft,
        Key::Shift,
        ButtonState::Pressed,
    );
    real_button(&mut app, ButtonState::Pressed);
    app.update();
    session::start(app.world_mut(), "held").expect("starts");
    real_key(
        &mut app,
        KeyCode::ShiftLeft,
        Key::Shift,
        ButtonState::Released,
    );
    real_button(&mut app, ButtonState::Released);
    app.update();
    let saved = session::stop(app.world_mut()).expect("saved");
    assert!(
        saved
            .script
            .steps
            .iter()
            .all(|step| matches!(step, Step::Wait(_))),
        "{:?}",
        saved.script.steps
    );
}

fn real_drag(app: &mut App, from: Vec2, to: Vec2) {
    real_move(app, from);
    real_button(app, ButtonState::Pressed);
    for frame in 1..=10_u8 {
        real_move(app, from.lerp(to, f32::from(frame) / 10.0));
    }
    real_button(app, ButtonState::Released);
}

#[test]
fn a_session_with_two_drags_plays_back_in_the_frames_it_was_recorded_in() {
    let dir = dir("session-drags");
    let mut app = app(&dir);
    session::start(app.world_mut(), "Two drags").expect("recording starts");
    let (left, right) = (Vec2::new(50.0, 300.0), Vec2::new(250.0, 300.0));
    let mut recorded = 0;
    for (from, to) in [(left, right), (right, left)] {
        real_drag(&mut app, from, to);
        for _ in 0..25 {
            app.update();
        }
        // The move, the press, ten moves and the release, then the pause.
        recorded += 13 + 25;
    }
    let saved = session::stop(app.world_mut()).expect("the session is saved");
    let drags = saved
        .script
        .steps
        .iter()
        .filter(|step| matches!(step, Step::Drag { .. }))
        .count();
    assert_eq!(drags, 2, "{:?}", saved.script.steps);

    let (report, _) = play(&saved.path).expect("the file plays");
    assert!(report.passed(), "{:?}", report.failures());
    let empty = Scenario::new("empty").run_headless().frames;
    assert_eq!(report.frames - empty, recorded, "{:?}", saved.script.steps);
}

#[test]
fn the_recorded_file_reads_as_a_few_labeled_steps() {
    let dir = dir("session-readable");
    let mut app = app(&dir);
    session::start(app.world_mut(), "Three clicks").expect("recording starts");
    use_the_app(&mut app);
    let saved = session::stop(app.world_mut()).expect("the session is saved");
    let script = saved.script;

    assert_eq!(script.name, "Three clicks");
    assert_eq!(script.window_size, Some((640, 480)));
    assert_eq!(
        script.setup,
        Some(Setup::app(SessionSetup::Saved(
            dir.join("three_clicks.setup.txt").display().to_string()
        )))
    );
    assert_eq!(script.view, Some(View::app(SessionView::Overview)));
    assert!(
        script
            .expect
            .contains(&Check::resource::<Count>(".0").eq(3_u32)),
        "the change to the count is suggested: {:?}",
        script.expect
    );
    let clicks = script.steps.iter().filter(|s| **s == Step::click()).count();
    assert_eq!(clicks, 3, "{:?}", script.steps);
    assert!(
        script.steps.iter().any(|step| matches!(
            step,
            Step::Glide { target, .. } if *target == Target::role(WidgetRole::Button, "+1")
        )),
        "the path ends on the button by its role and label: {:?}",
        script.steps
    );
    let glides = script
        .steps
        .iter()
        .filter(|step| matches!(step, Step::Glide { .. }))
        .count();
    assert!((1..=6).contains(&glides), "{glides} glides");

    let text = fs::read_to_string(&saved.path).expect("written");
    assert!(text.starts_with("//"), "the file explains itself");
    assert!(
        text.contains("role: Button") && text.contains("label: \"+1\""),
        "{text}"
    );
    assert!(
        text.contains("path: \"Count.0\",\n            is: Eq(3),"),
        "{text}"
    );
}

#[test]
fn a_longer_pause_is_recorded_as_a_longer_wait() {
    let steps_for = |extra_updates: usize| {
        let dir = dir(&format!("session-pause-{extra_updates}"));
        let mut app = app(&dir);
        session::start(app.world_mut(), "pause").expect("starts");
        let button = button_center(&mut app, "+1");
        real_glide(&mut app, Vec2::new(10.0, 10.0), button);
        real_click(&mut app);
        for _ in 0..(20 + extra_updates) {
            app.update();
        }
        real_click(&mut app);
        session::stop(app.world_mut()).expect("saved").script.steps
    };
    let quick = steps_for(0);
    let slow = steps_for(20);
    let wait = |steps: &[Step]| {
        steps
            .iter()
            .filter_map(|step| match step {
                Step::Wait(frames) => Some(u32::from(*frames)),
                _ => None,
            })
            .sum::<u32>()
    };
    assert!(
        wait(&slow) >= wait(&quick) + 15,
        "pauses are counted in frames of 1/60 s: {quick:?} vs {slow:?}"
    );
}

#[test]
fn a_session_is_the_same_at_twice_the_frame_rate() {
    let steps_at = |updates_per_frame: u32| {
        let dir = dir(&format!("session-rate-{updates_per_frame}"));
        let mut app = app(&dir);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(
            FRAME_STEP / updates_per_frame,
        ));
        session::start(app.world_mut(), "rate").expect("starts");
        // Leaves the last update of each frame to whatever happens in it.
        let lead_in = |app: &mut App| {
            for _ in 1..updates_per_frame {
                app.update();
            }
        };
        let button = button_center(&mut app, "+1");
        for frame in 1..=12_u8 {
            lead_in(&mut app);
            let at = Vec2::new(10.0, 10.0).lerp(button, f32::from(frame) / 12.0);
            real_move(&mut app, at);
        }
        for _ in 0..2 {
            for state in [ButtonState::Pressed, ButtonState::Released] {
                lead_in(&mut app);
                real_button(&mut app, state);
            }
            for _ in 0..30 * updates_per_frame {
                app.update();
            }
        }
        session::stop(app.world_mut()).expect("saved").script.steps
    };
    let usual = steps_at(1);
    assert!(
        usual.iter().any(|step| matches!(step, Step::Wait(_))),
        "there is a pause to measure: {usual:?}"
    );
    assert_eq!(steps_at(2), usual);
}

#[test]
fn recording_nothing_in_particular_writes_a_script_that_plays() {
    let dir = dir("session-empty");
    let mut app = app(&dir);
    session::start(app.world_mut(), "empty").expect("starts");
    for _ in 0..5 {
        app.update();
    }
    let saved = session::stop(app.world_mut()).expect("saved");
    assert!(saved.script.expect.is_empty(), "nothing changed");
    assert!(saved.candidates.is_empty(), "nothing changed");
    let (report, _) = play(&saved.path).expect("the file plays");
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn a_second_recording_does_not_overwrite_the_first() {
    let dir = dir("session-twice");
    let mut app = app(&dir);
    let mut paths = Vec::new();
    for _ in 0..2 {
        session::start(app.world_mut(), "again").expect("starts");
        paths.push(session::stop(app.world_mut()).expect("saved").path);
    }
    assert_ne!(paths[0], paths[1]);
    assert!(paths.iter().all(|path| path.exists()));
}

#[test]
fn a_session_does_not_reuse_a_stem_an_orphaned_sidecar_holds() {
    let dir = dir("session-orphan-sidecar");
    fs::create_dir_all(&dir).expect("directory");
    let sidecar = dir.join("again.scene.ron");
    fs::write(&sidecar, "kept").expect("sidecar");
    let mut app = app(&dir);
    session::start(app.world_mut(), "again").expect("starts");
    let saved = session::stop(app.world_mut()).expect("saved");
    assert_eq!(saved.path, dir.join("again-2.ron"));
    assert_eq!(fs::read_to_string(&sidecar).expect("read"), "kept");
}

#[test]
fn starting_twice_or_stopping_nothing_is_an_error_not_a_panic() {
    let dir = dir("session-errors");
    let mut app = app(&dir);
    assert!(session::stop(app.world_mut()).is_err(), "nothing to stop");
    session::start(app.world_mut(), "one").expect("starts");
    assert!(session::start(app.world_mut(), "two").is_err());
}

#[test]
fn a_directory_deleted_during_the_session_is_created_again() {
    let dir = dir("session-dir-deleted");
    let mut app = app(&dir);
    session::start(app.world_mut(), "gone").expect("starts");
    fs::remove_dir_all(&dir).expect("deleted");
    let saved = session::stop(app.world_mut()).expect("saved");
    let (report, _) = play(&saved.path).expect("the file plays");
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn a_moved_session_takes_copies_of_the_setup_files_along() {
    let dir = dir("session-moved");
    let mut app = app(&dir);
    session::start(app.world_mut(), "moved").expect("starts");
    let mut saved = session::stop(app.world_mut()).expect("saved");
    fs::remove_dir_all(&dir).expect("deleted");

    saved.path = dir.join("elsewhere").join("renamed.ron");
    saved.save().expect("saved");
    let copy = dir.join("elsewhere").join("moved.setup.txt");
    assert_eq!(fs::read_to_string(&copy).expect("copied"), "0");
    let (report, _) = play(&saved.path).expect("the file plays");
    assert!(report.passed(), "{:?}", report.failures());
    saved.save().expect("its own copies are no obstacle");

    fs::write(&copy, "7").expect("changed");
    let error = saved.save().expect_err("not replaced");
    assert!(error.to_string().contains("will not replace"), "{error}");
    assert_eq!(fs::read_to_string(&copy).expect("read"), "7");
}

#[test]
fn another_spelling_of_the_recordings_directory_is_not_a_move() {
    let dir = dir("session-respelled");
    let mut app = app(&dir);
    session::start(app.world_mut(), "respelled").expect("starts");
    let mut saved = session::stop(app.world_mut()).expect("saved");
    let file = dir.join("respelled.setup.txt");
    fs::write(&file, "7").expect("the app saves over it");

    let name = dir.file_name().expect("named");
    saved.path = dir.join("..").join(name).join("renamed.ron");
    saved.save().expect("nothing to copy");
    assert_eq!(fs::read_to_string(&file).expect("read"), "7");
}

#[cfg(unix)]
#[test]
fn a_link_to_the_recordings_directory_is_not_a_move() {
    let dir = dir("session-linked");
    let link = self::dir("session-linked-to").join("link");
    fs::create_dir_all(link.parent().expect("nested")).expect("directory");
    std::os::unix::fs::symlink(&dir, &link).expect("linked");
    let mut app = app(&dir);
    session::start(app.world_mut(), "linked").expect("starts");
    let mut saved = session::stop(app.world_mut()).expect("saved");
    let file = dir.join("linked.setup.txt");
    fs::write(&file, "7").expect("the app saves over it");

    saved.path = link.join("renamed.ron");
    saved.save().expect("nothing to copy");
    assert_eq!(fs::read_to_string(&file).expect("read"), "7");
}

#[test]
fn a_refused_move_writes_no_copies() {
    let dir = dir("session-refused");
    let mut app = app(&dir);
    app.world_mut().insert_resource(SavesTwoFiles);
    session::start(app.world_mut(), "refused").expect("starts");
    let mut saved = session::stop(app.world_mut()).expect("saved");

    let elsewhere = dir.join("elsewhere");
    fs::create_dir_all(&elsewhere).expect("directory");
    // The last by name, so the others are reached first.
    fs::write(elsewhere.join("refused.setup.txt"), "7").expect("in the way");
    saved.path = elsewhere.join("renamed.ron");
    let error = saved.save().expect_err("not replaced");
    assert!(error.to_string().contains("will not replace"), "{error}");
    assert!(!elsewhere.join("refused.extra.txt").exists());
    assert!(!saved.path.exists());
}

#[test]
fn a_setup_file_changed_after_the_capture_is_left_as_it_is() {
    let dir = dir("session-setup-changed");
    let mut app = app(&dir);
    session::start(app.world_mut(), "changed").expect("starts");
    let file = dir.join("changed.setup.txt");
    fs::write(&file, "7").expect("the app saves over it");
    session::stop(app.world_mut()).expect("saved");
    assert_eq!(fs::read_to_string(&file).expect("read"), "7");
}

#[test]
fn a_file_an_earlier_run_left_in_place_of_a_scratch_directory_is_removed() {
    let left = dir("session-left-behind");
    fs::write(&left, "in the way").expect("a file");
    assert!(!dir("session-left-behind").exists());
}

#[test]
fn a_session_moves_away_from_a_directory_that_cannot_be_written() {
    let dir = dir("session-move-away");
    let other = self::dir("session-move-away-to");
    let mut app = app(&dir);
    session::start(app.world_mut(), "away").expect("starts");
    fs::remove_dir_all(&dir).expect("deleted");
    fs::write(&dir, "in the way").expect("a file where the directory was");
    let error = session::stop(app.world_mut()).expect_err("nowhere to write");
    let SessionError::Unsaved { mut session, .. } = error else {
        panic!("the session is handed back: {error:?}");
    };

    session.path = other.join("away.ron");
    session.save().expect("saved elsewhere");
    assert!(session.path.exists());
    assert!(other.join("away.setup.txt").exists());
    fs::remove_file(&dir).expect("out of the way for the next run");
}

#[test]
fn a_session_that_cannot_be_written_is_handed_back_and_saves_later() {
    let dir = dir("session-unwritable");
    let mut app = app(&dir);
    session::start(app.world_mut(), "kept").expect("starts");
    use_the_app(&mut app);
    fs::remove_dir_all(&dir).expect("deleted");
    fs::write(&dir, "in the way").expect("a file where the directory was");

    let error = session::stop(app.world_mut()).expect_err("nowhere to write");
    assert!(error.to_string().contains("cannot write"), "{error}");
    let SessionError::Unsaved { session, .. } = &error else {
        panic!("the session is handed back: {error:?}");
    };
    assert!(session.script.steps.contains(&Step::click()));
    session.save().expect_err("still in the way");
    assert!(!app.world().resource::<SessionRecorder>().is_recording());

    let recorder = app.world().resource::<SessionRecorder>();
    assert_eq!(recorder.unsaved(), [(**session).clone()]);
    assert_eq!(recorder.last(), Some(&Err(error.clone())));

    fs::remove_file(&dir).expect("out of the way");
    session::start(app.world_mut(), "kept").expect("starts");
    let next = session::stop(app.world_mut()).expect("saved");
    assert_ne!(next.path, session.path, "a retry overwrites nothing");

    session.save().expect("the retry writes it");
    let text = fs::read_to_string(&session.path).expect("written");
    let written = Script::from_ron(&text).expect("reads back");
    assert_eq!(written.steps, session.script.steps);
}

fn stop_with_nowhere_to_write(app: &mut App, dir: &std::path::Path, name: &str) {
    session::start(app.world_mut(), name).expect("starts");
    fs::remove_dir_all(dir).expect("deleted");
    fs::write(dir, "in the way").expect("a file where the directory was");
    app.world_mut()
        .resource_mut::<SessionRecorder>()
        .request_stop();
    app.update();
}

#[test]
fn every_unwritten_session_is_kept_until_it_is_written() {
    let dir = dir("session-unwritable-twice");
    let mut app = app(&dir);
    for name in ["first", "second"] {
        stop_with_nowhere_to_write(&mut app, &dir, name);
        fs::remove_file(&dir).expect("out of the way");
    }
    fs::write(&dir, "in the way").expect("a file where the directory was");
    let names = |app: &App| -> Vec<String> {
        let unsaved = app.world().resource::<SessionRecorder>().unsaved();
        unsaved.iter().map(|s| s.script.name.clone()).collect()
    };
    assert_eq!(names(&app), ["first", "second"]);

    // A later failed start is reported, and drops nothing.
    app.world_mut()
        .resource_mut::<SessionRecorder>()
        .request_start("third");
    app.update();
    let recorder = app.world().resource::<SessionRecorder>();
    let last = recorder.last().expect("reported");
    assert!(
        matches!(last, Err(SessionError::Failed(reason)) if reason.contains("cannot create")),
        "{last:?}"
    );

    let (written, result) = app
        .world_mut()
        .resource_mut::<SessionRecorder>()
        .save_unsaved();
    result.expect_err("still in the way");
    assert_eq!(written, []);
    assert_eq!(names(&app), ["first", "second"]);

    fs::remove_file(&dir).expect("out of the way");
    let (written, result) = app
        .world_mut()
        .resource_mut::<SessionRecorder>()
        .save_unsaved();
    result.expect("written");
    assert!(written.iter().all(|session| session.path.exists()));
    assert_eq!(written.len(), 2);
    assert_eq!(names(&app), Vec::<String>::new());
}

#[test]
fn a_retry_does_not_replace_a_file_that_appeared_nor_take_the_running_recordings_name() {
    let dir = dir("session-retry-taken");
    let mut app = app(&dir);
    stop_with_nowhere_to_write(&mut app, &dir, "taken");
    fs::remove_file(&dir).expect("out of the way");
    session::start(app.world_mut(), "taken").expect("starts");
    fs::write(dir.join("taken.ron"), "mine").expect("written");

    let (written, result) = app
        .world_mut()
        .resource_mut::<SessionRecorder>()
        .save_unsaved();
    result.expect("written");
    let next = session::stop(app.world_mut()).expect("saved");

    let names: Vec<_> = written
        .iter()
        .chain([&next])
        .map(|session| session.path.clone())
        .collect();
    assert_eq!(names, [dir.join("taken-3.ron"), dir.join("taken-2.ron")]);
    assert!(names.iter().all(|path| path.exists()));
    assert_eq!(
        fs::read_to_string(dir.join("taken.ron")).expect("kept"),
        "mine"
    );
}

#[test]
fn what_is_still_held_at_stop_is_released_in_the_script() {
    let dir = dir("session-held");
    let mut app = app(&dir);
    session::start(app.world_mut(), "held").expect("starts");
    let ground = Vec2::new(500.0, 400.0);
    real_move(&mut app, ground);
    let window = primary(&mut app);
    let press = MouseButtonInput {
        button: MouseButton::Left,
        state: ButtonState::Pressed,
        window,
    };
    app.world_mut().write_message(press);
    real_key(
        &mut app,
        KeyCode::ArrowUp,
        Key::ArrowUp,
        ButtonState::Pressed,
    );
    real_touch(&mut app, TouchPhase::Started, ground);
    for _ in 0..60 {
        app.update();
    }
    let steps = session::stop(app.world_mut()).expect("saved").script.steps;
    let has = |wanted: fn(&Step) -> bool| steps.iter().any(wanted);
    assert!(
        has(|step| matches!(step, Step::Release(MouseButton::Left))),
        "{steps:?}"
    );
    assert!(
        has(|step| matches!(
            step,
            Step::KeyUp {
                key: KeyCode::ArrowUp,
                ..
            }
        )),
        "{steps:?}"
    );
    assert!(
        has(|step| matches!(step, Step::TouchUp { .. })),
        "{steps:?}"
    );
}

#[test]
fn a_failing_setup_capture_stops_the_recording_from_starting() {
    let dir = dir("session-bad-capture");
    let mut app = App::new();
    app.add_plugins((HeadlessPlugins::default(), SessionPlugin::new(&dir)))
        .insert_resource(SaveFails);
    app.finish();
    app.cleanup();
    let error = session::start(app.world_mut(), "x").expect_err("the capture failed");
    assert!(error.to_string().contains("the save failed"), "{error}");
    assert!(!app.world().resource::<SessionRecorder>().is_recording());
}

#[test]
fn requests_start_and_stop_at_the_next_update_for_a_command_line_flag() {
    let dir = dir("session-requests");
    let mut app = app(&dir);
    app.world_mut()
        .resource_mut::<SessionRecorder>()
        .request_start("flag");
    app.update();
    assert!(app.world().resource::<SessionRecorder>().is_recording());
    app.world_mut()
        .resource_mut::<SessionRecorder>()
        .request_stop();
    app.update();
    let recorder = app.world().resource::<SessionRecorder>();
    assert!(!recorder.is_recording());
    let saved = recorder
        .last()
        .and_then(|last| last.as_ref().ok())
        .expect("the session was saved");
    assert!(saved.path.exists());
    assert!(app.world().contains_resource::<SessionConfig>());
}

#[test]
fn a_click_that_landed_on_nothing_labeled_stays_a_screen_position() {
    let dir = dir("session-screen");
    let mut app = app(&dir);
    session::start(app.world_mut(), "ground").expect("starts");
    real_move(&mut app, Vec2::new(500.0, 400.0));
    real_move(&mut app, Vec2::new(500.0, 400.0));
    real_click(&mut app);
    let saved = session::stop(app.world_mut()).expect("saved");
    assert!(
        saved
            .script
            .steps
            .iter()
            .any(|step| matches!(step, Step::MoveTo(Target::Screen(at)) if *at == Vec2::new(500.0, 400.0))),
        "{:?}",
        saved.script.steps
    );
}

#[test]
fn the_apps_own_target_is_offered_clicks_that_hit_no_label() {
    let dir = dir("session-app-target");
    let mut app = App::new();
    app.add_plugins((HeadlessPlugins::default(), SessionPlugin::new(&dir)))
        .insert_resource(Lattice);
    app.world_mut().spawn(Camera2d);
    app.finish();
    app.cleanup();
    app.update();
    session::start(app.world_mut(), "lattice").expect("starts");
    real_move(&mut app, Vec2::new(250.0, 130.0));
    real_move(&mut app, Vec2::new(250.0, 130.0));
    real_click(&mut app);
    let saved = session::stop(app.world_mut()).expect("saved");
    assert!(
        saved
            .script
            .steps
            .contains(&Step::MoveTo(Target::app(SessionTarget::Cell(2, 1)))),
        "{:?}",
        saved.script.steps
    );
}

#[test]
fn a_click_on_a_slider_or_a_filled_field_is_not_offered_to_the_apps_target() {
    let dir = dir("session-positional");
    let mut app = app(&dir);
    app.insert_resource(Lattice);
    let at = |left: f32, top: f32| Node {
        position_type: PositionType::Absolute,
        left: px(left),
        top: px(top),
        width: px(200),
        height: px(40),
        ..Node::default()
    };
    app.world_mut().spawn((Slider::default(), at(100.0, 250.0)));
    app.world_mut().spawn((
        Slider::default(),
        at(100.0, 300.0),
        children![Text::new("Volume")],
    ));
    app.world_mut()
        .spawn((TextInput, EditableText::new("filled"), at(100.0, 350.0)));
    // A click here lands on a node inside the field, not on the field itself.
    app.world_mut().spawn((
        TextInput,
        EditableText::new("filled"),
        at(100.0, 400.0),
        children![Node {
            width: px(200),
            height: px(40),
            ..Node::default()
        }],
    ));
    for _ in 0..2 {
        app.update();
    }
    for (name, position) in [
        ("slider", Vec2::new(263.0, 270.0)),
        ("slider-label", Vec2::new(110.0, 310.0)),
        ("field", Vec2::new(263.0, 370.0)),
        ("field-child", Vec2::new(263.0, 420.0)),
    ] {
        assert_eq!(
            recorded_target(&mut app, name, position),
            Target::screen(position),
            "{name}"
        );
    }
}

#[test]
fn a_gesture_from_a_slider_or_a_filled_field_keeps_its_positions_wherever_it_ends() {
    let dir = dir("session-positional-gestures");
    let mut app = app(&dir);
    app.insert_resource(Lattice);
    let at = |left: f32, top: f32| Node {
        position_type: PositionType::Absolute,
        left: px(left),
        top: px(top),
        width: px(200),
        height: px(40),
        ..Node::default()
    };
    app.world_mut().spawn((Slider::default(), at(100.0, 250.0)));
    app.world_mut()
        .spawn((TextInput, EditableText::new("filled"), at(100.0, 350.0)));
    for _ in 0..2 {
        app.update();
    }
    let end = Vec2::new(263.0, 330.0);
    let slider = Vec2::new(150.0, 270.0);
    let field = Vec2::new(150.0, 370.0);
    let mut record = |name: &str, gesture: &dyn Fn(&mut App)| {
        session::start(app.world_mut(), name).expect("starts");
        gesture(&mut app);
        session::stop(app.world_mut()).expect("saved").script.steps
    };

    for (name, from) in [("slider", slider), ("field", field)] {
        let steps = record(name, &|app| real_drag(app, from, end));
        assert!(
            steps.iter().any(|step| matches!(
                step,
                Step::Drag { to, .. } if *to == Target::screen(end)
            )),
            "{name}: {steps:?}"
        );
    }

    let bent = record("bent", &|app| {
        real_move(app, slider);
        real_button(app, ButtonState::Pressed);
        real_glide(app, slider, end);
        real_button(app, ButtonState::Released);
    });
    let other_button = record("other-button", &|app| {
        real_move(app, slider);
        real_button(app, ButtonState::Pressed);
        real_move(app, end);
        for state in [ButtonState::Pressed, ButtonState::Released] {
            let window = primary(app);
            let button = MouseButton::Right;
            write_window_input(
                app,
                MouseButtonInput {
                    button,
                    state,
                    window,
                },
            );
            app.update();
        }
        real_button(app, ButtonState::Released);
    });
    let touch = record("touch", &|app| {
        real_touch(app, TouchPhase::Started, slider);
        for frame in 1..=10_u8 {
            let position = slider.lerp(end, f32::from(frame) / 10.0);
            real_touch(app, TouchPhase::Moved, position);
        }
        real_touch(app, TouchPhase::Ended, end);
    });
    for steps in [bent, other_button, touch] {
        let saved = format!("{steps:?}");
        assert!(!saved.contains("App("), "{saved}");
    }

    let steps = record("after", &|app| real_drag(app, end, Vec2::new(463.0, 330.0)));
    assert!(
        steps.iter().any(|step| matches!(
            step,
            Step::Drag { to, .. } if *to == Target::app(SessionTarget::Cell(4, 3))
        )),
        "{steps:?}"
    );
}

#[derive(Component, Reflect, Debug, Default)]
#[reflect(Component)]
struct Tagged;

fn recorded_target(app: &mut App, name: &str, position: Vec2) -> Target {
    session::start(app.world_mut(), name).expect("starts");
    real_move(app, position);
    real_move(app, position);
    real_click(app);
    let saved = session::stop(app.world_mut()).expect("saved");
    saved
        .script
        .steps
        .iter()
        .find_map(|step| match step {
            Step::MoveTo(target) | Step::Glide { target, .. } => Some(target.clone()),
            _ => None,
        })
        .expect("the pointer was moved to the click")
}

#[test]
fn a_recorded_click_names_a_test_id_then_role_and_label_then_text_then_the_position() {
    let dir = dir("session-sturdiest");
    let mut app = app(&dir);
    app.world_mut().spawn((
        Button,
        Tagged,
        Node {
            position_type: PositionType::Absolute,
            left: px(100),
            top: px(250),
            width: px(120),
            height: px(60),
            ..Node::default()
        },
        children![Text::new("Tagged")],
    ));
    app.world_mut().spawn((
        Text::new("Note"),
        Node {
            position_type: PositionType::Absolute,
            left: px(400),
            top: px(250),
            ..Node::default()
        },
    ));
    for _ in 0..2 {
        app.update();
    }
    let tagged = button_center(&mut app, "Tagged");
    assert_eq!(
        recorded_target(&mut app, "tagged", tagged),
        Target::component::<Tagged>(),
        "a test id first"
    );
    let plus = button_center(&mut app, "+1");
    assert_eq!(
        recorded_target(&mut app, "role", plus),
        Target::role(WidgetRole::Button, "+1"),
        "then role and label"
    );
    let note = {
        let world = app.world_mut();
        let (node, transform) = world
            .query::<(&Text, &ComputedNode, &UiGlobalTransform)>()
            .iter(world)
            .find(|(text, _, _)| text.0 == "Note")
            .map(|(_, node, transform)| (*node, *transform))
            .expect("the note is laid out");
        transform.affine().translation * node.inverse_scale_factor
    };
    assert_eq!(
        recorded_target(&mut app, "text", note),
        Target::text("Note"),
        "then text"
    );
    let ground = Vec2::new(500.0, 420.0);
    assert_eq!(
        recorded_target(&mut app, "position", ground),
        Target::screen(ground),
        "then the position"
    );
}

fn type_hi(app: &mut App) {
    let character = |text: &str| Key::Character(text.into());
    real_key(app, KeyCode::ShiftLeft, Key::Shift, ButtonState::Pressed);
    real_key(app, KeyCode::KeyH, character("H"), ButtonState::Pressed);
    real_key(app, KeyCode::KeyH, character("H"), ButtonState::Released);
    real_key(app, KeyCode::ShiftLeft, Key::Shift, ButtonState::Released);
    for (code, text) in [(KeyCode::KeyI, "i"), (KeyCode::Digit5, "5")] {
        for _ in 0..3 {
            app.update();
        }
        real_key(app, code, character(text), ButtonState::Pressed);
        real_key(app, code, character(text), ButtonState::Released);
    }
}

#[test]
fn a_recorded_typing_session_exports_a_single_type_step() {
    let dir = dir("session-typing");
    let mut app = app(&dir);
    session::start(app.world_mut(), "Typing").expect("recording starts");
    type_hi(&mut app);
    let saved = session::stop(app.world_mut()).expect("the session is saved");
    let typed: Vec<_> = saved
        .script
        .steps
        .iter()
        .filter(|step| matches!(step, Step::Type { .. }))
        .collect();
    assert_eq!(typed, [&Step::type_text("Hi5")], "{:?}", saved.script.steps);
    assert!(
        saved.script.steps.iter().all(|step| !matches!(
            step,
            Step::Key { .. } | Step::KeyUp { .. } | Step::Tap { .. }
        )),
        "{:?}",
        saved.script.steps
    );
    let text = fs::read_to_string(&saved.path).expect("written");
    assert!(text.contains("text: \"Hi5\","), "{text}");
}

fn spawn_field(world: &mut World) {
    world.spawn((
        Name::new("Field"),
        TextInput,
        TabIndex(0),
        EditableText::new(""),
        Node {
            position_type: PositionType::Absolute,
            left: px(400),
            top: px(400),
            width: px(200),
            height: px(40),
            ..Node::default()
        },
    ));
}

fn field_value(app: &mut App) -> String {
    let mut fields = app.world_mut().query::<&EditableText>();
    fields
        .single(app.world())
        .map(|field| field.value().to_string())
        .expect("the field exists")
}

/// Records typing into the field, then replays the saved script in a fresh app.
fn replay_typing(name: &str, keys: &[(KeyCode, Key, ButtonState)], expected: &str) {
    let dir = dir(name);
    let mut app = app(&dir);
    spawn_field(app.world_mut());
    for _ in 0..2 {
        app.update();
    }
    session::start(app.world_mut(), name).expect("recording starts");
    real_move(&mut app, Vec2::new(500.0, 420.0));
    real_move(&mut app, Vec2::new(500.0, 420.0));
    real_click(&mut app);
    for (code, logical, state) in keys {
        real_key(&mut app, *code, logical.clone(), *state);
    }
    let saved = session::stop(app.world_mut()).expect("the session is saved");
    assert_eq!(field_value(&mut app), expected, "recorded");

    let scenario =
        Scenario::from_script(saved.script, &Registry::default()).expect("the script loads");
    let mut replayed = scenario.headless_app();
    spawn_field(replayed.world_mut());
    let report = scenario.run_in(&mut replayed);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(field_value(&mut replayed), expected, "replayed");
}

#[test]
fn a_recorded_word_with_its_last_letter_down_at_enter_replays_in_full() {
    let letter = |text: &str| Key::Character(text.into());
    let (down, up) = (ButtonState::Pressed, ButtonState::Released);
    replay_typing(
        "session-enter",
        &[
            (KeyCode::KeyH, letter("h"), down),
            (KeyCode::KeyE, letter("e"), down),
            (KeyCode::KeyH, letter("h"), up),
            (KeyCode::KeyL, letter("l"), down),
            (KeyCode::KeyE, letter("e"), up),
            (KeyCode::KeyL, letter("l"), up),
            (KeyCode::KeyL, letter("l"), down),
            (KeyCode::KeyO, letter("o"), down),
            (KeyCode::KeyL, letter("l"), up),
            (KeyCode::Enter, Key::Enter, down),
            (KeyCode::KeyO, letter("o"), up),
            (KeyCode::Enter, Key::Enter, up),
        ],
        "hello",
    );
}

#[test]
fn a_recorded_letter_down_at_tab_replays() {
    let (down, up) = (ButtonState::Pressed, ButtonState::Released);
    let a = || Key::Character("a".into());
    replay_typing(
        "session-tab",
        &[
            (KeyCode::KeyA, a(), down),
            (KeyCode::Tab, Key::Tab, down),
            (KeyCode::KeyA, a(), up),
            (KeyCode::Tab, Key::Tab, up),
        ],
        "a",
    );
}

#[derive(Resource, Default)]
struct Saves(u32);

fn save_on_shortcut(keys: Res<ButtonInput<KeyCode>>, mut saves: ResMut<Saves>) {
    if keys.pressed(KeyCode::ControlLeft) && keys.just_pressed(KeyCode::KeyS) {
        saves.0 += 1;
    }
}

#[test]
fn a_recorded_quick_shortcut_saves_once_when_replayed() {
    let dir = dir("session-shortcut");
    let mut app = app(&dir);
    app.init_resource::<Saves>()
        .add_systems(Update, save_on_shortcut);
    session::start(app.world_mut(), "Shortcut").expect("recording starts");
    let s = || Key::Character("s".into());
    real_key(
        &mut app,
        KeyCode::ControlLeft,
        Key::Control,
        ButtonState::Pressed,
    );
    real_key(&mut app, KeyCode::KeyS, s(), ButtonState::Pressed);
    real_key(&mut app, KeyCode::KeyS, s(), ButtonState::Released);
    real_key(
        &mut app,
        KeyCode::ControlLeft,
        Key::Control,
        ButtonState::Released,
    );
    assert_eq!(app.world().resource::<Saves>().0, 1);
    let saved = session::stop(app.world_mut()).expect("the session is saved");
    let tap = Step::tap_with(KeyCode::KeyS, Modifiers::CTRL);
    assert!(
        saved.script.steps.contains(&tap),
        "{:?}",
        saved.script.steps
    );

    let registry = Registry::default();
    let scenario = Scenario::from_script(saved.script, &registry).expect("the script loads");
    let mut replayed = scenario.headless_app();
    replayed
        .init_resource::<Saves>()
        .add_systems(Update, save_on_shortcut);
    let report = scenario.run_in(&mut replayed);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(replayed.world().resource::<Saves>().0, 1);
}

#[test]
fn a_recorded_real_tap_is_a_touch_tap_that_plays_back() {
    let dir = dir("session-touch");
    let mut app = app(&dir);
    session::start(app.world_mut(), "Touch").expect("recording starts");
    let button = button_center(&mut app, "+1");
    real_touch(&mut app, TouchPhase::Started, button);
    real_touch(&mut app, TouchPhase::Ended, button);
    for _ in 0..5 {
        app.update();
    }
    let saved = session::stop(app.world_mut()).expect("the session is saved");
    assert!(
        saved
            .script
            .steps
            .iter()
            .any(|step| matches!(step, Step::TouchTap(Target::Role { .. }))),
        "{:?}",
        saved.script.steps
    );
    let (report, count) = play(&saved.path).expect("the file plays");
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(count, 1, "playback taps the button once");
}

#[test]
fn a_played_touch_drag_records_back_with_the_same_frames() {
    let dir = dir("session-touch-drag");
    for frames in [1, 20] {
        let mut app = app(&dir);
        session::start(app.world_mut(), "Drag").expect("recording starts");
        let drag = Step::touch_drag(
            Target::screen(Vec2::new(50.0, 300.0)),
            Target::screen(Vec2::new(250.0, 300.0)),
            frames,
        );
        let report = Scenario::new("drag").step(drag.clone()).run_in(&mut app);
        assert!(report.passed(), "{:?}", report.failures());
        let saved = session::stop(app.world_mut()).expect("the session is saved");
        assert!(
            saved.script.steps.contains(&drag),
            "{:?}",
            saved.script.steps
        );
    }
}

fn spawn_scroll_area(world: &mut World) {
    world.spawn(Camera2d);
    let area = world
        .spawn((
            ScrollArea,
            Node {
                width: px(200),
                height: px(200),
                overflow: Overflow::scroll_y(),
                ..Node::default()
            },
        ))
        .id();
    world.spawn((
        Node {
            width: px(200),
            height: px(2000),
            flex_shrink: 0.0,
            ..Node::default()
        },
        ChildOf(area),
    ));
}

fn scroll_app(line_pixels: Option<f32>) -> App {
    let mut app = App::new();
    app.add_plugins(HeadlessPlugins::default().with_window_size(640, 480));
    if let Some(line_pixels) = line_pixels {
        let mut ratio = MouseScrollPixelsPerLine::default();
        *ratio = line_pixels;
        app.insert_resource(ratio);
    }
    app
}

fn scrolled(app: &mut App) -> f32 {
    let world = app.world_mut();
    let mut query = world.query_filtered::<&ScrollPosition, With<ScrollArea>>();
    query.single(world).expect("one scroll area").y
}

#[test]
fn recorded_wheel_notches_replay_to_the_same_scroll_position() {
    for (name, line_pixels, expected) in [("default", None, 500.0), ("changed", Some(40.0), 200.0)]
    {
        let dir = dir(&format!("session-wheel-{name}"));
        let mut app = scroll_app(line_pixels);
        app.add_plugins(SessionPlugin::new(&dir));
        spawn_scroll_area(app.world_mut());
        app.finish();
        app.cleanup();
        for _ in 0..3 {
            app.update();
        }
        session::start(app.world_mut(), "Five notches").expect("recording starts");
        real_move(&mut app, Vec2::new(100.0, 100.0));
        let window = primary(&mut app);
        for _ in 0..5 {
            let notch = MouseWheel {
                unit: MouseScrollUnit::Line,
                x: 0.0,
                y: -1.0,
                phase: TouchPhase::Moved,
                window,
            };
            write_window_input(&mut app, notch);
            app.update();
        }
        for _ in 0..3 {
            app.update();
        }
        let saved = session::stop(app.world_mut()).expect("the session is saved");
        let recorded = scrolled(&mut app);
        assert!((recorded - expected).abs() < 0.1, "{name}: {recorded}");

        let text = fs::read_to_string(&saved.path).expect("the file was written");
        let script = Script::from_ron(&text).expect("the file reads back");
        let scenario = Scenario::from_script(script, &Registry::default())
            .expect("the script loads")
            .setup(spawn_scroll_area);
        let mut replay = scroll_app(line_pixels);
        replay.finish();
        replay.cleanup();
        let report = scenario.run_in(&mut replay);
        assert!(report.passed(), "{name}: {:?}", report.failures());
        let replayed = scrolled(&mut replay);
        assert!((replayed - expected).abs() < 0.1, "{name}: {replayed}");
    }
}

fn finger(app: &mut App, id: u64, phase: TouchPhase, position: Vec2) {
    let window = primary(app);
    let input = TouchInput {
        phase,
        position,
        window,
        force: None,
        id,
    };
    write_window_input(app, input);
}

fn touch_steps(name: &str, touch: impl FnOnce(&mut App)) -> Vec<Step> {
    let dir = dir(name);
    let mut app = app(&dir);
    session::start(app.world_mut(), "touch").expect("starts");
    touch(&mut app);
    session::stop(app.world_mut()).expect("saved").script.steps
}

#[test]
fn a_bent_finger_path_is_recorded_through_its_corner() {
    let corner = Vec2::new(150.0, 300.0);
    let steps = touch_steps("session-touch-corner", |app| {
        real_touch(app, TouchPhase::Started, Vec2::new(50.0, 300.0));
        real_touch(app, TouchPhase::Moved, corner);
        real_touch(app, TouchPhase::Moved, Vec2::new(150.0, 400.0));
        real_touch(app, TouchPhase::Ended, Vec2::new(150.0, 400.0));
    });
    assert!(
        steps.contains(&Step::touch_move(Target::screen(corner))),
        "{steps:?}"
    );
}

#[test]
fn a_lifted_finger_is_recorded_when_it_lifts_and_not_when_the_session_stops() {
    let at = Vec2::new(500.0, 400.0);
    let steps = touch_steps("session-touch-lift", |app| {
        real_touch(app, TouchPhase::Started, at);
        real_touch(app, TouchPhase::Ended, at);
        for _ in 0..60 {
            app.update();
        }
    });
    assert!(
        steps.contains(&Step::touch_tap(Target::screen(at))),
        "{steps:?}"
    );
}

#[test]
fn a_canceled_touch_is_recorded_as_canceled() {
    let at = Vec2::new(500.0, 400.0);
    let steps = touch_steps("session-touch-cancel", |app| {
        real_touch(app, TouchPhase::Started, at);
        real_touch(app, TouchPhase::Canceled, at);
    });
    assert!(steps.contains(&Step::touch_cancel()), "{steps:?}");
}

#[test]
fn fingers_down_together_are_numbered_apart_and_each_keeps_its_own_moves() {
    let (left, right) = (Vec2::new(50.0, 300.0), Vec2::new(350.0, 300.0));
    let (low_left, low_right) = (Vec2::new(50.0, 400.0), Vec2::new(350.0, 400.0));
    let steps = touch_steps("session-two-fingers", |app| {
        finger(app, 11, TouchPhase::Started, left);
        app.update();
        finger(app, 12, TouchPhase::Started, right);
        app.update();
        finger(app, 11, TouchPhase::Moved, low_left);
        finger(app, 12, TouchPhase::Moved, low_right);
        app.update();
    });
    assert!(
        steps.contains(&Step::touch_down_with(Target::screen(right), 1)),
        "{steps:?}"
    );
    for (number, to) in [(0, low_left), (1, low_right)] {
        assert!(
            steps.contains(&Step::touch_move_with(Target::screen(to), number)),
            "{steps:?}"
        );
    }
}

#[test]
fn a_repeating_key_and_another_windows_key_are_not_recorded() {
    let dir = dir("session-key-noise");
    let mut app = app(&dir);
    let other = app.world_mut().spawn(Window::default()).id();
    session::start(app.world_mut(), "keys").expect("starts");
    let window = primary(&mut app);
    let key = |key_code, repeat, window| KeyboardInput {
        key_code,
        logical_key: Key::ArrowUp,
        state: ButtonState::Pressed,
        text: None,
        repeat,
        window,
    };
    for input in [
        key(KeyCode::ArrowUp, false, window),
        key(KeyCode::ArrowUp, true, window),
        key(KeyCode::ArrowDown, false, other),
    ] {
        write_window_input(&mut app, input);
        app.update();
    }
    let steps = session::stop(app.world_mut()).expect("saved").script.steps;
    let keys: Vec<_> = steps
        .iter()
        .filter(|step| !matches!(step, Step::Wait(_)))
        .collect();
    assert_eq!(keys, [&Step::tap(KeyCode::ArrowUp)]);
}

#[derive(Resource, Default)]
struct KeyReads(u32);

fn read_keys(mut reads: ResMut<KeyReads>, mut keys: MessageReader<KeyboardInput>) {
    reads.0 += u32::try_from(keys.read().count()).expect("a few");
}

#[test]
fn a_key_no_session_asked_for_is_left_where_it_was() {
    let dir = dir("session-keys-left");
    let mut app = app(&dir);
    app.init_resource::<KeyReads>()
        .add_systems(PreUpdate, read_keys.before(SessionSystems::Checkpoint));
    let press = |app: &mut App| {
        let a = Key::Character("a".into());
        real_key(app, KeyCode::KeyA, a, ButtonState::Pressed);
        app.update();
    };
    press(&mut app);
    assert_eq!(app.world().resource::<KeyReads>().0, 1, "with no recording");
    session::start(app.world_mut(), "keys").expect("starts");
    press(&mut app);
    assert_eq!(app.world().resource::<KeyReads>().0, 2, "while recording");
}

#[test]
fn the_checkpoint_key_in_another_window_takes_no_checkpoint() {
    let dir = dir("session-other-window-key");
    let mut app = app(&dir);
    let other = app.world_mut().spawn(Window::default()).id();
    session::start(app.world_mut(), "keys").expect("starts");
    let input = KeyboardInput {
        key_code: KeyCode::F8,
        logical_key: Key::F8,
        state: ButtonState::Pressed,
        text: None,
        repeat: false,
        window: other,
    };
    write_window_input(&mut app, input);
    app.update();
    let recorder = app.world().resource::<SessionRecorder>();
    assert_eq!(recorder.checkpoints_taken(), 0);
}

fn start_naming(app: &mut App) {
    session::start(app.world_mut(), "naming").expect("starts");
    real_key(app, KeyCode::F8, Key::F8, ButtonState::Pressed);
    real_key(app, KeyCode::F8, Key::F8, ButtonState::Released);
}

fn naming(app: &App) -> Option<String> {
    let recorder = app.world().resource::<SessionRecorder>();
    recorder.naming().map(str::to_owned)
}

#[test]
fn a_checkpoints_name_stops_growing_at_sixty_characters() {
    let dir = dir("session-long-name");
    let mut app = app(&dir);
    start_naming(&mut app);
    for _ in 0..62 {
        for state in [ButtonState::Pressed, ButtonState::Released] {
            real_key(&mut app, KeyCode::KeyA, Key::Character("a".into()), state);
        }
    }
    assert_eq!(naming(&app), Some("a".repeat(60)));
}

#[test]
fn pressing_the_mouse_button_closes_the_name_prompt_at_once() {
    let dir = dir("session-name-press");
    let mut app = app(&dir);
    real_move(&mut app, Vec2::new(500.0, 400.0));
    start_naming(&mut app);
    assert_eq!(naming(&app), Some(String::new()));
    real_button(&mut app, ButtonState::Pressed);
    assert_eq!(naming(&app), None);
}

#[test]
fn the_recorder_counts_the_checkpoints_taken() {
    let dir = dir("session-checkpoint-count");
    let mut app = app(&dir);
    let taken = |app: &App| {
        app.world()
            .resource::<SessionRecorder>()
            .checkpoints_taken()
    };
    session::start(app.world_mut(), "count").expect("starts");
    assert_eq!(taken(&app), 0);
    for expected in 1..=2 {
        session::checkpoint(app.world_mut()).expect("taken");
        assert_eq!(taken(&app), expected);
    }
}

fn frames_before_check(name: &str, step: Duration, updates: u32) -> u32 {
    let dir = dir(name);
    let mut app = app(&dir);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(step));
    session::start(app.world_mut(), "check").expect("starts");
    for _ in 0..updates {
        app.update();
    }
    let check = Check::resource::<Count>(".0").eq(7_u32);
    session::add_check(app.world_mut(), check.clone()).expect("added");
    let steps = session::stop(app.world_mut()).expect("saved").script.steps;
    let check = Step::check(check);
    let at = steps
        .iter()
        .position(|step| *step == check)
        .unwrap_or_else(|| panic!("the check is a step: {steps:?}"));
    steps[..at].iter().map(Step::frames).sum()
}

#[test]
fn a_check_added_from_code_is_a_step_in_the_frame_after_the_last_one() {
    assert_eq!(frames_before_check("session-add-check", FRAME_STEP, 30), 31);
}

#[test]
fn updates_that_come_a_little_early_still_count_as_whole_frames() {
    // Three updates and the frame the check goes in make 3.7 frames.
    let early = FRAME_STEP * 9 / 10;
    assert_eq!(frames_before_check("session-early-frames", early, 3), 4);
}

#[test]
fn a_named_checkpoint_with_nothing_in_it_makes_no_group() {
    let dir = dir("session-empty-group");
    let mut app = app(&dir);
    session::start(app.world_mut(), "groups").expect("starts");
    for name in ["first", "second"] {
        session::checkpoint_named(app.world_mut(), name).expect("taken");
    }
    let steps = session::stop(app.world_mut()).expect("saved").script.steps;
    let groups: Vec<_> = steps
        .iter()
        .filter_map(|step| match step {
            Step::Group { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(groups, ["first"], "{steps:?}");
}

#[test]
fn what_the_noise_filter_ignores_is_not_suggested_as_a_check() {
    let dir = dir("session-noise");
    let mut app = App::new();
    let hooks = SessionHooks::new().noise_filter(NoiseFilter::default().ignore("session::Count"));
    app.add_plugins((
        HeadlessPlugins::default(),
        SessionPlugin::new(&dir).with_hooks(hooks),
    ));
    app.init_resource::<Count>();
    app.finish();
    app.cleanup();
    app.update();
    session::start(app.world_mut(), "noise").expect("starts");
    app.world_mut().resource_mut::<Count>().0 = 5;
    app.update();
    let saved = session::stop(app.world_mut()).expect("saved");
    assert!(
        !saved
            .candidates
            .contains(&Check::resource::<Count>(".0").eq(5_u32)),
        "{:?}",
        saved.candidates
    );
}

#[test]
fn a_hyphen_in_a_sessions_name_stays_in_its_file_name() {
    let dir = dir("session-hyphen");
    let mut app = app(&dir);
    session::start(app.world_mut(), "A-b c").expect("starts");
    let saved = session::stop(app.world_mut()).expect("saved");
    assert_eq!(saved.path, dir.join("a-b_c.ron"));
}

fn written(path: &std::path::Path) -> Script {
    let text = fs::read_to_string(path).expect("written");
    Script::from_ron(&text).expect("reads back")
}

#[test]
fn saving_what_to_expect_rewrites_the_file_unless_it_was_edited() {
    let dir = dir("session-save-expect");
    let mut app = app(&dir);
    session::start(app.world_mut(), "expect").expect("starts");
    let mut saved = session::stop(app.world_mut()).expect("saved");
    let expect = vec![Check::resource::<Count>(".0").eq(9_u32)];

    saved.save_expect(expect.clone()).expect("rewritten");
    assert_eq!(written(&saved.path).expect, expect);

    fs::write(&saved.path, "mine").expect("edited");
    let error = saved.save_expect(Vec::new()).expect_err("left alone");
    assert!(matches!(error, SessionError::Edited { .. }), "{error}");
}

#[test]
fn a_saved_session_is_described_by_its_path_and_its_steps_inside_groups_too() {
    let dir = dir("session-describe");
    let mut app = app(&dir);
    session::start(app.world_mut(), "told").expect("starts");
    real_move(&mut app, Vec2::new(500.0, 400.0));
    session::checkpoint_named(app.world_mut(), "group").expect("taken");
    let saved = session::stop(app.world_mut()).expect("saved");
    let steps = bevy_stagecraft::flatten(&saved.script.steps).len();
    assert!(steps > saved.script.steps.len(), "{:?}", saved.script.steps);
    assert_eq!(
        saved.describe(),
        format!("Saved {} ({steps} steps)", saved.path.display())
    );
    let mut one = saved;
    one.script.steps = vec![Step::Wait(1)];
    assert_eq!(
        one.describe(),
        format!("Saved {} (1 step)", one.path.display())
    );
}

#[test]
fn a_retry_that_finds_its_own_text_at_its_path_keeps_the_path() {
    let dir = dir("session-retry-same");
    let mut app = app(&dir);
    stop_with_nowhere_to_write(&mut app, &dir, "same");
    fs::remove_file(&dir).expect("out of the way");
    let unsaved = app.world().resource::<SessionRecorder>().unsaved()[0].clone();
    unsaved.save().expect("written by hand");

    let (written, result) = app
        .world_mut()
        .resource_mut::<SessionRecorder>()
        .save_unsaved();
    result.expect("written");
    assert_eq!(written[0].path, unsaved.path);
    assert_eq!(only_scenario_in(&dir), unsaved.path);
}

#[test]
fn a_moved_session_takes_only_the_setups_files_along() {
    let dir = dir("session-moved-only");
    let mut app = app(&dir);
    fs::create_dir_all(&dir).expect("directory");
    fs::write(dir.join("unrelated.txt"), "mine").expect("written");
    session::start(app.world_mut(), "only").expect("starts");
    let mut saved = session::stop(app.world_mut()).expect("saved");

    saved.path = dir.join("elsewhere").join("only.ron");
    saved.save().expect("saved");
    assert!(dir.join("elsewhere").join("only.setup.txt").exists());
    assert!(!dir.join("elsewhere").join("unrelated.txt").exists());
}

fn refused_move(name: &str, block: impl FnOnce(&std::path::Path)) {
    let dir = dir(name);
    let mut app = app(&dir);
    session::start(app.world_mut(), "blocked").expect("starts");
    let mut saved = session::stop(app.world_mut()).expect("saved");
    let elsewhere = dir.join("elsewhere");
    fs::create_dir_all(&elsewhere).expect("directory");
    block(&elsewhere.join("blocked.setup.txt"));
    saved.path = elsewhere.join("blocked.ron");
    let error = saved.save().expect_err("the setup's file is not there");
    assert!(error.to_string().contains("cannot write"), "{error}");
    assert!(!saved.path.exists(), "no script without its setup file");
}

#[test]
fn a_directory_where_a_setup_file_should_go_refuses_the_move() {
    refused_move("session-blocked-directory", |path| {
        fs::create_dir(path).expect("in the way");
    });
}

#[cfg(unix)]
#[test]
fn a_dangling_link_where_a_setup_file_should_go_refuses_the_move() {
    refused_move("session-blocked-link", |path| {
        std::os::unix::fs::symlink("nowhere", path).expect("linked");
    });
}
