#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

mod common;

use bevy::{
    input::{
        ButtonState,
        keyboard::{KeyboardFocusLost, KeyboardInput},
    },
    input_focus::{FocusCause, FocusedInput, InputFocus, tab_navigation::TabIndex},
    prelude::*,
    text::EditableText,
    ui::px,
    ui_widgets::TextInput,
};
use bevy_stagecraft::{Modifiers, Outcome, Scenario, Step, Target, keystroke};
use common::headless_app;

#[derive(Resource, Default)]
struct Typed(String);

fn spawn_fields(world: &mut World) {
    world.spawn(Camera2d);
    for (name, top) in [("First", 20), ("Second", 120)] {
        world.spawn((
            Name::new(name),
            // Click focus needs a `TabIndex` and `TextInput`; `EditableText` only
            // holds the text.
            TextInput,
            TabIndex(0),
            EditableText::new(""),
            Node {
                position_type: PositionType::Absolute,
                left: px(20),
                top: px(top),
                width: px(300),
                height: px(40),
                ..Node::default()
            },
        ));
    }
}

fn value_of(app: &mut App, name: &str) -> String {
    let mut query = app.world_mut().query::<(&Name, &EditableText)>();
    query
        .iter(app.world())
        .find(|(field, _)| field.as_str() == name)
        .map(|(_, text)| text.value().to_string())
        .expect("the field exists")
}

fn run(scenario: Scenario) -> (bevy_stagecraft::ScenarioReport, App) {
    let mut app = headless_app();
    let report = scenario.setup(spawn_fields).run_in(&mut app);
    (report, app)
}

#[test]
fn typing_into_a_text_field_ends_with_exactly_that_text() {
    let (report, mut app) = run(Scenario::new("type").steps([
        Step::move_to(Target::name("First")),
        Step::click(),
        Step::type_text("Alpha"),
        Step::wait(2),
    ]));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "First"), "Alpha");
}

#[test]
fn typing_with_a_target_clicks_it_first() {
    let (report, mut app) = run(Scenario::new("type into").steps([
        Step::type_into("one", Target::name("First")),
        Step::type_into("two", Target::name("Second")),
        Step::wait(2),
    ]));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "First"), "one");
    assert_eq!(value_of(&mut app, "Second"), "two");
}

#[test]
fn typing_without_a_target_goes_to_the_focused_field() {
    let (report, mut app) = run(Scenario::new("type focused").steps([
        Step::type_into("ab", Target::name("Second")),
        Step::type_text("cd"),
        Step::wait(2),
    ]));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "Second"), "abcd");
    assert_eq!(value_of(&mut app, "First"), "");
}

#[test]
fn capitals_digits_symbols_and_spaces_are_typed_as_written() {
    let text = "Hello, World! 42 + (x) = \"y\"? #a_b-c/d\\e";
    let (report, mut app) =
        run(Scenario::new("mixed")
            .steps([Step::type_into(text, Target::name("First")), Step::wait(2)]));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "First"), text);
}

#[test]
fn typing_adds_shift_only_where_the_character_needs_it() {
    assert!(keystroke('A').shift);
    assert!(keystroke('!').shift);
    assert!(!keystroke('a').shift);
    assert!(!keystroke('7').shift);
    assert!(!keystroke(' ').shift);
    assert_eq!(keystroke('A').key, keystroke('a').key);
    assert_eq!(keystroke('!').key, keystroke('1').key);
}

#[test]
fn shift_is_released_after_typing() {
    let (report, app) = run(Scenario::new("shift")
        .steps([Step::type_into("ABC", Target::name("First")), Step::wait(2)]));
    assert!(report.passed(), "{:?}", report.failures());
    let keys = app
        .world()
        .resource::<ButtonInput<bevy::input::keyboard::Key>>();
    assert!(!keys.pressed(bevy::input::keyboard::Key::Shift));
}

#[test]
fn typing_with_nothing_focused_does_not_fail_and_types_nowhere() {
    let (report, mut app) =
        run(Scenario::new("nowhere").steps([Step::type_text("lost"), Step::wait(2)]));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "First"), "");
}

