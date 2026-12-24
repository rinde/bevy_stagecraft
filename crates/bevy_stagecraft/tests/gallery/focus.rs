use crate::common::*;
use crate::support::*;
use bevy::{
    input::{
        ButtonState,
        mouse::MouseButtonInput,
        touch::{TouchInput, TouchPhase},
    },
    input_focus::{InputFocus, InputFocusVisible, tab_navigation::TabIndex},
    prelude::*,
    text::EditableText,
    ui::px,
    ui_widgets::{Button, TextInput},
};
use bevy_stagecraft::{
    Check, Gallery, GalleryAction, GalleryPlugin, GalleryState, Registry, Scenario, Script, Step,
    Target, player::ScenarioReport,
};

fn spawn_field(world: &mut World) {
    world.spawn((
        AppRoot,
        TextInput,
        TabIndex(0),
        EditableText::new(""),
        Node {
            position_type: PositionType::Absolute,
            left: px(20),
            top: px(200),
            width: px(300),
            height: px(40),
            ..Node::default()
        },
    ));
}

fn typed(app: &mut App) -> String {
    app.world_mut()
        .query::<&EditableText>()
        .iter(app.world())
        .next()
        .map_or_default(|field| field.value().to_string())
}

#[test]
fn a_click_in_the_scenarios_window_leaves_the_apps_focus_to_the_typing_script() {
    let typing = Scenario::new("typing").setup(spawn_field).steps([
        Step::type_into("ab", Target::screen(Vec2::new(100.0, 220.0))),
        Step::wait(60),
        Step::type_text("cd"),
        Step::wait(3),
        Step::check(Check::shows("abcd")),
    ]);
    let mut app =
        app_with(GalleryPlugin::new(Gallery::new().group("All", [typing])).with_reset(reset_app));
    ask(&mut app, GalleryAction::Select(0));
    for _ in 0..100 {
        if typed(&mut app) == "ab" {
            break;
        }
        app.update();
    }
    assert_eq!(typed(&mut app), "ab");
    let focused = app.world().resource::<InputFocus>().get();
    assert!(focused.is_some(), "the script focused the field");
    app.world_mut().resource_mut::<InputFocusVisible>().0 = true;

    let second = scenarios_window(&mut app);
    let at = button_center(&mut app, "Loop: on");
    move_in(&mut app, second, at);
    app.update();
    app.update();
    click_in(&mut app, second);
    app.update();

    assert!(
        !app.world().resource::<GalleryState>().is_looping(),
        "clicked"
    );
    assert_eq!(app.world().resource::<InputFocus>().get(), focused);
    assert!(
        app.world().resource::<InputFocusVisible>().0,
        "the ring stays"
    );
    run_until(&mut app, 400, finished);
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(typed(&mut app), "abcd");
}

// A touch, because Bevy reads it after the mouse: the Scenarios press would hide the ring last.
#[test]
fn a_click_in_the_apps_window_with_a_touch_on_the_scenarios_window_hides_the_focus_ring() {
    let mut app = gallery_app();
    spawn_field(app.world_mut());
    app.update();
    let second = scenarios_window(&mut app);
    let at = button_center(&mut app, "Loop: on");
    let window = primary(&mut app);
    move_in(&mut app, window, Vec2::new(100.0, 220.0));
    app.update();
    app.update();
    app.world_mut().resource_mut::<InputFocusVisible>().0 = true;

    let touch = TouchInput {
        phase: TouchPhase::Started,
        position: at,
        window: second,
        force: None,
        id: 7,
    };
    write_window_input(
        &mut app,
        MouseButtonInput {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
            window,
        },
    );
    write_window_input(&mut app, touch);
    app.update();

    assert!(
        app.world().resource::<InputFocus>().get().is_some(),
        "the app's click landed on the field"
    );
    assert!(!app.world().resource::<InputFocusVisible>().0);

    write_window_input(
        &mut app,
        TouchInput {
            phase: TouchPhase::Ended,
            ..touch
        },
    );
    app.update();
    app.update();
    assert!(
        !app.world().resource::<GalleryState>().is_looping(),
        "the touch landed on the button"
    );
}

fn make_buttons_focusable(app: &mut App) {
    app.add_observer(|added: On<Add<Button>>, mut commands: Commands| {
        commands.entity(added.entity).insert(TabIndex(0));
    });
}

#[test]
fn a_recording_stopped_with_a_click_gets_no_focus_check_from_it_and_replays() {
    let dir = dir("gallery-record-focus");
    let mut app = recording_app(&dir);
    make_buttons_focusable(&mut app);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::TakeOver);
    ask(&mut app, GalleryAction::Restart);
    ask(&mut app, GalleryAction::Record);
    app.update();
    let window = primary(&mut app);
    let add = button_center(&mut app, "Add");
    move_in(&mut app, window, add);
    app.update();
    app.update();
    click_in(&mut app, window);
    app.update();
    assert!(
        app.world().resource::<InputFocus>().get().is_some(),
        "the button has focus"
    );
    bevy_stagecraft::session::checkpoint(app.world_mut()).expect("taken");

    let second = scenarios_window(&mut app);
    let stop = button_center(&mut app, "Stop recording");
    move_in(&mut app, second, stop);
    app.update();
    app.update();
    click_in(&mut app, second);
    app.update();
    assert!(!app.world().resource::<GalleryState>().is_recording());

    let text = std::fs::read_to_string(dir.join("recording.ron")).expect("written");
    assert!(!text.contains("Not(Focused"), "{text}");
    let script = Script::from_ron(&text).expect("it reads back");
    let scenario = Scenario::from_script(script, &Registry::default()).expect("the file loads");
    let mut played = scenario.headless_app();
    played.insert_resource(Resets::default());
    make_buttons_focusable(&mut played);
    let report = scenario.run_in(&mut played);
    assert!(report.passed(), "{:?}\n{text}", report.failures());
}
