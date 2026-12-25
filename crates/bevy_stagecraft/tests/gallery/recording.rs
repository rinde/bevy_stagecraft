use crate::common::*;
use crate::support::*;
use bevy::{
    app::AppExit,
    input::{
        ButtonInput, ButtonState,
        keyboard::{Key, KeyCode, KeyboardInput, NativeKey},
        mouse::MouseButton,
        touch::{TouchInput, TouchPhase, Touches},
    },
    prelude::*,
    ui::{Pressed, ScrollPosition},
    ui_widgets::Button,
    window::WindowResolution,
};
use bevy_stagecraft::gallery::GalleryPhase;
use bevy_stagecraft::{
    Check, Gallery, GalleryAction, GalleryPlugin, GalleryState, Modifiers, RECORDING_WINDOW_SIZE,
    Registry, Scenario, Script, SessionHooks, SessionRecorder, Step, SyntheticInput, Target,
    WidgetRole, overlay::OverlayCheckpointFlash, script::Setup, session,
};

fn count_suggestion(state: &GalleryState) -> Option<usize> {
    state
        .suggestions()?
        .entries()
        .position(|(check, _)| matches!(check, Check::Resource { path, .. } if path == "Count.0"))
}

fn suggestions_len(app: &App) -> usize {
    app.world()
        .resource::<GalleryState>()
        .suggestions()
        .map_or(0, bevy_stagecraft::Suggestions::len)
}

#[test]
fn export_writes_the_selected_scenario_as_ron_that_loads_again() {
    let dir = dir("gallery-export-test");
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

#[test]
fn export_takes_the_next_free_name_instead_of_replacing_a_file() {
    let dir = dir("gallery-export-twice");
    std::fs::create_dir_all(&dir).expect("a directory");
    std::fs::write(dir.join("add_2.ron"), "something else").expect("written");
    let mut app = app_with(
        GalleryPlugin::new(gallery())
            .with_reset(reset_app)
            .with_export_dir(&dir),
    );
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::Export);
    let first = std::fs::read_to_string(dir.join("add_2-2.ron")).expect("the next free name");
    assert!(status(&app).contains("add_2-2.ron"), "{}", status(&app));

    ask(&mut app, GalleryAction::Export);
    assert!(status(&app).contains("add_2-2.ron"), "{}", status(&app));
    assert_eq!(
        files(&dir).len(),
        2,
        "the same scenario is not written twice"
    );

    let changed = adds(2).expect_check(Check::resource::<Count>(".0").eq(2));
    app.insert_resource(Gallery::new().group("Counting", [changed]));
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::Export);
    assert!(status(&app).contains("add_2-3.ron"), "{}", status(&app));
    assert_eq!(
        files(&dir),
        [
            ("add_2-2.ron".to_owned(), first),
            (
                "add_2-3.ron".to_owned(),
                std::fs::read_to_string(dir.join("add_2-3.ron")).expect("written")
            ),
            ("add_2.ron".to_owned(), "something else".to_owned()),
        ]
    );
}

#[test]
fn export_leaves_an_entry_loaded_from_the_export_directory_until_it_is_edited() {
    let dir = scenario_dir("export-loaded");
    let ron = |steps: u16| {
        let text = Scenario::new("Recording")
            .steps([Step::wait(steps)])
            .to_ron()
            .expect("a scenario exports");
        format!("// by hand\n{text}")
    };
    std::fs::write(dir.join("recording.ron"), ron(1)).expect("written");
    std::fs::write(dir.join("recording-2.ron"), ron(2)).expect("written");
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().directory("Files", &dir, &Registry::default()))
            .with_reset(reset_app)
            .with_export_dir(&dir),
    );
    let before = files(&dir);

    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::Export);
    ask(&mut app, GalleryAction::Select(1));
    ask(&mut app, GalleryAction::Export);
    assert_eq!(files(&dir), before);
    assert!(
        status(&app).contains("recording.ron") || status(&app).contains("recording-2.ron"),
        "{}",
        status(&app)
    );

    ask(&mut app, GalleryAction::ToggleLoop);
    ask(&mut app, GalleryAction::Restart);
    spawn_app(app.world_mut());
    app.update();
    app.update();
    pick_button(&mut app, "Add");
    ask(&mut app, GalleryAction::AddPickedCheck(0));
    ask(&mut app, GalleryAction::Export);
    assert!(status(&app).contains("recording-3.ron"), "{}", status(&app));
    let after = files(&dir);
    assert_eq!(after.len(), 3);
    assert!(before.iter().all(|file| after.contains(file)), "{after:?}");
}

#[test]
fn export_leaves_an_entry_loaded_from_a_subfolder_of_the_export_directory() {
    let dir = scenario_dir("export-subfolder");
    std::fs::create_dir_all(dir.join("shop")).expect("a folder");
    let text = Scenario::new("Recording")
        .steps([Step::wait(1)])
        .to_ron()
        .expect("a scenario exports");
    std::fs::write(dir.join("shop/buy.ron"), text).expect("written");
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().directory("Files", &dir, &Registry::default()))
            .with_reset(reset_app)
            .with_export_dir(&dir),
    );
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::Export);
    assert!(status(&app).contains("buy.ron"), "{}", status(&app));
    assert!(!dir.join("recording.ron").exists());
}