#[test]
fn typing_into_a_missing_target_fails_naming_it() {
    let (report, _app) =
        run(Scenario::new("missing")
            .steps([Step::type_into("x", Target::name("Nope")), Step::wait(1)]));
    assert!(!report.passed());
    let failures = report.failures();
    assert!(
        failures.iter().any(|failure| failure.contains("Nope")),
        "{failures:?}"
    );
    assert!(matches!(report.steps[0].outcome, Outcome::Fail(_)));
}

#[test]
fn an_observer_on_keyboard_input_receives_one_event_per_character() {
    let mut app = headless_app();
    app.init_resource::<Typed>();
    let report = Scenario::new("observer")
        .setup(|world| {
            world.spawn(Camera2d);
            let field = world
                .spawn((
                    Name::new("Plain"),
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(20),
                        top: px(20),
                        width: px(300),
                        height: px(40),
                        ..Node::default()
                    },
                ))
                .observe(
                    |input: On<FocusedInput<KeyboardInput>>, mut typed: ResMut<Typed>| {
                        if input.input.state.is_pressed()
                            && let Some(text) = &input.input.text
                        {
                            typed.0.push_str(text);
                        }
                    },
                )
                .id();
            world
                .resource_mut::<InputFocus>()
                .set(field, FocusCause::Navigated);
        })
        .steps([Step::type_text("Hi there, 5!"), Step::wait(2)])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(app.world().resource::<Typed>().0, "Hi there, 5!");
}

#[test]
fn tapping_backspace_deletes_the_character_before_the_cursor() {
    let (report, mut app) = run(Scenario::new("backspace").steps([
        Step::type_into("Alpha", Target::name("First")),
        Step::tap(KeyCode::Backspace),
        Step::tap(KeyCode::Backspace),
        Step::wait(2),
    ]));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "First"), "Alp");
}

#[test]
fn tapping_delete_removes_the_character_after_the_cursor() {
    let (report, mut app) = run(Scenario::new("delete").steps([
        Step::type_into("Alpha", Target::name("First")),
        Step::tap(KeyCode::Home),
        Step::tap(KeyCode::Delete),
        Step::wait(2),
    ]));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "First"), "lpha");
}

#[test]
fn tapping_control_backspace_deletes_the_word() {
    let (report, mut app) = run(Scenario::new("delete word").steps([
        Step::type_into("one two", Target::name("First")),
        Step::tap_with(KeyCode::Backspace, Modifiers::CTRL),
        Step::wait(2),
    ]));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "First"), "one ");
}

#[test]
fn tapping_shift_arrow_selects() {
    let (report, mut app) = run(Scenario::new("select").steps([
        Step::type_into("Alpha", Target::name("First")),
        Step::tap_with(KeyCode::ArrowLeft, Modifiers::SHIFT),
        Step::tap_with(KeyCode::ArrowLeft, Modifiers::SHIFT),
        Step::type_text("X"),
        Step::wait(2),
    ]));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "First"), "AlpX");
}

#[test]
fn a_tapped_shortcut_is_seen_held_once() {
    #[derive(Resource, Default)]
    struct Saves(u32);

    fn save(keys: Res<ButtonInput<KeyCode>>, mut saves: ResMut<Saves>) {
        if keys.pressed(KeyCode::ControlLeft) && keys.just_pressed(KeyCode::KeyS) {
            saves.0 += 1;
        }
    }

    let mut app = headless_app();
    app.init_resource::<Saves>().add_systems(Update, save);
    let report = Scenario::new("shortcut")
        .setup(spawn_fields)
        .steps([
            Step::tap_with(KeyCode::KeyS, Modifiers::CTRL),
            Step::wait(2),
        ])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(app.world().resource::<Saves>().0, 1);
    let keys = app.world().resource::<ButtonInput<KeyCode>>();
    assert_eq!(keys.get_pressed().next(), None);
}

#[derive(Resource, Default)]
struct ShiftAtEnter(Vec<bool>);

#[test]
fn typing_a_capital_leaves_a_held_shift_down() {
    let mut app = headless_app();
    app.init_resource::<ShiftAtEnter>().add_systems(
        Update,
        |keys: Res<ButtonInput<KeyCode>>, mut seen: ResMut<ShiftAtEnter>| {
            if keys.just_pressed(KeyCode::Enter) {
                seen.0.push(keys.pressed(KeyCode::ShiftLeft));
            }
        },
    );
    let shift = KeyCode::ShiftLeft;
    let modifiers = Modifiers::NONE;
    let report = Scenario::new("held shift")
        .setup(spawn_fields)
        .steps([
            Step::Key {
                key: shift,
                modifiers,
            },
            Step::type_into("Bb!", Target::name("First")),
            Step::tap(KeyCode::Enter),
            Step::KeyUp {
                key: shift,
                modifiers,
            },
            Step::wait(2),
        ])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(app.world().resource::<ShiftAtEnter>().0, [true]);
    assert_eq!(value_of(&mut app, "First"), "Bb!");
    assert!(
        !app.world()
            .resource::<ButtonInput<KeyCode>>()
            .pressed(shift)
    );
}

