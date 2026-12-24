#![allow(
    clippy::panic,
    reason = "tests may panic, and the app under test panics on purpose"
)]

use bevy::{
    input_focus::tab_navigation::TabIndex,
    prelude::*,
    text::EditableText,
    ui::px,
    ui_widgets::{Activate, Button, TextInput},
};
use bevy_stagecraft::{
    AppCheck, AppSetup, Check, CheckResult, Outcome, Probe, ReflectAppCheck, ReflectAppSetup,
    Registry, Scenario, ScenarioReport, Step, Target, WidgetRole, load_ron_file,
};

#[derive(Resource, Default)]
struct Added(u32);

#[derive(Component)]
struct Total;

#[derive(Reflect, Debug, Clone)]
#[reflect(AppSetup)]
enum CounterSetup {
    Counter,
}

impl AppSetup for CounterSetup {
    fn build(&self, world: &mut World) -> Result<(), String> {
        world.init_resource::<Added>();
        world.spawn(Camera2d);
        world
            .spawn(Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Start,
                row_gap: px(10),
                ..Node::default()
            })
            .with_children(|column| {
                column
                    .spawn((Button, Node::default(), children![Text::new("Add")]))
                    .observe(add);
                column
                    .spawn((Button, Node::default(), children![Text::new("Boom")]))
                    .observe(explode);
                column.spawn((Total, Text::new("Added 0")));
                column.spawn((
                    TextInput,
                    TabIndex(0),
                    EditableText::new(""),
                    Node {
                        width: px(200),
                        height: px(30),
                        ..Node::default()
                    },
                    children![Text::new("Name")],
                ));
            });
        Ok(())
    }
}

fn add(_: On<Activate>, mut added: ResMut<Added>, mut total: Single<&mut Text, With<Total>>) {
    added.0 += 1;
    total.0 = format!("Added {}", added.0);
}

fn explode(_: On<Activate>) {
    panic!("the counter is missing");
}

#[derive(Reflect, Debug, Clone)]
#[reflect(AppCheck)]
enum CounterCheck {
    Added(u32),
}

impl AppCheck for CounterCheck {
    fn run(&self, probe: &Probe) -> CheckResult {
        let Self::Added(wanted) = self;
        match probe.resource::<Added>() {
            Some(added) if added.0 == *wanted => Ok(()),
            found => Err(format!(
                "added {:?}, not {wanted}",
                found.map(|added| added.0)
            )),
        }
    }
}

fn counter(name: &str) -> Scenario {
    Scenario::new(name).app_setup(CounterSetup::Counter)
}

#[track_caller]
fn assert_passed(report: &ScenarioReport) {
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn a_click_reaches_the_button() {
    let report = counter("click")
        .steps([Step::move_to(Target::text("Add")), Step::click()])
        .expect_check(Check::app(CounterCheck::Added(1)))
        .run_headless();

    assert_passed(&report);
}

#[test]
fn typed_text_reaches_the_field() {
    let field = Target::role(WidgetRole::TextInput, "Name");
    let report = counter("type")
        .steps([Step::type_into("Ada", field)])
        .expect_check(Check::shows("Ada"))
        .run_headless();

    assert_passed(&report);
}

#[test]
fn a_touch_tap_reaches_the_button() {
    let report = counter("tap")
        .steps([Step::touch_tap(Target::text("Add"))])
        .expect_check(Check::app(CounterCheck::Added(1)))
        .run_headless();

    assert_passed(&report);
}

#[test]
fn a_ron_file_plays_with_the_app_types() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/counter.ron");
    let report = load_ron_file(file, &Registry::default()).map(|scenario| scenario.run_headless());

    match report {
        Ok(report) => assert_passed(&report),
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn a_panic_is_reported_without_the_name_of_what_panicked() {
    let report = counter("boom")
        .steps([Step::move_to(Target::text("Boom")), Step::click()])
        .run_headless();

    let Some(Outcome::Fail(message)) = report.steps.get(1).map(|step| &step.outcome) else {
        panic!("the click step should have failed: {report:?}");
    };
    assert!(message.contains("the counter is missing"), "{message}");
    assert!(
        message.contains("<Enable the debug feature to see the name>"),
        "something turned Bevy's `debug` feature on: {message}"
    );
}