#[test]
fn export_finds_the_file_that_holds_the_scenario_past_a_gap() {
    let dir = dir("gallery-export-gap");
    std::fs::create_dir_all(&dir).expect("a directory");
    let mut app = app_with(
        GalleryPlugin::new(gallery())
            .with_reset(reset_app)
            .with_export_dir(&dir),
    );
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::Export);
    for name in ["add_2-2.ron", "add_2-10.ron"] {
        std::fs::copy(dir.join("add_2.ron"), dir.join(name)).expect("copied");
    }
    std::fs::remove_file(dir.join("add_2.ron")).expect("removed");
    let before = files(&dir);

    ask(&mut app, GalleryAction::Export);
    assert_eq!(files(&dir), before);
    assert!(status(&app).contains("add_2-2.ron"), "{}", status(&app));
}

#[test]
fn export_writes_the_last_good_version_of_a_file_that_no_longer_loads() {
    let dir = scenario_dir("export-broken");
    let text = Scenario::new("Recording")
        .steps([Step::wait(1)])
        .to_ron()
        .expect("a scenario exports");
    std::fs::write(dir.join("recording.ron"), &text).expect("written");
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().directory("Files", &dir, &Registry::default()))
            .with_reset(reset_app)
            .with_export_dir(&dir),
    );
    std::fs::write(dir.join("recording.ron"), "(broken").expect("written");
    let_the_gallery_look(&mut app);

    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::Export);
    assert!(status(&app).contains("recording-2.ron"), "{}", status(&app));
    assert_eq!(
        files(&dir),
        [
            ("recording-2.ron".to_owned(), text),
            ("recording.ron".to_owned(), "(broken".to_owned()),
        ]
    );
}

fn status(app: &App) -> String {
    app.world().resource::<GalleryState>().status().to_owned()
}

fn files(dir: &std::path::Path) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = std::fs::read_dir(dir)
        .expect("a directory")
        .map(|entry| {
            let entry = entry.expect("an entry");
            (
                entry.file_name().to_string_lossy().into_owned(),
                std::fs::read_to_string(entry.path()).expect("text"),
            )
        })
        .collect();
    files.sort();
    files
}

#[test]
fn a_session_recorded_in_the_gallery_plays_back_to_the_same_end_state() {
    let dir = dir("gallery-record");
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
    let add = button_center(&mut app, "Add");
    for step in 1..=8_u8 {
        let t = f32::from(step) / 8.0;
        move_in(&mut app, window, Vec2::new(20.0, 20.0).lerp(add, t));
        app.update();
    }
    for _ in 0..3 {
        click_in(&mut app, window);
        for _ in 0..10 {
            app.update();
        }
    }
    assert_eq!(count(app.world()), 3, "the real clicks reached the app");

    let second = scenarios_window(&mut app);
    let restart = button_center(&mut app, "Step frame");
    move_in(&mut app, second, restart);
    app.update();
    app.update();
    click_in(&mut app, second);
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

#[test]
fn stopping_a_recording_lists_the_suggested_checks_and_a_click_unticks_one_in_the_file() {
    let dir = dir("gallery-record-checklist");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::Record);
    app.update();
    let window = primary(&mut app);
    let add = button_center(&mut app, "Add");
    move_in(&mut app, window, add);
    app.update();
    app.update();
    click_in(&mut app, window);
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
    let at = button_center(&mut app, &row);
    assert!(bordered(&mut app, &row), "a ticked row");
    move_in(&mut app, second, at);
    app.update();
    app.update();
    click_in(&mut app, second);
    app.update();
    assert!(!bordered(&mut app, &row.replace("[x]", "[ ]")), "unticked");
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
fn a_tick_leaves_an_edited_recording_alone_and_shows_the_check_to_paste() {
    let dir = dir("gallery-record-edited");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::Record);
    app.update();
    let window = primary(&mut app);
    let add = button_center(&mut app, "Add");
    move_in(&mut app, window, add);
    app.update();
    app.update();
    click_in(&mut app, window);
    for _ in 0..5 {
        app.update();
    }
    ask(&mut app, GalleryAction::StopRecording);
    let state = app.world().resource::<GalleryState>();
    let index = count_suggestion(state).expect("the count's change is suggested");
    let path = state
        .suggestions()
        .expect("a checklist")
        .session()
        .path
        .clone();
    let status = |app: &App| app.world().resource::<GalleryState>().status().to_owned();
    let read = || std::fs::read_to_string(&path).expect("the file");

    ask(&mut app, GalleryAction::ToggleSuggestion(index));
    let edited = format!("{}// mine\n", read());
    std::fs::write(&path, &edited).expect("edited");

    ask(&mut app, GalleryAction::ToggleSuggestion(index));
    assert_eq!(read(), edited);
    let line = status(&app);
    assert!(line.starts_with("Check not added: "), "{line}");
    assert!(line.contains("was edited"), "{line}");
    let (_, ron) = line
        .split_once("Paste into `expect`: ")
        .unwrap_or_else(|| unreachable!("{line}"));
    let pasted = Script::from_ron(&format!(
        "(format_version: 3, name: \"pasted\", steps: [], expect: [{ron}])"
    ))
    .expect("the RON reads");
    assert!(
        matches!(&pasted.expect[..], [Check::Resource { path, .. }] if path == "Count.0"),
        "{line}"
    );

    ask(&mut app, GalleryAction::ToggleSuggestion(index));
    assert_eq!(read(), edited);
    let line = status(&app);
    assert!(line.starts_with("Check not removed: "), "{line}");

    std::fs::remove_file(&path).expect("removed");
    ask(&mut app, GalleryAction::ToggleSuggestion(index));
    assert!(status(&app).starts_with("Saved"), "{}", status(&app));
    assert_eq!(
        Script::from_ron(&read()).expect("reads back").expect.len(),
        suggestions_len(&app)
    );
}