#[derive(Resource, Default)]
struct ShiftAtLetters(Vec<bool>);

#[test]
fn a_type_step_presses_a_shift_bevy_released_while_it_ran() {
    let mut app = headless_app();
    app.init_resource::<ShiftAtLetters>().add_systems(
        Update,
        |keys: Res<ButtonInput<KeyCode>>,
         mut seen: ResMut<ShiftAtLetters>,
         mut lost: MessageWriter<KeyboardFocusLost>| {
            let letters = [KeyCode::KeyA, KeyCode::KeyB, KeyCode::KeyC, KeyCode::KeyD];
            if keys.any_just_pressed(letters) {
                let shift = KeyCode::ShiftLeft;
                // A Shift that `Type` presses is up again within the same frame.
                seen.0.push(keys.pressed(shift) || keys.just_pressed(shift));
            }
            if keys.just_pressed(KeyCode::KeyB) {
                lost.write(KeyboardFocusLost);
            }
        },
    );
    let report = Scenario::new("released shift")
        .setup(spawn_fields)
        .steps([
            down(KeyCode::ShiftLeft, Modifiers::NONE),
            Step::type_into("ABCD", Target::name("First")),
            Step::wait(2),
        ])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    // `C` arrives in the frame that releases every key.
    assert_eq!(
        app.world().resource::<ShiftAtLetters>().0,
        [true, true, false, true]
    );
    assert_eq!(value_of(&mut app, "First"), "ABCD");
}

#[derive(Resource, Default)]
struct ModifiersAtEnter(Vec<Vec<KeyCode>>);

/// The modifiers down at each press of Enter.
fn modifiers_at_enter(steps: Vec<Step>) -> Vec<Vec<KeyCode>> {
    let mut app = headless_app();
    app.init_resource::<ModifiersAtEnter>().add_systems(
        Update,
        |keys: Res<ButtonInput<KeyCode>>, mut seen: ResMut<ModifiersAtEnter>| {
            if keys.just_pressed(KeyCode::Enter) {
                let down = Modifiers::SHIFT | Modifiers::CTRL | Modifiers::ALT | Modifiers::SUPER;
                let mut held = down.keys();
                held.retain(|key| keys.pressed(*key));
                seen.0.push(held);
            }
        },
    );
    let report = Scenario::new("chords")
        .setup(spawn_fields)
        .steps(steps)
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    app.world().resource::<ModifiersAtEnter>().0.clone()
}

const fn down(key: KeyCode, modifiers: Modifiers) -> Step {
    Step::Key { key, modifiers }
}

const fn up(key: KeyCode, modifiers: Modifiers) -> Step {
    Step::KeyUp { key, modifiers }
}

#[test]
fn a_chord_presses_a_modifier_again_that_bevy_released() {
    let shift = KeyCode::ShiftLeft;
    for later in [
        Step::tap_with(KeyCode::Enter, Modifiers::SHIFT),
        down(KeyCode::Enter, Modifiers::SHIFT),
    ] {
        let mut app = headless_app();
        app.init_resource::<ModifiersAtEnter>().add_systems(
            Update,
            move |keys: Res<ButtonInput<KeyCode>>,
                  mut lost: MessageWriter<KeyboardFocusLost>,
                  mut seen: ResMut<ModifiersAtEnter>| {
                if keys.just_pressed(KeyCode::KeyQ) {
                    lost.write(KeyboardFocusLost);
                }
                if keys.just_pressed(KeyCode::Enter) {
                    let mut held = vec![shift];
                    held.retain(|key| keys.pressed(*key));
                    seen.0.push(held);
                }
            },
        );
        let report = Scenario::new("focus lost")
            .setup(spawn_fields)
            .steps(vec![
                down(KeyCode::KeyQ, Modifiers::SHIFT),
                Step::Wait(3),
                later,
            ])
            .run_in(&mut app);
        assert!(report.passed(), "{:?}", report.failures());
        assert_eq!(app.world().resource::<ModifiersAtEnter>().0, [vec![shift]]);
    }
}

