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
        keyboard::{Key, KeyCode},
        touch::TouchPhase,
    },
    input_focus::tab_navigation::TabIndex,
    prelude::*,
    text::{EditableText, TextEdit},
    ui::px,
    ui_widgets::TextInput,
};
use bevy_stagecraft::{
    Check, HeadlessPlugins, Modifiers, NoiseFilter, Outcome, Scenario, SessionPlugin, Step, Target,
    TextMatch, WidgetRole, WorldSnapshot, checks_that_hold, session, suggest_checks,
    target_alternatives, tree_snapshot,
};
use common::{dir, real_button, real_click, real_key, real_move, real_touch};

fn spawn_field(world: &mut World) {
    world.spawn(Camera2d);
    world.spawn((
        TextInput,
        TabIndex(0),
        EditableText::new(""),
        Node {
            position_type: PositionType::Absolute,
            left: px(20),
            top: px(20),
            width: px(300),
            height: px(40),
            ..Node::default()
        },
        children![Text::new("Name")],
    ));
}

fn field() -> Target {
    Target::role(WidgetRole::TextInput, "Name")
}

fn app() -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins(HeadlessPlugins::default());
    app.finish();
    app.cleanup();
    spawn_field(app.world_mut());
    for _ in 0..3 {
        app.update();
    }
    let root = app
        .world_mut()
        .query_filtered::<Entity, With<TextInput>>()
        .iter(app.world())
        .next()
        .expect("the field");
    (app, root)
}

fn insert(app: &mut App, root: Entity, text: &str) {
    app.world_mut()
        .get_mut::<EditableText>(root)
        .expect("text")
        .queue_edit(TextEdit::Insert(text.into()));
    app.update();
}

fn outcome_after_typing(check: Check) -> Outcome {
    let report = Scenario::new("typed")
        .setup(spawn_field)
        .steps([
            Step::type_into("Alice", field()),
            Step::wait(2),
            Step::check(check),
        ])
        .run_headless();
    assert!(
        report.steps[0].outcome == Outcome::Pass,
        "{:?}",
        report.failures()
    );
    report.steps[2].outcome.clone()
}

#[test]
fn the_value_of_a_text_input_is_checked_as_text() {
    assert_eq!(
        outcome_after_typing(Check::text_of(field(), TextMatch::exact("Alice"))),
        Outcome::Pass
    );
    assert_eq!(outcome_after_typing(Check::shows("Alice")), Outcome::Pass);
    assert!(matches!(
        outcome_after_typing(Check::text_of(field(), TextMatch::exact("Bob"))),
        Outcome::Fail(_)
    ));
}

#[test]
fn a_tree_snapshot_shows_a_text_inputs_role_and_value() {
    let (mut app, root) = app();
    insert(&mut app, root, "a \"b\"");
    let snapshot = tree_snapshot(app.world(), &field()).expect("snapshot");
    assert_eq!(snapshot, "- text-input \"Name\" = \"a \\\"b\\\"\"");
    let report = Scenario::new("tree")
        .setup(spawn_field)
        .steps([
            Step::type_into("hi", field()),
            Step::wait(2),
            Step::check(Check::tree(
                field(),
                "- text-input \"Name\" [focused] = \"hi\"",
            )),
            Step::check(Check::tree(field(), "- text-input")),
        ])
        .run_headless();
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn picking_a_text_input_offers_its_role_and_value() {
    let (mut app, root) = app();
    insert(&mut app, root, "Alice");
    let targets = target_alternatives(app.world(), Some(root), None);
    assert!(targets.contains(&field()), "{targets:?}");
    let checks = checks_that_hold(app.world(), root, &field(), &NoiseFilter::default());
    assert!(
        checks.contains(&Check::text_of(field(), TextMatch::exact("Alice"))),
        "{checks:?}"
    );
}

#[test]
fn a_changed_value_is_suggested_as_shown_text() {
    let (mut app, root) = app();
    let before = WorldSnapshot::take(app.world(), &NoiseFilter::default());
    insert(&mut app, root, "Alice");
    let after = WorldSnapshot::take(app.world(), &NoiseFilter::default());
    let checks = suggest_checks(&before, &after, app.world());
    assert!(checks.contains(&Check::shows("Alice")), "{checks:?}");
}

const GREETING: &str = "hello world";
const BEFORE_THE_TEXT: Vec2 = Vec2::new(21.0, 30.0);
const AFTER_THE_TEXT: Vec2 = Vec2::new(300.0, 30.0);

fn spawn_greeting(world: &mut World) {
    world.spawn(Camera2d);
    world.spawn((
        Name::new("Greeting"),
        TextInput,
        TabIndex(0),
        EditableText::new(GREETING),
        Node {
            position_type: PositionType::Absolute,
            left: px(20),
            top: px(20),
            width: px(300),
            height: px(40),
            ..Node::default()
        },
    ));
}

fn value_in(app: &mut App) -> String {
    let world = app.world_mut();
    let mut fields = world.query::<&EditableText>();
    let field = fields.iter(world).next().expect("the field");
    field.value().to_string()
}

fn type_x(app: &mut App) {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        real_key(app, KeyCode::KeyX, Key::Character("X".into()), state);
    }
}