#[test]
fn a_tick_of_a_checkpoints_check_in_an_edited_recording_shows_the_step_to_paste() {
    let dir = dir("gallery-record-edited-checkpoint");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::Record);
    app.update();
    let window = primary(&mut app);
    let add = button_center(&mut app, "Add");
    move_in(&mut app, window, add);
    app.update();
    app.update();
    click_in(&mut app, window);
    for _ in 0..5 {
        app.update();
    }
    let at_checkpoint = Check::resource::<Count>(".0").eq(count(app.world()));
    session::checkpoint(app.world_mut()).expect("taken");
    app.update();
    ask(&mut app, GalleryAction::StopRecording);
    let suggestions = app.world().resource::<GalleryState>().suggestions();
    let suggestions = suggestions.expect("checklists");
    let index = suggestions
        .checkpoint_entries(0)
        .position(|(check, _)| *check == at_checkpoint)
        .expect("the count at the checkpoint is suggested there");
    let path = suggestions.session().path.clone();
    let read = || std::fs::read_to_string(&path).expect("the file");
    let toggle = GalleryAction::ToggleCheckpointSuggestion {
        checkpoint: 0,
        index,
    };
    let step = Step::check(at_checkpoint);
    let pasted = |line: &str, label: &str| {
        let (_, ron) = line
            .split_once(label)
            .unwrap_or_else(|| unreachable!("{line}"));
        Script::from_ron(&format!(
            "(format_version: 3, name: \"pasted\", steps: [{ron}])"
        ))
        .expect("the RON reads")
        .steps
    };

    ask(&mut app, toggle.clone());
    let edited = format!("{}// mine\n", read());
    std::fs::write(&path, &edited).expect("edited");

    ask(&mut app, toggle.clone());
    assert_eq!(read(), edited);
    let line = status(&app);
    assert!(line.starts_with("Check not added: "), "{line}");
    assert!(line.contains("was edited"), "{line}");
    assert_eq!(
        pasted(&line, "Paste into `steps`: "),
        core::slice::from_ref(&step),
        "{line}"
    );

    ask(&mut app, toggle);
    assert_eq!(read(), edited);
    let line = status(&app);
    assert!(line.starts_with("Check not removed: "), "{line}");
    assert_eq!(pasted(&line, "Delete from `steps`: "), [step], "{line}");
}

#[test]
fn a_checkpoint_while_recording_in_the_gallery_gets_its_own_checklist_and_a_click_unticks_it() {
    let dir = dir("gallery-record-checkpoint");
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
    let add = button_center(&mut app, "Add");
    move_in(&mut app, window, add);
    app.update();
    app.update();
    click_in(&mut app, window);
    for _ in 0..5 {
        app.update();
    }
    let start = count(app.world());

    press_key_in(&mut app, window, KeyCode::F8);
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
    click_in(&mut app, window);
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
    let row = button_center(&mut app, &format!("[x] {at_checkpoint}"));
    move_in(&mut app, second, row);
    app.update();
    app.update();
    click_in(&mut app, second);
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
    let dir = dir("gallery-record-scroll");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Record);
    for _ in 0..16 {
        session::checkpoint(app.world_mut()).expect("taken");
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
    let at = button_center(&mut app, "Checkpoint 2: nothing changed");
    let second = scenarios_window(&mut app);
    move_in(&mut app, second, at);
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
    assert!(others <= 0.0, "the catalog stayed put");
}

#[test]
fn the_gallerys_buttons_are_never_named_as_targets_in_a_recording() {
    let dir = dir("gallery-record-tooling");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Record);
    app.update();
    app.update();
    let window = primary(&mut app);
    move_in(&mut app, window, Vec2::new(30.0, 30.0));
    app.update();
    click_in(&mut app, window);
    ask(&mut app, GalleryAction::StopRecording);
    let text = std::fs::read_to_string(dir.join("recording.ron")).expect("written");
    assert!(!text.contains("Text("), "{text}");
}

#[test]
fn recording_can_be_started_and_stopped_without_the_buttons_and_reports_where_it_went() {
    let dir = dir("gallery-record-twice");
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
fn stopping_a_recording_keeps_a_scenario_exported_to_its_name_while_it_ran() {
    let dir = dir("gallery-record-export");
    let recording = Scenario::new("Recording")
        .setup(spawn_app)
        .window_size(640, 480);
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", [recording]))
            .with_reset(reset_app)
            .with_export_dir(&dir),
    );
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::Record);
    ask(&mut app, GalleryAction::Export);
    let path = dir.join("recording.ron");
    let exported = std::fs::read_to_string(&path).expect("exported");

    ask(&mut app, GalleryAction::StopRecording);
    assert_eq!(std::fs::read_to_string(&path).expect("kept"), exported);
    assert!(status(&app).contains("recording-2.ron"), "{}", status(&app));
    let session = std::fs::read_to_string(dir.join("recording-2.ron")).expect("saved");
    assert!(
        session.starts_with("// Recorded from a session"),
        "{session}"
    );
}

