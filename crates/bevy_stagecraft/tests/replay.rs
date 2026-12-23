#![allow(
    clippy::expect_used,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

mod common;

use std::fs;

use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyCode, KeyboardInput},
        mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel},
        touch::{TouchInput, TouchPhase},
    },
    input_focus::tab_navigation::{TabGroup, TabIndex, TabNavigationPlugin},
    prelude::*,
    text::EditableText,
    ui::{ScrollPosition, px},
    ui_widgets::{
        Button, ScrollArea, Slider, SliderRange, SliderThumb, SliderValue, TextInput,
        slider_self_update,
    },
};
use bevy_stagecraft::{HeadlessPlugins, Registry, Scenario, Script, SessionPlugin, Step, session};
use common::{dir, primary, real_button, real_click, real_move, write_window_input};

const WIDGET: Vec2 = Vec2::new(200.0, 120.0);

fn app() -> App {
    let mut app = App::new();
    app.add_plugins(HeadlessPlugins::default().with_window_size(640, 480));
    app
}

/// Records `drive`, plays the written file in a new app and asserts that both end up as `observe`
/// sees them. Returns that end state.
fn replayed_like_recorded<S: PartialEq + core::fmt::Debug>(
    name: &str,
    build: fn(&mut App),
    drive: impl FnOnce(&mut App),
    observe: fn(&mut App) -> S,
) -> S {
    let mut recording = app();
    recording.add_plugins(SessionPlugin::new(dir(name)));
    build(&mut recording);
    recording.finish();
    recording.cleanup();
    for _ in 0..3 {
        recording.update();
    }
    session::start(recording.world_mut(), name).expect("recording starts");
    drive(&mut recording);
    for _ in 0..3 {
        recording.update();
    }
    let saved = session::stop(recording.world_mut()).expect("the session is saved");
    let recorded = observe(&mut recording);

    let text = fs::read_to_string(&saved.path).expect("the file was written");
    let script = Script::from_ron(&text).expect("the file reads back");
    let scenario = Scenario::from_script(script, &Registry::default()).expect("the script loads");
    let mut replay = app();
    build(&mut replay);
    replay.finish();
    replay.cleanup();
    let report = scenario.run_in(&mut replay);
    assert!(report.passed(), "{:?}", report.failures());
    let steps: &[Step] = &saved.script.steps;
    assert_eq!(observe(&mut replay), recorded, "{steps:?}");
    recorded
}

#[derive(Resource, Default)]
struct Seen(Vec<String>);

fn seen(app: &mut App) -> Vec<String> {
    app.world().resource::<Seen>().0.clone()
}

fn placed(width: f32, height: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(100),
        top: px(100),
        width: px(width),
        height: px(height),
        ..Node::default()
    }
}

fn build_button(app: &mut App) {
    app.init_resource::<Seen>();
    app.world_mut().spawn(Camera2d);
    app.world_mut()
        .spawn((Button, placed(200.0, 60.0), children![Text::new("Go")]))
        .observe(|click: On<PointerClick>, mut seen: ResMut<Seen>| {
            seen.0.push(format!("{:?} {}", click.button, click.count));
        });
}

fn press_mouse(app: &mut App, button: MouseButton) {
    let window = primary(app);
    for state in [ButtonState::Pressed, ButtonState::Released] {
        let input = MouseButtonInput {
            button,
            state,
            window,
        };
        write_window_input(app, input);
        app.update();
    }
}

fn click_button(name: &str, button: MouseButton, times: u8) -> Vec<String> {
    replayed_like_recorded(
        name,
        build_button,
        |app| {
            real_move(app, WIDGET);
            real_move(app, WIDGET);
            for _ in 0..times {
                press_mouse(app, button);
                for _ in 0..5 {
                    app.update();
                }
            }
        },
        seen,
    )
}

#[test]
fn a_recorded_click_replays_as_one_click() {
    let clicks = click_button("replay-click", MouseButton::Left, 1);
    assert_eq!(clicks, ["Primary 1"]);
}

#[test]
fn a_recorded_right_click_replays_as_a_right_click() {
    let clicks = click_button("replay-right-click", MouseButton::Right, 1);
    assert_eq!(clicks, ["Secondary 1"]);
}

#[test]
fn a_recorded_double_click_replays_as_a_double_click() {
    let clicks = click_button("replay-double-click", MouseButton::Left, 2);
    assert_eq!(clicks, ["Primary 1", "Primary 2"]);
}

fn build_slider(app: &mut App) {
    app.world_mut().spawn(Camera2d);
    app.world_mut()
        .spawn((
            Slider::default(),
            SliderValue(0.0),
            SliderRange::new(0.0, 100.0),
            placed(220.0, 40.0),
            children![(
                SliderThumb,
                Node {
                    width: px(20),
                    height: px(40),
                    ..Node::default()
                }
            )],
        ))
        .observe(slider_self_update);
}