#[test]
fn a_tap_leaves_down_the_modifier_a_key_step_holds() {
    for (modifier, key) in [
        (Modifiers::SHIFT, KeyCode::ShiftLeft),
        (Modifiers::CTRL, KeyCode::ControlLeft),
        (Modifiers::ALT, KeyCode::AltLeft),
        (Modifiers::SUPER, KeyCode::SuperLeft),
    ] {
        let seen = modifiers_at_enter(vec![
            down(key, Modifiers::NONE),
            Step::tap_with(KeyCode::Tab, modifier),
            Step::tap(KeyCode::Enter),
            up(key, Modifiers::NONE),
            Step::tap(KeyCode::Enter),
        ]);
        assert_eq!(seen, [vec![key], vec![]]);
    }
}

#[test]
fn a_key_up_leaves_down_the_modifier_another_key_step_holds() {
    let shift = KeyCode::ShiftLeft;
    let seen = modifiers_at_enter(vec![
        down(shift, Modifiers::NONE),
        down(KeyCode::Tab, Modifiers::SHIFT),
        up(KeyCode::Tab, Modifiers::SHIFT),
        Step::tap(KeyCode::Enter),
        up(shift, Modifiers::NONE),
        Step::tap(KeyCode::Enter),
    ]);
    assert_eq!(seen, [vec![shift], vec![]]);
}

#[test]
fn a_modifier_held_by_a_chord_is_released_with_that_chord() {
    let control = KeyCode::ControlLeft;
    let seen = modifiers_at_enter(vec![
        down(KeyCode::KeyC, Modifiers::CTRL),
        Step::tap_with(KeyCode::KeyV, Modifiers::CTRL),
        down(KeyCode::KeyX, Modifiers::CTRL),
        up(KeyCode::KeyX, Modifiers::CTRL),
        Step::tap(KeyCode::Enter),
        up(KeyCode::KeyC, Modifiers::CTRL),
        Step::tap(KeyCode::Enter),
    ]);
    assert_eq!(seen, [vec![control], vec![]]);
}

#[test]
fn releasing_only_the_key_of_a_chord_keeps_its_modifier_held() {
    let control = KeyCode::ControlLeft;
    let seen = modifiers_at_enter(vec![
        down(KeyCode::KeyC, Modifiers::CTRL),
        up(KeyCode::KeyC, Modifiers::NONE),
        Step::tap_with(KeyCode::KeyV, Modifiers::CTRL),
        Step::tap(KeyCode::Enter),
        up(control, Modifiers::NONE),
        Step::tap_with(KeyCode::KeyV, Modifiers::CTRL),
        Step::tap(KeyCode::Enter),
    ]);
    assert_eq!(seen, [vec![control], vec![]]);
}

#[derive(Resource, Default)]
struct KeyMessages(Vec<(KeyCode, ButtonState)>);

#[test]
fn a_chord_step_sends_no_second_press_of_a_held_modifier() {
    let mut app = headless_app();
    app.init_resource::<KeyMessages>().add_systems(
        Update,
        |mut inputs: MessageReader<KeyboardInput>, mut sent: ResMut<KeyMessages>| {
            sent.0
                .extend(inputs.read().map(|input| (input.key_code, input.state)));
        },
    );
    let shift = KeyCode::ShiftLeft;
    let report = Scenario::new("held modifier")
        .setup(spawn_fields)
        .steps([
            down(shift, Modifiers::NONE),
            Step::tap_with(KeyCode::Tab, Modifiers::SHIFT),
            down(KeyCode::KeyA, Modifiers::SHIFT),
            up(KeyCode::KeyA, Modifiers::NONE),
            up(shift, Modifiers::NONE),
            Step::wait(2),
        ])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(
        app.world().resource::<KeyMessages>().0,
        [
            (shift, ButtonState::Pressed),
            (KeyCode::Tab, ButtonState::Pressed),
            (KeyCode::Tab, ButtonState::Released),
            (KeyCode::KeyA, ButtonState::Pressed),
            (KeyCode::KeyA, ButtonState::Released),
            (shift, ButtonState::Released),
        ]
    );
}