#[test]
fn a_recording_that_cannot_be_written_is_saved_by_retry_save() {
    let dir = dir("gallery-record-retry");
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
    let retry = button_center(&mut app, "Retry save");
    move_in(&mut app, second, retry);
    app.update();
    app.update();
    click_in(&mut app, second);
    app.update();
    assert_eq!(app.world().resource::<SessionRecorder>().unsaved(), []);
    let state = app.world().resource::<GalleryState>();
    assert!(state.suggestions().is_some(), "the checklist appears");
    assert!(state.status().starts_with("Saved"), "{}", state.status());
    assert!(path.exists());
    assert!(!retry_shown(&mut app));
}

fn stop_with_nowhere_to_write(app: &mut App, dir: &std::path::Path, name: &str) {
    session::start(app.world_mut(), name).expect("starts");
    drop(std::fs::remove_dir_all(dir));
    std::fs::write(dir, "in the way").expect("a file where the directory was");
    session::stop(app.world_mut()).expect_err("nowhere to write");
    std::fs::remove_file(dir).expect("out of the way");
}

#[test]
fn retry_save_names_every_file_it_wrote() {
    for recording in [false, true] {
        let dir = dir(&format!("gallery-record-retry-several-{recording}"));
        let mut app = recording_app(&dir);
        stop_with_nowhere_to_write(&mut app, &dir, "older");
        stop_with_nowhere_to_write(&mut app, &dir, "newer");
        std::fs::create_dir_all(&dir).expect("a directory");
        std::fs::write(dir.join("older.ron"), "mine").expect("written");
        if recording {
            ask(&mut app, GalleryAction::Record);
        }

        ask(&mut app, GalleryAction::RetrySave);
        let status = status(&app);
        for name in ["older-2.ron", "newer.ron"] {
            assert!(dir.join(name).exists(), "{name}");
            assert!(status.contains(name), "{status}");
        }
    }
}

#[test]
fn retry_save_names_the_files_it_wrote_when_another_still_fails() {
    let dir = dir("gallery-record-retry-partly");
    let mut app = recording_app(&dir);
    // Its file name is as long as one may be, so a numbered one cannot be written.
    let long = "n".repeat(251);
    stop_with_nowhere_to_write(&mut app, &dir, "older");
    stop_with_nowhere_to_write(&mut app, &dir, &long);
    std::fs::create_dir_all(&dir).expect("a directory");
    std::fs::write(dir.join(format!("{long}.ron")), "mine").expect("written");

    ask(&mut app, GalleryAction::RetrySave);
    let status = status(&app);
    assert!(status.contains("Retry save"), "{status}");
    assert!(status.contains("older.ron"), "{status}");
}

#[test]
fn a_tick_that_ends_the_name_prompt_leaves_the_written_files_on_screen() {
    let dir = dir("gallery-record-tick-names-files");
    let mut app = recording_app(&dir);
    stop_with_nowhere_to_write(&mut app, &dir, "older");
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::Record);
    app.update();
    let window = primary(&mut app);
    let add = button_center(&mut app, "Add");
    move_in(&mut app, window, add);
    app.update();
    app.update();
    click_in(&mut app, window);
    for _ in 0..5 {
        app.update();
    }
    drop(std::fs::remove_dir_all(&dir));
    std::fs::write(&dir, "in the way").expect("a file where the directory was");
    ask(&mut app, GalleryAction::StopRecording);
    std::fs::remove_file(&dir).expect("out of the way");
    ask(&mut app, GalleryAction::RetrySave);

    let state = app.world().resource::<GalleryState>();
    let index = count_suggestion(state).expect("the count's change is suggested");
    let suggestions = state.suggestions().expect("a checklist");
    let (check, _) = suggestions.entries().nth(index).expect("listed");
    let row = format!("[x] {check}");
    let saved = format!("Saved {}", suggestions.session().path.display());
    let older = format!("Also saved {}", dir.join("older.ron").display());
    let naming = |app: &App| {
        app.world()
            .resource::<SessionRecorder>()
            .naming_recording()
            .is_some()
    };
    assert!(naming(&app), "the prompt is open");

    let second = scenarios_window(&mut app);
    // The panels are sized from the previous frame's layout.
    app.update();
    let at = button_center(&mut app, &row);
    move_in(&mut app, second, at);
    app.update();
    app.update();
    click_in(&mut app, second);
    app.update();

    assert!(!naming(&app), "the press ended the prompt");
    assert!(shows(&mut app, &row.replace("[x]", "[ ]")), "unticked");
    for line in [saved, older] {
        assert!(shows(&mut app, &line), "{line}: {:?}", texts(&mut app));
    }
}