/// Records `act`, replays the steps on a fresh field, and returns both values and the steps.
fn record_and_replay(
    name: &str,
    setup: fn(&mut World),
    act: impl FnOnce(&mut App),
) -> (String, String, Vec<Step>) {
    let mut app = App::new();
    app.add_plugins((HeadlessPlugins::default(), SessionPlugin::new(dir(name))));
    app.finish();
    app.cleanup();
    setup(app.world_mut());
    for _ in 0..3 {
        app.update();
    }
    session::start(app.world_mut(), name).expect("recording starts");
    act(&mut app);
    for _ in 0..3 {
        app.update();
    }
    let recorded = value_in(&mut app);
    let saved = session::stop(app.world_mut()).expect("the session is saved");
    let steps = saved.script.steps;

    let scenario = Scenario::new(name).setup(setup).steps(steps.clone());
    let mut replay = scenario.headless_app();
    let report = scenario.run_in(&mut replay);
    assert!(report.passed(), "{:?}", report.failures());
    (recorded, value_in(&mut replay), steps)
}

#[test]
fn a_recorded_click_in_a_field_with_text_replays_where_it_was() {
    let (recorded, replayed, steps) = record_and_replay("field-click", spawn_greeting, |app| {
        real_move(app, BEFORE_THE_TEXT);
        real_click(app);
        type_x(app);
    });
    assert_eq!(recorded, "Xhello world");
    assert_eq!(replayed, recorded, "{steps:?}");
}

#[test]
fn a_recorded_drag_over_a_fields_text_replays_where_it_was() {
    let (recorded, replayed, steps) = record_and_replay("field-drag", spawn_greeting, |app| {
        real_move(app, BEFORE_THE_TEXT);
        real_button(app, ButtonState::Pressed);
        for step in 1..=10_u8 {
            real_move(
                app,
                BEFORE_THE_TEXT.lerp(AFTER_THE_TEXT, f32::from(step) / 10.0),
            );
        }
        real_button(app, ButtonState::Released);
        type_x(app);
    });
    assert_eq!(recorded, "X");
    assert_eq!(replayed, recorded, "{steps:?}");
}

#[test]
fn a_recorded_tap_in_a_field_with_text_replays_where_it_was() {
    let (recorded, replayed, steps) = record_and_replay("field-tap", spawn_greeting, |app| {
        real_touch(app, TouchPhase::Started, BEFORE_THE_TEXT);
        real_touch(app, TouchPhase::Ended, BEFORE_THE_TEXT);
        type_x(app);
    });
    assert_eq!(recorded, "Xhello world");
    assert_eq!(replayed, recorded, "{steps:?}");
}

