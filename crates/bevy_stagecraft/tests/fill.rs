#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

mod common;

use bevy::{
    input_focus::tab_navigation::TabIndex,
    picking::events::PointerRelease,
    prelude::*,
    text::{EditableText, EditableTextFilter, TextEditChange, TextReadWriteMode},
    ui::px,
    ui_widgets::{Activate, Button, TextInput},
};
use bevy_stagecraft::{Outcome, Registry, Scenario, ScenarioReport, Step, Target, describe_step};
use common::headless_app;

/// The value of the changed field at each `TextEditChange`.
#[derive(Resource, Default)]
struct Changes(Vec<String>);

#[derive(Resource, Default)]
struct Presses(u32);

fn field(name: &'static str, top: i32, text: EditableText) -> impl Bundle {
    (
        Name::new(name),
        TextInput,
        TabIndex(0),
        text,
        Node {
            position_type: PositionType::Absolute,
            left: px(20),
            top: px(top),
            width: px(300),
            height: px(80),
            ..Node::default()
        },
    )
}

fn spawn_fields(world: &mut World) {
    world.spawn(Camera2d);
    world.spawn(field("Line", 20, EditableText::new("hello world")));
    let mut several = EditableText::new("one\ntwo\nthree");
    several.allow_newlines = true;
    world.spawn(field("Lines", 120, several));
    world
        .spawn((
            Name::new("Save"),
            Button,
            Node {
                position_type: PositionType::Absolute,
                left: px(20),
                top: px(220),
                width: px(100),
                height: px(40),
                ..Node::default()
            },
        ))
        .observe(|_: On<Activate>, mut presses: ResMut<Presses>| presses.0 += 1);
}

fn run(steps: impl IntoIterator<Item = Step>) -> (ScenarioReport, App) {
    let mut app = headless_app();
    app.init_resource::<Changes>()
        .init_resource::<Presses>()
        .add_observer(
            |change: On<TextEditChange>,
             fields: Query<&EditableText>,
             mut changes: ResMut<Changes>| {
                if let Ok(field) = fields.get(change.event_target()) {
                    changes.0.push(field.value().to_string());
                }
            },
        );
    let report = Scenario::new("fill")
        .setup(spawn_fields)
        .steps(steps.into_iter().chain([Step::wait(2)]))
        .run_in(&mut app);
    (report, app)
}

fn value_of(app: &mut App, name: &str) -> String {
    let mut query = app.world_mut().query::<(&Name, &EditableText)>();
    query
        .iter(app.world())
        .find(|(field, _)| field.as_str() == name)
        .map(|(_, text)| text.value().to_string())
        .expect("the field exists")
}

#[test]
fn filling_a_field_replaces_its_line() {
    let (report, mut app) = run([Step::fill("Bye!", Target::name("Line"))]);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "Line"), "Bye!");
}

#[test]
fn filling_a_field_replaces_all_of_its_lines() {
    let (report, mut app) = run([Step::fill("four\nfive", Target::name("Lines"))]);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "Lines"), "four\nfive");
    assert_eq!(value_of(&mut app, "Line"), "hello world");
}

#[test]
fn filling_with_an_empty_text_clears_the_field() {
    for name in ["Line", "Lines"] {
        let (report, mut app) = run([Step::fill("", Target::name(name))]);
        assert!(report.passed(), "{:?}", report.failures());
        assert_eq!(value_of(&mut app, name), "");
    }
}

#[test]
fn filling_again_replaces_what_the_last_fill_typed() {
    let line = || Target::name("Line");
    let (report, mut app) = run([Step::fill("first", line()), Step::fill("second", line())]);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "Line"), "second");
}

#[test]
fn a_fill_gives_the_app_the_text_edit_changes_typing_gives() {
    let line = || Target::name("Line");
    let changes = |steps: Vec<Step>| {
        let (report, mut app) = run(steps);
        assert!(report.passed(), "{:?}", report.failures());
        let changes = app.world_mut().remove_resource::<Changes>();
        changes.expect("observed").0
    };
    let typed = changes(vec![
        Step::fill("", line()),
        Step::wait(40),
        Step::type_into("ab", line()),
    ]);
    let filled = changes(vec![
        Step::fill("", line()),
        Step::wait(40),
        Step::fill("ab", line()),
    ]);
    assert_eq!(filled, typed);
    assert_eq!(typed.last().map(String::as_str), Some("ab"));
}

#[test]
fn filling_what_is_not_a_text_field_fails_before_clicking_it() {
    let save = || Target::name("Save");
    for step in [Step::fill("x", save()), Step::fill("x", save()).forced()] {
        let (report, app) = run([step]);
        assert!(matches!(report.steps[0].outcome, Outcome::Fail(_)));
        let failures = report.failures();
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("is not a text field")),
            "{failures:?}"
        );
        assert_eq!(app.world().resource::<Presses>().0, 0);
    }
}