#[test]
fn a_failing_capture_leaves_the_gallery_as_it_was() {
    let dir = dir("gallery-record-fails");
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
fn only_a_recording_that_starts_releases_what_the_script_holds() {
    let held = Scenario::new("held")
        .setup(spawn_app)
        .window_size(640, 480)
        .steps([
            Step::Key {
                key: KeyCode::ShiftLeft,
                modifiers: Modifiers::NONE,
            },
            Step::move_to(Target::text("Add")),
            Step::press(),
            Step::touch_down(Target::text("Add")),
            Step::wait(100),
        ]);
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("Held", [held]))
            .with_reset(reset_app)
            .with_export_dir(dir("gallery-record-held")),
    );
    let holding = |app: &App| {
        let world = app.world();
        [
            world
                .resource::<ButtonInput<KeyCode>>()
                .pressed(KeyCode::ShiftLeft),
            world
                .resource::<ButtonInput<MouseButton>>()
                .pressed(MouseButton::Left),
            world.resource::<Touches>().iter().next().is_some(),
        ]
    };
    app.insert_resource(CaptureFails);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 8);
    assert_eq!(holding(&app), [true; 3]);

    ask(&mut app, GalleryAction::Record);
    app.update();
    assert!(status(&app).contains("Cannot record"), "{}", status(&app));
    assert_eq!(holding(&app), [true; 3]);

    app.world_mut().remove_resource::<CaptureFails>();
    ask(&mut app, GalleryAction::Record);
    app.update();
    app.update();
    assert!(app.world().resource::<GalleryState>().is_recording());
    assert_eq!(holding(&app), [false; 3]);

    ask(&mut app, GalleryAction::StopRecording);
    app.update();
    let steps = app
        .world()
        .resource::<GalleryState>()
        .suggestions()
        .expect("the recording was saved")
        .session()
        .script
        .steps
        .clone();
    assert!(
        steps.iter().all(|step| matches!(step, Step::Wait(_))),
        "{steps:?}"
    );
}

#[test]
fn a_recording_started_while_the_script_holds_a_widget_replays() {
    let finger = Step::touch_down(Target::text("Add"));
    for (name, holds) in [
        ("button", vec![Step::press()]),
        ("finger", vec![finger.clone()]),
        ("both", vec![Step::press(), finger]),
    ] {
        let mut steps = vec![Step::move_to(Target::text("Add"))];
        steps.extend(holds);
        steps.push(Step::wait(100));
        let held = Scenario::new("held")
            .setup(spawn_app)
            .window_size(640, 480)
            .steps(steps);
        let dir = dir(&format!("gallery-record-held-{name}"));
        let mut app = app_with(
            GalleryPlugin::new(Gallery::new().group("Held", [held]))
                .with_reset(reset_app)
                .with_export_dir(&dir),
        );
        ask(&mut app, GalleryAction::Select(0));
        run_until(&mut app, 100, |world| frames(world) >= 8);

        ask(&mut app, GalleryAction::Record);
        app.update();
        app.update();
        assert!(status(&app).contains("Recording:"), "{}", status(&app));
        assert_eq!(count(app.world()), 0, "{name}: nothing was clicked");
        ask(&mut app, GalleryAction::StopRecording);

        let text = std::fs::read_to_string(dir.join("recording.ron")).expect("written");
        let replay = Scenario::from_ron(&text).expect("it loads again");
        let report = replay.run_in(&mut replay.headless_app());
        assert!(report.passed(), "{name}: {report:?}\n{text}");
    }
}

#[derive(Resource, Default)]
struct Ended {
    clicks: u32,
    drags: u32,
    cancels: u32,
}

#[test]
fn starting_a_recording_cancels_what_the_mouse_holds() {
    for action in [GalleryAction::Record, GalleryAction::NewEmpty] {
        for drag in [false, true] {
            let case = format!("{action:?} drag={drag}");
            let mut app = recording_app(&dir(&format!("gallery-record-cancels-{drag}")));
            app.init_resource::<Ended>();
            ask(&mut app, GalleryAction::Select(1));
            run_until(&mut app, 200, finished);
            // Outside `AppRoot`, so it survives the reset.
            let widget = app
                .world_mut()
                .spawn((
                    Button,
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(400),
                        top: px(300),
                        width: px(100),
                        height: px(100),
                        ..Node::default()
                    },
                ))
                .observe(|_: On<PointerClick>, mut ended: ResMut<Ended>| ended.clicks += 1)
                .observe(|_: On<PointerDragEnd>, mut ended: ResMut<Ended>| ended.drags += 1)
                .observe(|_: On<PointerCancel>, mut ended: ResMut<Ended>| ended.cancels += 1)
                .id();
            ask(&mut app, GalleryAction::TakeOver);
            app.update();
            let move_to = |app: &mut App, at| {
                app.world_mut()
                    .resource_mut::<SyntheticInput>()
                    .move_cursor(at);
                app.update();
                app.update();
            };
            move_to(&mut app, Vec2::new(450.0, 350.0));
            app.world_mut()
                .resource_mut::<SyntheticInput>()
                .press_button(MouseButton::Left);
            app.update();
            if drag {
                move_to(&mut app, Vec2::new(600.0, 350.0));
            }
            assert!(app.world().get::<Pressed>(widget).is_some(), "{case}");

            ask(&mut app, action.clone());
            app.update();
            app.update();
            let ended = app.world().resource::<Ended>();
            assert_eq!(
                (ended.clicks, ended.drags, ended.cancels),
                (0, 0, 1),
                "{case}"
            );
            assert!(app.world().get::<Pressed>(widget).is_none(), "{case}");
            assert!(
                !app.world()
                    .resource::<ButtonInput<MouseButton>>()
                    .pressed(MouseButton::Left),
                "{case}"
            );
        }
    }
}