/// In whole values: a replayed path may differ from the real one by a fraction of a pixel.
fn slider_value(app: &mut App) -> f32 {
    let mut sliders = app.world_mut().query::<&SliderValue>();
    sliders.single(app.world()).expect("one slider").0.round()
}

const DRAG_FROM: Vec2 = Vec2::new(130.0, 120.0);
const DRAG_TO: Vec2 = Vec2::new(270.0, 120.0);

fn along(step: u8) -> Vec2 {
    DRAG_FROM.lerp(DRAG_TO, f32::from(step) / 10.0)
}

#[test]
fn a_recorded_slider_drag_replays_to_the_same_value() {
    let value = replayed_like_recorded(
        "replay-slider",
        build_slider,
        |app| {
            real_move(app, DRAG_FROM);
            real_button(app, ButtonState::Pressed);
            for step in 1..=10 {
                real_move(app, along(step));
            }
            real_button(app, ButtonState::Released);
        },
        slider_value,
    );
    assert!(value > 50.0, "the drag moved the slider: {value}");
}

fn finger(app: &mut App, phase: TouchPhase, position: Vec2) {
    let window = primary(app);
    let input = TouchInput {
        phase,
        position,
        window,
        force: None,
        id: 7,
    };
    write_window_input(app, input);
    app.update();
}

#[test]
fn a_recorded_touch_drag_replays_to_the_same_value() {
    let value = replayed_like_recorded(
        "replay-touch-drag",
        build_slider,
        |app| {
            finger(app, TouchPhase::Started, DRAG_FROM);
            for step in 1..=10 {
                finger(app, TouchPhase::Moved, along(step));
            }
            finger(app, TouchPhase::Ended, DRAG_TO);
        },
        slider_value,
    );
    assert!(value > 50.0, "the drag moved the slider: {value}");
}

fn build_scroll_area(app: &mut App) {
    app.world_mut().spawn(Camera2d);
    let area = app
        .world_mut()
        .spawn((
            ScrollArea,
            Node {
                overflow: Overflow::scroll_y(),
                ..placed(200.0, 200.0)
            },
        ))
        .id();
    app.world_mut().spawn((
        Node {
            width: px(200),
            height: px(2000),
            flex_shrink: 0.0,
            ..Node::default()
        },
        ChildOf(area),
    ));
}

fn scrolled(app: &mut App) -> f32 {
    let mut areas = app
        .world_mut()
        .query_filtered::<&ScrollPosition, With<ScrollArea>>();
    areas
        .single(app.world())
        .expect("one scroll area")
        .y
        .round()
}

#[test]
fn a_recorded_wheel_turn_in_pixels_replays_to_the_same_scroll_position() {
    let position = replayed_like_recorded(
        "replay-wheel-pixels",
        build_scroll_area,
        |app| {
            real_move(app, WIDGET);
            let window = primary(app);
            for _ in 0..5 {
                let turn = MouseWheel {
                    unit: MouseScrollUnit::Pixel,
                    x: 0.0,
                    y: -30.0,
                    phase: TouchPhase::Moved,
                    window,
                };
                write_window_input(app, turn);
                app.update();
            }
        },
        scrolled,
    );
    assert!((position - 150.0).abs() < 0.5, "{position}");
}

fn key(app: &mut App, key_code: KeyCode, logical_key: Key, state: ButtonState) {
    let window = primary(app);
    let text = match (&logical_key, state) {
        (Key::Character(text), ButtonState::Pressed) => Some(text.clone()),
        _ => None,
    };
    let input = KeyboardInput {
        key_code,
        logical_key,
        state,
        text,
        repeat: false,
        window,
    };
    write_window_input(app, input);
    app.update();
}

fn letter(text: &str) -> Key {
    Key::Character(text.into())
}

fn log_enter_and_tab(keys: Res<ButtonInput<KeyCode>>, mut seen: ResMut<Seen>) {
    for code in [KeyCode::Enter, KeyCode::Tab] {
        if keys.just_pressed(code) {
            seen.0.push(format!("{code:?}"));
        }
    }
}

