#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

mod common;

use bevy::{
    input_focus::tab_navigation::TabIndex,
    prelude::*,
    text::{EditableText, TextEditChange},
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