#[derive(Resource, Default)]
struct Outs(u32);

#[test]
fn starting_a_recording_leaves_the_hover_of_a_pointer_that_presses_nothing() {
    let over = Scenario::new("over")
        .setup(spawn_app)
        .window_size(640, 480)
        .steps([Step::move_to(Target::text("Add")), Step::wait(100)]);
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("Held", [over]))
            .with_reset(reset_app)
            .with_export_dir(dir("gallery-record-hover")),
    );
    app.init_resource::<Outs>()
        .add_observer(|_: On<PointerOut>, mut outs: ResMut<Outs>| outs.0 += 1);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 8);
    let before = app.world().resource::<Outs>().0;

    ask(&mut app, GalleryAction::Record);
    app.update();
    app.update();
    assert_eq!(app.world().resource::<Outs>().0, before);
}

#[test]
fn new_from_the_current_state_records_what_is_on_screen_and_keeps_it() {
    let dir = dir("gallery-new-current");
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
    let dir = dir("gallery-new-empty");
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
    let dir = dir("gallery-new-refused");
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
    let button = button_center(&mut app, "New: empty world");
    move_in(&mut app, second, button);
    app.update();
    app.update();
    click_in(&mut app, second);
    app.update();
    assert!(app.world().resource::<GalleryState>().is_recording());
}

#[test]
fn save_as_setup_while_recording_writes_the_apps_own_setup() {
    let dir = dir("gallery-save-own");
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
    let dir = dir("gallery-save-scene");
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
    let dir = dir("gallery-save-playing");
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
    let dir = dir("gallery-save-fails");
    let mut app = recording_app(&dir);
    app.world_mut().insert_resource(CaptureFails);
    ask(&mut app, GalleryAction::SaveAsSetup);
    let status = app.world().resource::<GalleryState>().status().to_owned();
    assert!(status.contains("Save as setup failed"), "{status}");
    assert!(status.contains("no way to save this app"), "{status}");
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

/// Watches its export directory, so what is recorded is listed.
fn listing_app(dir: &std::path::Path) -> App {
    app_with(
        GalleryPlugin::new(Gallery::new().directory("Files", dir, &Registry::default()))
            .with_reset(reset_app)
            .with_export_dir(dir),
    )
}

fn type_in(app: &mut App, window: Entity, key_code: KeyCode, text: Option<&str>) {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        write_window_input(
            app,
            KeyboardInput {
                key_code,
                logical_key: Key::Unidentified(NativeKey::Unidentified),
                state,
                text: text.map(Into::into).filter(|_| state.is_pressed()),
                repeat: false,
                window,
            },
        );
        app.update();
    }
}

fn record_one(app: &mut App) {
    ask(app, GalleryAction::Record);
    ask(app, GalleryAction::StopRecording);
}

fn name_in(path: &std::path::Path) -> String {
    let text = std::fs::read_to_string(path).expect("the file was written");
    Script::from_ron(&text).expect("it reads back").name
}

fn look_at_the_files(app: &mut App) {
    let_the_gallery_look(app);
    app.update();
}

#[test]
fn a_stopped_recording_takes_the_typed_name_in_the_list_and_in_the_file() {
    let dir = scenario_dir("record-named");
    let mut app = listing_app(&dir);
    ask(&mut app, GalleryAction::NewEmpty);
    app.world_mut().resource_mut::<Count>().0 = 7;
    ask(&mut app, GalleryAction::StopRecording);
    let path = dir.join("recording.ron");
    assert_eq!(
        name_in(&path),
        "Recording",
        "saved before the name is typed"
    );
    let prompt = "Name the recording (Enter keeps, Esc skips): _";
    assert!(shows(&mut app, prompt), "{:?}", texts(&mut app));

    let second = scenarios_window(&mut app);
    type_in(&mut app, second, KeyCode::KeyA, Some("a"));
    type_in(&mut app, second, KeyCode::Space, Some(" "));
    let window = primary(&mut app);
    type_in(&mut app, window, KeyCode::KeyB, Some("bc"));
    type_in(&mut app, window, KeyCode::Backspace, None);
    assert!(
        app.world()
            .resource::<ButtonInput<KeyCode>>()
            .get_just_released()
            .next()
            .is_none(),
        "the app sees nothing of the name"
    );
    type_in(&mut app, second, KeyCode::Enter, None);

    assert_eq!(name_in(&path), "a b");
    assert!(!shows(&mut app, prompt));
    assert!(status(&app).starts_with("Saved"), "{}", status(&app));
    look_at_the_files(&mut app);
    assert!(shows(&mut app, "a b"), "{:?}", texts(&mut app));

    let index = count_suggestion(app.world().resource::<GalleryState>())
        .expect("the count's change is suggested");
    let before = std::fs::read_to_string(&path).expect("written");
    ask(&mut app, GalleryAction::ToggleSuggestion(index));
    let after = std::fs::read_to_string(&path).expect("written");
    assert_ne!(before, after, "the tick rewrote the file");
    assert_eq!(name_in(&path), "a b", "a tick keeps the name");
}