fn build_fields(app: &mut App) {
    if !app.is_plugin_added::<TabNavigationPlugin>() {
        app.add_plugins(TabNavigationPlugin);
    }
    app.init_resource::<Seen>()
        .add_systems(Update, log_enter_and_tab);
    app.world_mut().spawn(Camera2d);
    let group = app
        .world_mut()
        .spawn((
            TabGroup::new(0),
            Node {
                flex_direction: FlexDirection::Column,
                ..placed(200.0, 100.0)
            },
        ))
        .id();
    for (order, name) in [(0, "First"), (1, "Second")] {
        app.world_mut().spawn((
            Name::new(name),
            TextInput,
            TabIndex(order),
            EditableText::new(""),
            Node {
                width: px(200),
                height: px(40),
                ..Node::default()
            },
            ChildOf(group),
        ));
    }
}

fn values(app: &mut App) -> Vec<(String, String)> {
    let mut fields = app.world_mut().query::<(&Name, &EditableText)>();
    let mut values: Vec<_> = fields
        .iter(app.world())
        .map(|(name, field)| (name.to_string(), field.value().to_string()))
        .collect();
    values.sort();
    values
}

fn fields(first: &str, second: &str) -> Vec<(String, String)> {
    vec![
        ("First".into(), first.into()),
        ("Second".into(), second.into()),
    ]
}

fn click_first_field(app: &mut App) {
    real_move(app, WIDGET);
    real_move(app, WIDGET);
    real_click(app);
}

#[test]
fn recorded_typing_with_overlapping_keys_replays_to_the_same_text() {
    let (down, up) = (ButtonState::Pressed, ButtonState::Released);
    let typed = replayed_like_recorded(
        "replay-overlap",
        build_fields,
        |app| {
            click_first_field(app);
            for (code, text, state) in [
                (KeyCode::KeyH, "h", down),
                (KeyCode::KeyE, "e", down),
                (KeyCode::KeyH, "h", up),
                (KeyCode::KeyL, "l", down),
                (KeyCode::KeyE, "e", up),
                (KeyCode::KeyL, "l", up),
                (KeyCode::KeyL, "l", down),
                (KeyCode::KeyO, "o", down),
                (KeyCode::KeyL, "l", up),
                (KeyCode::KeyO, "o", up),
            ] {
                key(app, code, letter(text), state);
            }
        },
        values,
    );
    assert_eq!(typed, fields("hello", ""));
}

#[test]
fn a_recorded_enter_and_tab_replay_as_one_of_each() {
    let (down, up) = (ButtonState::Pressed, ButtonState::Released);
    let (typed, keys) = replayed_like_recorded(
        "replay-enter-tab",
        build_fields,
        |app| {
            click_first_field(app);
            key(app, KeyCode::KeyA, letter("a"), down);
            key(app, KeyCode::Enter, Key::Enter, down);
            key(app, KeyCode::KeyA, letter("a"), up);
            key(app, KeyCode::Enter, Key::Enter, up);
            key(app, KeyCode::KeyB, letter("b"), down);
            key(app, KeyCode::Tab, Key::Tab, down);
            key(app, KeyCode::KeyB, letter("b"), up);
            key(app, KeyCode::Tab, Key::Tab, up);
            key(app, KeyCode::KeyC, letter("c"), down);
            key(app, KeyCode::KeyC, letter("c"), up);
        },
        |app| (values(app), seen(app)),
    );
    assert_eq!(typed, fields("ab", "c"));
    assert_eq!(keys, ["Enter", "Tab"]);
}

#[derive(Resource, Default)]
struct Shortcut {
    presses: u32,
    frames_held: u32,
}

fn watch_shortcut(keys: Res<ButtonInput<KeyCode>>, mut shortcut: ResMut<Shortcut>) {
    if keys.pressed(KeyCode::ControlLeft) && keys.pressed(KeyCode::KeyS) {
        shortcut.frames_held += 1;
        if keys.just_pressed(KeyCode::KeyS) {
            shortcut.presses += 1;
        }
    }
}

#[test]
fn a_recorded_held_shortcut_replays_held_as_long() {
    let (presses, frames_held) = replayed_like_recorded(
        "replay-held-shortcut",
        |app| {
            app.init_resource::<Shortcut>()
                .add_systems(Update, watch_shortcut);
            app.world_mut().spawn(Camera2d);
        },
        |app| {
            key(
                app,
                KeyCode::ControlLeft,
                Key::Control,
                ButtonState::Pressed,
            );
            key(app, KeyCode::KeyS, letter("s"), ButtonState::Pressed);
            for _ in 0..40 {
                app.update();
            }
            key(app, KeyCode::KeyS, letter("s"), ButtonState::Released);
            key(
                app,
                KeyCode::ControlLeft,
                Key::Control,
                ButtonState::Released,
            );
        },
        |app| {
            let shortcut = app.world().resource::<Shortcut>();
            (shortcut.presses, shortcut.frames_held)
        },
    );
    assert_eq!(presses, 1);
    assert!(frames_held > 40, "{frames_held}");
}