#[test]
fn filling_a_position_is_refused_before_any_step_plays() {
    let (report, mut app) = run([Step::fill("x", Target::screen(Vec2::new(30.0, 30.0)))]);
    assert!(!report.passed());
    assert!(
        format!("{report:?}").contains("`Fill` needs a widget"),
        "{report:?}"
    );
    assert_eq!(value_of(&mut app, "Line"), "hello world");
}

#[test]
fn a_fill_loads_from_ron() {
    let scenario = Scenario::from_ron_with(
        r#"(format_version: 3, name: "fill", steps: [Fill(text: "NEW", into: Name("Line"))])"#,
        &Registry::default(),
    )
    .expect("loads");
    assert_eq!(
        scenario.to_script().steps,
        [Step::fill("NEW", Target::name("Line"))]
    );
}

#[test]
fn a_fill_reads_as_replacing_in_the_gallery_and_the_trace() {
    let step = Step::fill("NEW", Target::name("Line"));
    assert_eq!(
        describe_step(&step, None, &default()),
        "Fill Line with \"NEW\""
    );
    let (report, trace) = Scenario::new("traced")
        .setup(spawn_fields)
        .steps([step])
        .run_headless_traced();
    assert!(report.passed(), "{:?}", report.failures());
    let traced = trace.step(0).expect("what the step recorded");
    assert!(
        traced.targets.iter().any(|target| target.found.is_ok()),
        "{traced:?}"
    );
}

fn run_on<B: Bundle>(
    extra: impl Fn() -> B + Send + Sync + 'static,
    steps: impl IntoIterator<Item = Step>,
) -> (ScenarioReport, App) {
    let mut app = headless_app();
    let report = Scenario::new("odd field")
        .setup(move |world: &mut World| {
            world.spawn(Camera2d);
            world.spawn((
                Name::new("Odd"),
                EditableText::new("12"),
                Node {
                    width: px(300),
                    height: px(80),
                    ..Node::default()
                },
                extra(),
            ));
        })
        .steps(steps.into_iter().chain([Step::wait(2)]))
        .run_in(&mut app);
    (report, app)
}

fn assert_fill_fails(report: &ScenarioReport, expected: &str) {
    let outcome = &report.steps[0].outcome;
    assert!(matches!(outcome, Outcome::Fail(_)), "{outcome:?}");
    let failures = report.failures();
    assert!(
        failures.iter().any(|failure| failure.contains(expected)),
        "{failures:?}"
    );
}

fn fill_odd(text: &str) -> Step {
    Step::fill(text, Target::name("Odd"))
}

#[test]
fn filling_a_field_that_is_not_editable_fails_and_leaves_it_alone() {
    for (mode, expected) in [
        (
            TextReadWriteMode::ReadOnly,
            "is not editable (still after 3 frames)",
        ),
        (TextReadWriteMode::Static, "is not editable"),
    ] {
        let (report, mut app) = run_on(
            move || (TextInput, TabIndex(0), mode),
            [fill_odd("34").with_timeout(3)],
        );
        assert_fill_fails(&report, expected);
        assert_eq!(value_of(&mut app, "Odd"), "12");
    }
}

#[test]
fn filling_a_field_that_the_click_makes_editable_passes() {
    let mut app = headless_app();
    app.add_observer(
        |release: On<PointerRelease>, mut modes: Query<&mut TextReadWriteMode>| {
            if let Ok(mut mode) = modes.get_mut(release.event_target()) {
                *mode = TextReadWriteMode::Editable;
            }
        },
    );
    let report = Scenario::new("static until clicked")
        .setup(|world: &mut World| {
            spawn_fields(world);
            let mut modes = world.query::<&mut TextReadWriteMode>();
            for mut mode in modes.iter_mut(world) {
                *mode = TextReadWriteMode::Static;
            }
        })
        .steps([Step::fill("Bye", Target::name("Line")), Step::wait(2)])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "Line"), "Bye");
}

#[test]
fn a_forced_fill_does_not_ask_whether_the_field_is_editable() {
    let (report, mut app) = run_on(
        || (TextInput, TabIndex(0), TextReadWriteMode::ReadOnly),
        [fill_odd("34").forced()],
    );
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "Odd"), "12");
}

#[test]
fn a_fill_waits_for_the_field_to_be_editable() {
    #[derive(Resource, Default)]
    struct Frames(u8);
    let mut app = headless_app();
    app.init_resource::<Frames>().add_systems(
        Update,
        |mut frames: ResMut<Frames>, mut modes: Query<&mut TextReadWriteMode>| {
            frames.0 = frames.0.saturating_add(1);
            if frames.0 == 8 {
                for mut mode in &mut modes {
                    *mode = TextReadWriteMode::Editable;
                }
            }
        },
    );
    let report = Scenario::new("later")
        .setup(|world: &mut World| {
            spawn_fields(world);
            let mut modes = world.query::<&mut TextReadWriteMode>();
            for mut mode in modes.iter_mut(world) {
                *mode = TextReadWriteMode::ReadOnly;
            }
        })
        .steps([Step::fill("Bye", Target::name("Line")), Step::wait(2)])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "Line"), "Bye");
}