#[test]
fn recordings_without_a_name_are_told_apart_by_their_files() {
    let dir = scenario_dir("record-unnamed");
    let mut app = listing_app(&dir);
    record_one(&mut app);
    look_at_the_files(&mut app);
    assert!(shows(&mut app, "Recording"), "one needs no file name");

    let second = scenarios_window(&mut app);
    type_in(&mut app, second, KeyCode::KeyA, Some("dropped"));
    type_in(&mut app, second, KeyCode::Escape, None);
    record_one(&mut app);
    type_in(&mut app, second, KeyCode::Space, Some(" "));
    type_in(&mut app, second, KeyCode::Enter, None);
    look_at_the_files(&mut app);

    assert_eq!(name_in(&dir.join("recording-2.ron")), "Recording");
    for wanted in ["Recording (recording.ron)", "Recording (recording-2.ron)"] {
        assert!(shows(&mut app, wanted), "{wanted}: {:?}", texts(&mut app));
    }
}

#[test]
fn a_click_or_another_request_ends_the_name_prompt_and_keeps_what_was_typed() {
    let dir = scenario_dir("record-named-click");
    let mut app = recording_app(&dir);
    record_one(&mut app);
    let second = scenarios_window(&mut app);
    type_in(&mut app, second, KeyCode::KeyA, Some("clicked"));
    let window = primary(&mut app);
    move_in(&mut app, window, Vec2::new(30.0, 30.0));
    app.update();
    click_in(&mut app, window);
    app.update();
    assert_eq!(name_in(&dir.join("recording.ron")), "clicked");

    record_one(&mut app);
    type_in(&mut app, second, KeyCode::KeyA, Some("asked"));
    ask(&mut app, GalleryAction::Record);
    assert_eq!(name_in(&dir.join("recording-2.ron")), "asked");
    assert!(app.world().resource::<GalleryState>().is_recording());
}

#[test]
fn an_exit_during_the_name_prompt_keeps_what_was_typed() {
    let dir = scenario_dir("record-named-exit");
    let mut app = recording_app(&dir);
    record_one(&mut app);
    let second = scenarios_window(&mut app);
    type_in(&mut app, second, KeyCode::KeyA, Some("closing"));
    app.world_mut().write_message(AppExit::Success);
    app.update();
    assert_eq!(name_in(&dir.join("recording.ron")), "closing");
}

#[test]
fn a_recording_saved_by_retry_save_can_still_be_named() {
    let dir = dir("gallery-record-retry-named");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Record);
    drop(std::fs::remove_dir_all(&dir));
    std::fs::write(&dir, "in the way").expect("a file where the directory was");
    ask(&mut app, GalleryAction::StopRecording);
    std::fs::remove_file(&dir).expect("out of the way");
    ask(&mut app, GalleryAction::RetrySave);
    let second = scenarios_window(&mut app);
    type_in(&mut app, second, KeyCode::KeyA, Some("late"));
    type_in(&mut app, second, KeyCode::NumpadEnter, None);
    assert_eq!(name_in(&dir.join("recording.ron")), "late");
}

#[test]
fn an_app_that_turns_names_off_is_not_asked_to_name_a_recording() {
    let dir = dir("gallery-record-no-names");
    let mut app = app_with(
        GalleryPlugin::new(gallery())
            .with_reset(reset_app)
            .with_export_dir(&dir)
            .with_session_hooks(SessionHooks::new().checkpoint_names(false)),
    );
    record_one(&mut app);
    let recorder = app.world().resource::<SessionRecorder>();
    assert_eq!(recorder.naming_recording(), None);
}

#[test]
fn retry_save_while_a_script_plays_pauses_it_so_it_does_not_type_the_name() {
    let dir = dir("gallery-record-retry-playing");
    let typing = Scenario::new("typing")
        .setup(spawn_app)
        .window_size(640, 480)
        .steps([Step::wait(30), Step::type_text("aaa"), Step::wait(5)]);
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", [typing]))
            .with_reset(reset_app)
            .with_export_dir(&dir),
    );
    ask(&mut app, GalleryAction::Record);
    drop(std::fs::remove_dir_all(&dir));
    std::fs::write(&dir, "in the way").expect("a file where the directory was");
    ask(&mut app, GalleryAction::StopRecording);
    std::fs::remove_file(&dir).expect("out of the way");
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);

    ask(&mut app, GalleryAction::RetrySave);
    for _ in 0..60 {
        app.update();
    }
    assert!(!app.world().resource::<GalleryState>().is_playing());
    let recorder = app.world().resource::<SessionRecorder>();
    assert_eq!(recorder.naming_recording(), Some(""));

    let second = scenarios_window(&mut app);
    type_in(&mut app, second, KeyCode::KeyA, Some("mine"));
    type_in(&mut app, second, KeyCode::Enter, None);
    assert_eq!(name_in(&dir.join("recording.ron")), "mine");
}