#[test]
fn a_recorded_touch_drag_over_a_fields_text_replays_where_it_was() {
    let (recorded, replayed, steps) =
        record_and_replay("field-touch-drag", spawn_greeting, |app| {
            real_touch(app, TouchPhase::Started, BEFORE_THE_TEXT);
            for step in 1..=10_u8 {
                let along = BEFORE_THE_TEXT.lerp(AFTER_THE_TEXT, f32::from(step) / 10.0);
                real_touch(app, TouchPhase::Moved, along);
            }
            real_touch(app, TouchPhase::Ended, AFTER_THE_TEXT);
            type_x(app);
        });
    assert_eq!(recorded, "X");
    assert_eq!(replayed, recorded, "{steps:?}");
}

#[test]
fn a_recorded_click_in_an_empty_field_names_it() {
    let (_, _, steps) = record_and_replay("field-empty", spawn_field, |app| {
        real_move(app, AFTER_THE_TEXT);
        real_click(app);
    });
    assert!(steps.contains(&Step::MoveTo(field())), "{steps:?}");
}

/// Bevy's text field takes Cmd for its shortcuts on macOS, Ctrl elsewhere.
const COMMAND: Modifiers = if cfg!(target_os = "macos") {
    Modifiers::SUPER
} else {
    Modifiers::CTRL
};

const fn shortcut(key: KeyCode) -> [Step; 2] {
    let modifiers = COMMAND;
    [Step::Key { key, modifiers }, Step::KeyUp { key, modifiers }]
}

fn greeting_after(name: &str, steps: impl IntoIterator<Item = Step>) -> String {
    let scenario = Scenario::new(name).setup(spawn_greeting).steps(
        [Step::move_to(Target::name("Greeting")), Step::click()]
            .into_iter()
            .chain(steps)
            .chain([Step::wait(2)]),
    );
    let mut app = scenario.headless_app();
    let report = scenario.run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    value_in(&mut app)
}

#[test]
fn select_all_lets_typing_replace_the_whole_field() {
    let steps = shortcut(KeyCode::KeyA)
        .into_iter()
        .chain([Step::type_text("X")]);
    assert_eq!(greeting_after("select-all", steps), "X");
}

#[test]
fn a_copied_selection_can_be_pasted_after_the_text() {
    let steps = shortcut(KeyCode::KeyA)
        .into_iter()
        .chain(shortcut(KeyCode::KeyC))
        .chain([Step::tap(KeyCode::End)])
        .chain(shortcut(KeyCode::KeyV));
    assert_eq!(greeting_after("copy", steps), "hello worldhello world");
}

#[test]
fn cut_empties_the_field_and_paste_brings_the_text_back() {
    let cut = shortcut(KeyCode::KeyA)
        .into_iter()
        .chain(shortcut(KeyCode::KeyX));
    assert_eq!(greeting_after("cut", cut.clone()), "");
    let pasted_twice = cut
        .chain(shortcut(KeyCode::KeyV))
        .chain(shortcut(KeyCode::KeyV));
    assert_eq!(
        greeting_after("cut-paste", pasted_twice),
        "hello worldhello world"
    );
}

#[test]
fn the_copy_cut_and_paste_keys_edit_the_field_without_a_modifier() {
    let select_all = shortcut(KeyCode::KeyA);
    let cut = select_all
        .clone()
        .into_iter()
        .chain([Step::tap(KeyCode::Cut)]);
    assert_eq!(greeting_after("cut-key", cut.clone()), "");
    let pasted = cut.chain([Step::tap(KeyCode::Paste), Step::tap(KeyCode::Paste)]);
    assert_eq!(
        greeting_after("paste-key", pasted),
        "hello worldhello world"
    );
    let copied = select_all.into_iter().chain([
        Step::tap(KeyCode::Copy),
        Step::tap(KeyCode::End),
        Step::tap(KeyCode::Paste),
    ]);
    assert_eq!(greeting_after("copy-key", copied), "hello worldhello world");
}

#[test]
fn tapping_a_letter_types_nothing() {
    let tap = [Step::tap(KeyCode::KeyA)];
    assert_eq!(greeting_after("tap-letter", tap), GREETING);
}