#[test]
fn filling_a_field_the_click_does_not_focus_fails() {
    for step in [fill_odd("34"), fill_odd(""), fill_odd("34").forced()] {
        let (report, mut app) = run_on(|| (), [step]);
        assert_fill_fails(&report, "does not have focus: nothing has");
        assert_eq!(value_of(&mut app, "Odd"), "12");
    }
}

#[test]
fn filling_a_focused_field_that_is_no_text_input_fails() {
    let (report, mut app) = run_on(|| TabIndex(0), [fill_odd("34")]);
    assert_fill_fails(&report, r#"holds "12", not "34""#);
    assert_eq!(value_of(&mut app, "Odd"), "12");
}

#[test]
fn filling_fails_when_the_filter_rejects_characters() {
    let digits = || {
        (
            TextInput,
            TabIndex(0),
            EditableTextFilter::new(|c| c.is_ascii_digit()),
        )
    };
    for (text, held) in [("ab", "12"), ("3a4", "34")] {
        let (report, _) = run_on(digits, [fill_odd(text)]);
        assert_fill_fails(&report, &format!("holds {held:?}, not {text:?}"));
    }
    for text in ["34", ""] {
        let (report, mut app) = run_on(digits, [fill_odd(text)]);
        assert!(report.passed(), "{:?}", report.failures());
        assert_eq!(value_of(&mut app, "Odd"), text);
    }
}

#[test]
fn filling_fails_when_the_text_is_longer_than_the_field_allows() {
    let mut app = headless_app();
    let report = Scenario::new("short")
        .setup(|world: &mut World| {
            spawn_fields(world);
            let mut fields = world.query::<&mut EditableText>();
            for mut field in fields.iter_mut(world) {
                field.max_characters = Some(3);
            }
        })
        .steps([Step::fill("3456", Target::name("Line"))])
        .run_in(&mut app);
    assert_fill_fails(&report, r#"holds "345", not "3456""#);
}

#[test]
fn an_app_may_reformat_the_text_of_a_field_that_takes_every_character() {
    let mut app = headless_app();
    app.add_observer(
        |change: On<TextEditChange>, mut fields: Query<&mut EditableText>| {
            if let Ok(mut field) = fields.get_mut(change.event_target())
                && field.value() == "ab"
            {
                field.queue_edit(bevy::text::TextEdit::Insert("!".into()));
            }
        },
    );
    let report = Scenario::new("reformatted")
        .setup(spawn_fields)
        .steps([Step::fill("ab", Target::name("Line")), Step::wait(2)])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "Line"), "ab!");
}

fn type_odd(text: &str) -> Step {
    Step::type_into(text, Target::name("Odd"))
}

#[test]
fn typing_into_a_field_that_is_not_editable_fails_and_leaves_it_alone() {
    for (mode, expected) in [
        (
            TextReadWriteMode::ReadOnly,
            "is not editable (still after 3 frames)",
        ),
        (TextReadWriteMode::Static, "is not editable"),
    ] {
        let (report, mut app) = run_on(
            move || (TextInput, TabIndex(0), mode),
            [type_odd("34").with_timeout(3)],
        );
        assert_fill_fails(&report, expected);
        assert_eq!(value_of(&mut app, "Odd"), "12");
    }
}

#[test]
fn typing_into_a_text_field_the_click_does_not_focus_fails() {
    for step in [type_odd("34"), type_odd("34").forced()] {
        let (report, mut app) = run_on(|| TextInput, [step]);
        assert_fill_fails(&report, "does not have focus: nothing has");
        assert_eq!(value_of(&mut app, "Odd"), "12");
    }
}

#[test]
fn typing_into_a_field_that_the_click_despawns_fails() {
    let mut app = headless_app();
    app.add_observer(|release: On<PointerRelease>, mut commands: Commands| {
        commands.entity(release.event_target()).try_despawn();
    });
    let report = Scenario::new("gone")
        .setup(spawn_fields)
        .steps([Step::type_into("x", Target::name("Line"))])
        .run_in(&mut app);
    assert_fill_fails(&report, "the text field is gone");
}

#[test]
fn a_forced_type_does_not_ask_whether_the_field_is_editable() {
    let (report, mut app) = run_on(
        || (TextInput, TabIndex(0), TextReadWriteMode::ReadOnly),
        [type_odd("34").forced()],
    );
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "Odd"), "12");
}

#[test]
fn typing_no_text_into_a_read_only_field_passes() {
    let (report, _) = run_on(
        || (TextInput, TabIndex(0), TextReadWriteMode::ReadOnly),
        [type_odd("")],
    );
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn typing_that_a_field_filter_drops_passes() {
    let (report, mut app) = run_on(
        || {
            (
                TextInput,
                TabIndex(0),
                EditableTextFilter::new(|c| c.is_ascii_digit()),
            )
        },
        [type_odd("ab")],
    );
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(value_of(&mut app, "Odd"), "12");
}

#[test]
fn typing_into_a_widget_that_is_no_text_field_passes_without_focus() {
    let (report, app) = run([Step::type_into("x", Target::name("Save"))]);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(app.world().resource::<Presses>().0, 1);
}