#[test]
fn a_name_for_a_file_edited_meanwhile_is_shown_to_paste_instead() {
    let dir = dir("gallery-record-named-edited");
    let mut app = recording_app(&dir);
    record_one(&mut app);
    let path = dir.join("recording.ron");
    let edited = format!(
        "{}// mine\n",
        std::fs::read_to_string(&path).expect("written")
    );
    std::fs::write(&path, &edited).expect("edited");
    let second = scenarios_window(&mut app);
    type_in(&mut app, second, KeyCode::KeyA, Some("late"));
    type_in(&mut app, second, KeyCode::Enter, None);

    assert_eq!(std::fs::read_to_string(&path).expect("kept"), edited);
    let line = status(&app);
    assert!(line.starts_with("Name not saved: "), "{line}");
    assert!(line.ends_with("Paste into `name`: \"late\""), "{line}");
}

/// Counts each way the app can learn of a release.
fn count_releases(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut touches: MessageReader<TouchInput>,
    mut count: ResMut<Count>,
) {
    let fingers = touches
        .read()
        .filter(|touch| matches!(touch.phase, TouchPhase::Canceled))
        .count();
    let released = usize::from(keys.just_released(KeyCode::KeyA))
        + usize::from(buttons.just_released(MouseButton::Left))
        + fingers;
    if released > 0 {
        count.0 += u32::try_from(released).expect("a few");
    }
}

fn holding_app(name: &str, holds: Vec<Step>) -> (App, std::path::PathBuf) {
    let mut steps = vec![Step::move_to(Target::text("Add"))];
    steps.extend(holds);
    steps.push(Step::wait(100));
    let held = Scenario::new("held")
        .setup(spawn_app)
        .window_size(640, 480)
        .steps(steps);
    let dir = dir(name);
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("Held", [held]))
            .with_reset(reset_app)
            .with_export_dir(&dir),
    );
    app.add_systems(Update, count_releases)
        .add_observer(|_: On<PointerCancel>, mut count: ResMut<Count>| count.0 += 1);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 8);
    (app, dir)
}

const fn key_a_down() -> Step {
    Step::Key {
        key: KeyCode::KeyA,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn a_recording_starts_after_the_app_has_acted_on_the_release() {
    for (name, holds) in [
        ("key", key_a_down()),
        ("button", Step::press()),
        ("finger", Step::touch_down(Target::text("Add"))),
    ] {
        let (mut app, dir) = holding_app(&format!("gallery-record-release-{name}"), vec![holds]);
        assert_eq!(count(app.world()), 0, "{name}");

        ask(&mut app, GalleryAction::Record);
        app.update();
        app.update();
        let released = count(app.world());
        assert!(released > 0, "{name}: the app acted on the release");
        app.update();
        ask(&mut app, GalleryAction::StopRecording);
        assert_eq!(count(app.world()), released, "{name}");

        let text = std::fs::read_to_string(dir.join("recording.ron")).expect("written");
        assert!(
            text.contains(&format!("count:{released},")),
            "{name}: {text}"
        );
        let replay = Scenario::from_ron(&text).expect("it loads again");
        let report = replay.run_in(&mut replay.headless_app());
        assert!(report.passed(), "{name}: {report:?}\n{text}");
    }
}

#[test]
fn a_recording_that_waits_for_a_release_cannot_be_stopped_yet() {
    let (mut app, _) = holding_app("gallery-record-release-stop", vec![key_a_down()]);
    ask(&mut app, GalleryAction::Record);
    ask(&mut app, GalleryAction::StopRecording);
    assert_eq!(status(&app), "Wait for the recording to start");
    app.update();
    assert!(app.world().resource::<GalleryState>().is_recording());
    assert!(status(&app).contains("Recording:"), "{}", status(&app));
}

#[test]
fn a_release_that_leaves_the_app_without_a_setup_ends_the_recording() {
    let (mut app, _) = holding_app("gallery-record-release-fails", vec![key_a_down()]);
    app.add_systems(
        Update,
        |keys: Res<ButtonInput<KeyCode>>, mut commands: Commands| {
            if keys.just_released(KeyCode::KeyA) {
                commands.insert_resource(CaptureFails);
            }
        },
    );
    ask(&mut app, GalleryAction::Record);
    app.update();
    app.update();
    assert!(!app.world().resource::<SessionRecorder>().is_recording());
    assert!(status(&app).contains("Cannot record"), "{}", status(&app));
}

#[test]
fn an_empty_world_is_reset_after_the_app_has_acted_on_the_release() {
    let (mut app, _) = holding_app("gallery-new-release", vec![key_a_down()]);
    let resets = app.world().resource::<Resets>().0;

    ask(&mut app, GalleryAction::NewEmpty);
    app.update();
    assert_eq!(app.world().resource::<Resets>().0, resets);
    assert_eq!(count(app.world()), 1, "released in the scenario's world");
    app.update();
    assert_eq!(app.world().resource::<Resets>().0, resets + 1);
    assert!(app.world().resource::<GalleryState>().is_recording());
    app.update();
    app.update();
    assert_eq!(
        count(app.world()),
        0,
        "nothing was released after the reset"
    );
}
