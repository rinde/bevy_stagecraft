use crate::common::*;
use crate::support::*;
use bevy::{
    input::{ButtonInput, keyboard::KeyCode},
    picking::events::PointerOver,
    prelude::*,
};
use bevy_stagecraft::{
    Check, Gallery, GalleryAction, GalleryPlugin, GalleryState, GalleryTab, HeadlessPlugins,
    NoiseFilter, Registry, Scenario, Script, Step, Target, WidgetRole,
    overlay::{OverlayPickOutline, PickHighlight},
    player::ScenarioReport,
};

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

#[test]
fn picking_a_disabled_button_while_recording_offers_disabled_and_the_recording_plays_back() {
    let dir = dir("gallery-pick-record");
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
    let row = button_center(&mut app, &format!("[+] {spelled}"));
    move_in(&mut app, second, row);
    app.update();
    app.update();
    click_in(&mut app, second);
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
    let dir = dir("gallery-pick-unchanged");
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
    press_key_in(&mut app, window, KeyCode::Escape);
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
    let add = button_center(&mut app, "Add");
    move_in(&mut app, window, add);
    app.update();
    app.update();
    click_in(&mut app, window);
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
            .any(|check| check.name == "not: Add is disabled"),
        "the picked check ran at the end: {:?}",
        report.checks
    );
}

#[test]
fn pick_mode_picks_the_button_under_the_pointer_at_a_window_scale_above_one() {
    for scale in [1.5, 2.0] {
        let mut app = app_on(
            HeadlessPlugins::default().with_scale_factor(scale),
            GalleryPlugin::new(gallery()).with_reset(reset_app),
        );
        ask(&mut app, GalleryAction::Select(FORM));
        run_until(&mut app, 100, |world| frames(world) >= 2);

        pick_button(&mut app, "Save");

        let save = button_entity(&mut app, "Save");
        assert_eq!(
            app.world().resource::<PickHighlight>().selected,
            Some(save),
            "window scale {scale}"
        );
    }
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
fn escape_in_either_window_ends_pick_mode_and_never_starts_it() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    for window in [scenarios_window(&mut app), primary(&mut app)] {
        ask(&mut app, GalleryAction::TogglePick);
        press_key_in(&mut app, window, KeyCode::Escape);
        app.update();
        assert!(!app.world().resource::<GalleryState>().is_picking());
    }
    let second = scenarios_window(&mut app);
    press_key_in(&mut app, second, KeyCode::Escape);
    app.update();
    assert!(!app.world().resource::<GalleryState>().is_picking());
}

#[test]
fn playback_that_ends_pick_mode_drops_the_line_asking_to_stop_picking() {
    for action in [
        GalleryAction::TogglePlay,
        GalleryAction::StepFrame,
        GalleryAction::StepStep,
        GalleryAction::TakeOver,
        GalleryAction::Resume,
    ] {
        let mut app = gallery_app();
        ask(&mut app, GalleryAction::Select(0));
        run_until(&mut app, 100, |world| frames(world) >= 4);
        if action == GalleryAction::Resume {
            ask(&mut app, GalleryAction::TakeOver);
        }
        ask(&mut app, GalleryAction::TogglePick);
        ask(&mut app, GalleryAction::ShowTab(GalleryTab::Trace));
        assert_eq!(
            app.world().resource::<GalleryState>().status(),
            "Stop picking to see the panel"
        );

        ask(&mut app, action.clone());

        let state = app.world().resource::<GalleryState>();
        assert!(!state.is_picking(), "{action:?}");
        assert_eq!(state.status(), "", "{action:?}");
    }
}
