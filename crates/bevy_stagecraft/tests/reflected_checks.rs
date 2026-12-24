#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests may panic on a broken setup"
)]

mod common;

use bevy::{
    input_focus::InputFocus,
    prelude::*,
    state::app::StatesPlugin,
    ui::{Checked, InteractionDisabled, px},
    ui_widgets::{Activate, Checkbox},
};
use bevy_stagecraft::{
    Check, Comparison, HeadlessPlugins, LoadError, Outcome, Registry, Scenario, Step, Target,
    TextMatch, Value, WidgetRole,
};
use common::{click, labeled_button, load_steps, outcomes, registry_of};

#[derive(Component, Reflect, Debug)]
#[reflect(Component)]
struct Ghost;

#[derive(Component, Reflect, Debug)]
#[reflect(Component)]
struct Selected;

#[derive(Reflect, Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Lay,
    Draw,
}

#[derive(Resource, Reflect, Debug)]
#[reflect(Resource)]
struct Editor {
    tool: Tool,
    zoom: f32,
}

#[derive(Component, Reflect, Debug)]
#[reflect(Component)]
struct Gauge {
    value: f32,
}

#[derive(States, Reflect, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
enum Mode {
    #[default]
    Menu,
    Editing,
}

#[derive(Resource, Debug)]
struct Countdown(u32);

const SAVE_DELAY: u32 = 5;

fn count_down(mut commands: Commands, countdown: Option<ResMut<Countdown>>) {
    let Some(mut countdown) = countdown else {
        return;
    };
    if countdown.0 == 0 {
        commands.remove_resource::<Countdown>();
        commands.spawn(Text::new("Saved"));
    } else {
        countdown.0 -= 1;
    }
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((HeadlessPlugins::default(), StatesPlugin))
        .init_state::<Mode>()
        .register_type_state::<Mode>()
        .register_type::<Ghost>()
        .register_type::<Selected>()
        .register_type::<Editor>()
        .register_type::<Gauge>()
        .add_systems(Update, count_down);
    app.finish();
    app.cleanup();
    app
}

fn spawn(world: &mut World) {
    world.insert_resource(Editor {
        tool: Tool::Draw,
        zoom: 1.5,
    });
    world.spawn((Ghost, Selected));
    world.spawn(Ghost);
    world.spawn(Camera2d);
    let column = world
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            ..Node::default()
        })
        .id();
    let lay = world
        .spawn((labeled_button("Lay"), ChildOf(column)))
        .observe(|_: On<Activate>, mut editor: ResMut<Editor>| editor.tool = Tool::Lay)
        .id();
    world
        .spawn((labeled_button("Edit"), ChildOf(column)))
        .observe(|_: On<Activate>, mut next: ResMut<NextState<Mode>>| {
            next.set(Mode::Editing);
        });
    world
        .spawn((labeled_button("Later"), ChildOf(column)))
        .observe(|_: On<Activate>, mut commands: Commands| {
            commands.insert_resource(Countdown(SAVE_DELAY));
        });
    world.spawn((labeled_button("Save"), InteractionDisabled, ChildOf(column)));
    world.spawn((
        Checkbox,
        Checked,
        Node {
            width: px(120),
            height: px(30),
            ..Node::default()
        },
        children![Text::new("Dark")],
        ChildOf(column),
    ));
    world.spawn((
        Gauge { value: 0.75 },
        Node {
            width: px(120),
            height: px(30),
            ..Node::default()
        },
        children![(Text::new("Speed"), children![TextSpan::new(" (m/s)")])],
        ChildOf(column),
    ));
    world.spawn((Text::new("Score: 3"), ChildOf(column)));
    world.spawn((
        Node {
            display: Display::None,
            ..Node::default()
        },
        children![Text::new("Hidden")],
        ChildOf(column),
    ));
    world.insert_resource(InputFocus::from_entity(lay));
}

#[test]
fn count_says_how_many_entities_have_the_components_and_what_it_found() {
    let report = Scenario::new("count")
        .setup(spawn)
        .steps([
            Step::check(Check::count::<Ghost>().eq(2)),
            Step::check(Check::count::<Ghost>().and::<Selected>().eq(1)),
            Step::check(Check::count::<Ghost>().between(1, 3)),
            Step::check(Check::count::<Ghost>().eq(1)),
            Step::check(Check::count::<Selected>().gt(1)),
        ])
        .run_in(&mut app());
    assert_eq!(
        outcomes(&report),
        [
            Outcome::Pass,
            Outcome::Pass,
            Outcome::Pass,
            Outcome::Fail("count of `Ghost` is 2, expected 1".into()),
            Outcome::Fail("count of `Selected` is 1, expected more than 1".into()),
        ]
    );
    assert_eq!(
        report.checks[1].name,
        "count of `Ghost` and `Selected` is 1"
    );
}

#[test]
fn a_resource_field_compares_with_a_typed_value() {
    let report = Scenario::new("resource")
        .setup(spawn)
        .steps(
            [
                vec![
                    Step::check(Check::resource::<Editor>("tool").eq(Tool::Draw)),
                    Step::check(Check::resource::<Editor>("zoom").gt(1.0_f32)),
                    Step::check(Check::resource::<Editor>("zoom").lt(1.0_f32)),
                ],
                click(Target::text("Lay")).to_vec(),
                vec![Step::check(Check::resource::<Editor>("tool").eq(Tool::Lay))],
            ]
            .concat(),
        )
        .run_in(&mut app());
    assert_eq!(
        outcomes(&report),
        [
            Outcome::Pass,
            Outcome::Pass,
            Outcome::Fail("`Editor.zoom` is 1.5, expected less than 1.0".into()),
            Outcome::Pass,
            Outcome::Pass,
            Outcome::Pass,
            Outcome::Pass,
        ]
    );
}

#[test]
fn a_component_field_is_read_on_the_node_or_the_nearest_one_above_it() {
    let report = Scenario::new("component")
        .setup(spawn)
        .steps([
            Step::check(Check::component::<Gauge>(Target::text("Speed"), "value").gt(0.5_f32)),
            Step::check(Check::component::<Gauge>(Target::text("Speed"), "value").eq(0.5_f32)),
            Step::check(Check::component::<Gauge>(Target::text("Lay"), "value").eq(0.5_f32)),
        ])
        .run_in(&mut app());
    assert_eq!(
        outcomes(&report),
        [
            Outcome::Pass,
            Outcome::Fail("`Gauge.value` of Text(\"Speed\") is 0.75, expected 0.5".into()),
            Outcome::Fail("neither Text(\"Lay\") nor anything above it has a `Gauge`".into()),
        ]
    );
}

#[test]
fn in_state_reads_the_current_state() {
    let report = Scenario::new("state")
        .setup(spawn)
        .steps(
            [
                vec![
                    Step::check(Check::in_state(Mode::Menu)),
                    Step::check(Check::in_state(Mode::Editing)),
                ],
                click(Target::text("Edit")).to_vec(),
                vec![Step::check(Check::in_state(Mode::Editing))],
            ]
            .concat(),
        )
        .run_in(&mut app());
    assert_eq!(
        outcomes(&report),
        [
            Outcome::Pass,
            Outcome::Fail("state `Mode` is Menu, expected Editing".into()),
            Outcome::Pass,
            Outcome::Pass,
            Outcome::Pass,
            Outcome::Pass,
        ]
    );
}

#[test]
fn widget_states_read_bevys_interaction_components() {
    let report = Scenario::new("widgets")
        .setup(spawn)
        .steps([
            Step::check(Check::disabled(Target::text("Save"))),
            Step::check(!Check::disabled(Target::text("Lay"))),
            Step::check(Check::checked(Target::text("Dark"))),
            Step::check(Check::focused(Target::text("Lay"))),
            Step::check(Check::exists(Target::text("Lay"))),
            Step::check(!Check::exists(Target::text("Nope"))),
            Step::check(Check::visible(Target::text("Lay"))),
            Step::check(!Check::visible(Target::text("Hidden"))),
            Step::check(!Check::pressed(Target::text("Edit"))),
            Step::move_to(Target::text("Edit")),
            Step::press(),
            Step::check(Check::pressed(Target::text("Edit"))),
            Step::release(),
            Step::check(Check::checked(Target::text("Lay"))),
        ])
        .run_in(&mut app());
    let mut expected = vec![Outcome::Pass; 13];
    expected.push(Outcome::Fail("Text(\"Lay\") is not checked".into()));
    assert_eq!(outcomes(&report), expected);
}

#[test]
fn a_widget_state_of_a_bare_position_cannot_run_even_inside_not() {
    let report = Scenario::new("position")
        .setup(spawn)
        .step(Step::check(!Check::disabled(Target::screen(Vec2::ZERO))))
        .run_in(&mut app());
    assert_eq!(
        outcomes(&report),
        [Outcome::Fail(
            "Screen(Vec2(0.0, 0.0)) is a position, not a widget".into()
        )]
    );
}

#[test]
fn text_of_matches_the_text_the_widget_shows_spans_included() {
    let report = Scenario::new("text")
        .setup(spawn)
        .steps([
            Step::check(Check::text_of(
                Target::text("Score: 3"),
                TextMatch::exact("Score: 3"),
            )),
            Step::check(Check::text_of(
                Target::text("Speed"),
                TextMatch::exact("Speed (m/s)"),
            )),
            Step::check(Check::text_of(
                Target::text("Score: 3"),
                TextMatch::starts_with("Score: "),
            )),
            Step::check(Check::text_of(
                Target::text("Score: 3"),
                TextMatch::contains("4"),
            )),
        ])
        .run_in(&mut app());
    assert_eq!(
        outcomes(&report),
        [
            Outcome::Pass,
            Outcome::Pass,
            Outcome::Pass,
            Outcome::Fail("Text(\"Score: 3\") shows \"Score: 3\"".into()),
        ]
    );
    assert_eq!(
        report.checks[3].name,
        "text of Text(\"Score: 3\") contains \"4\""
    );
}

#[test]
fn all_holds_when_every_check_does_and_any_when_one_does() {
    let report = Scenario::new("all and any")
        .setup(spawn)
        .steps([
            Step::check(Check::all([
                Check::shows("Lay"),
                Check::count::<Ghost>().eq(2),
            ])),
            Step::check(Check::all([Check::shows("Lay"), Check::shows("Nope")])),
            Step::check(Check::any([Check::shows("Nope"), Check::shows("Lay")])),
            Step::check(Check::any([Check::shows("Nope"), Check::shows("Gone")])),
            Step::check(Check::all(Vec::<Check>::new())),
            Step::check(Check::any(Vec::<Check>::new())),
        ])
        .run_in(&mut app());
    assert_eq!(
        outcomes(&report),
        [
            Outcome::Pass,
            Outcome::Fail("no UI node shows \"Nope\"".into()),
            Outcome::Pass,
            Outcome::Fail(
                "none holds: no UI node shows \"Nope\"; no UI node shows \"Gone\"".into()
            ),
            Outcome::Pass,
            Outcome::Fail("there is no check to hold".into()),
        ]
    );
}

#[test]
fn within_waits_for_a_check_to_hold_and_takes_only_the_frames_it_waits() {
    let report = Scenario::new("within")
        .setup(spawn)
        .steps([
            Step::move_to(Target::text("Later")),
            Step::click(),
            Step::check(Check::within(30, Check::shows("Saved"))),
            Step::wait(1),
        ])
        .run_in(&mut app());
    assert!(report.passed(), "{:?}", report.failures());
    let waited = report.steps[3].frame - report.steps[2].frame;
    assert!(
        waited > 1 && waited < 30,
        "waited {waited} frames for \"Saved\""
    );
}

#[test]
fn within_fails_once_its_frames_are_up_saying_what_it_last_saw() {
    let report = Scenario::new("too soon")
        .setup(spawn)
        .steps([
            Step::move_to(Target::text("Later")),
            Step::click(),
            Step::check(Check::within(2, Check::shows("Saved"))),
            Step::wait(1),
        ])
        .run_in(&mut app());
    assert_eq!(
        report.steps[2].outcome,
        Outcome::Fail("no UI node shows \"Saved\" (still after 2 frames)".into())
    );
    assert_eq!(report.steps[3].frame - report.steps[2].frame, 2);
}

#[test]
fn an_expectation_can_wait_too() {
    let report = Scenario::new("expect within")
        .setup(spawn)
        .steps(click(Target::text("Later")))
        .expect_check(Check::within(30, Check::shows("Saved")))
        .expect_check(Check::count::<Ghost>().eq(2))
        .run_in(&mut app());
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(report.checks.len(), 2);
}

#[test]
fn not_within_holds_only_if_the_check_never_holds_in_time() {
    let report = Scenario::new("never")
        .setup(spawn)
        .steps([
            Step::check(!Check::within(3, Check::shows("Saved"))),
            Step::move_to(Target::text("Later")),
            Step::click(),
            Step::check(!Check::within(30, Check::shows("Saved"))),
        ])
        .run_in(&mut app());
    assert_eq!(report.steps[0].outcome, Outcome::Pass);
    assert_eq!(
        report.steps[3].outcome,
        Outcome::Fail("within 30 frames: \"Saved\" is shown holds, but should not".into())
    );
}

fn every_kind() -> Scenario {
    Scenario::new("every kind").steps([
        Step::check(Check::count::<Ghost>().and::<Selected>().eq(1)),
        Step::check(Check::resource::<Editor>("tool").eq(Tool::Lay)),
        Step::check(Check::resource::<Editor>("zoom").between(0.5_f32, 2.0_f32)),
        Step::check(Check::component::<Gauge>(Target::text("Speed"), "value").ge(0.5_f32)),
        Step::check(Check::in_state(Mode::Editing)),
        Step::check(Check::disabled(Target::text("Save"))),
        Step::check(Check::checked(Target::text("Dark"))),
        Step::check(Check::pressed(Target::text("Edit"))),
        Step::check(Check::focused(Target::text("Lay"))),
        Step::check(Check::visible(Target::text("Lay"))),
        Step::check(Check::exists(Target::text("Lay"))),
        Step::check(Check::text_of(
            Target::text("Score: 3"),
            TextMatch::starts_with("Score"),
        )),
        Step::check(Check::all([Check::shows("Lay"), !Check::shows("Error")])),
        Step::check(Check::any([Check::shows("saved"), Check::shows("done")])),
        Step::check(Check::within(30, Check::shows("Saved"))),
        Step::check(Check::count::<Ghost>().is(Comparison::Ne(Value::from_ron("3").unwrap()))),
    ])
}

#[test]
fn every_reflected_check_is_spelled_out_in_ron() {
    let ron = every_kind().to_ron().unwrap();
    for written in [
        "Count(\n",
        "with: [\n                \"Ghost\",\n                \"Selected\",\n            ]",
        "is: Eq(1)",
        "path: \"Editor.tool\"",
        "is: Eq(Lay)",
        "is: Between(0.5, 2.0)",
        "path: \"Gauge.value\"",
        "state: \"Mode\"",
        "value: Editing",
        "Check(Disabled(Text(\"Save\")))",
        "Check(TextOf(Text(\"Score: 3\"), StartsWith(\"Score\")))",
        "Check(Within(30, Shows(\"Saved\")))",
        "Check(Any([\n            Shows(\"saved\"),\n            Shows(\"done\"),\n        ]))",
        "is: Ne(3)",
    ] {
        assert!(ron.contains(written), "{written} in {ron}");
    }
}

#[test]
fn an_unknown_type_is_a_load_error_naming_the_step_and_close_names() {
    let error = load_steps(
        "Check(Count(with: [\"Gost\"], is: Eq(1)))",
        &registry_of(&app()),
    )
    .unwrap_err();
    // The app registers every `Reflect` type, Bevy's own included, so other
    // close names may follow; the closest comes first.
    assert!(
        matches!(
            &error,
            LoadError::UnknownType { name, used_by, suggestions }
                if name == "Gost" && used_by == "step 2" && suggestions.first().is_some_and(|first| first == "Ghost")
        ),
        "{error:?}"
    );
    assert!(
        error
            .to_string()
            .starts_with("step 2 names type `Gost`, which is not registered; did you mean `Ghost`"),
        "{error}"
    );
}

#[test]
fn an_unknown_field_is_a_load_error_suggesting_close_fields() {
    let error = load_steps(
        "Check(Not(Resource(path: \"Editor.tol\", is: Eq(Lay))))",
        &registry_of(&app()),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "step 2: `Editor` has no field `tol`; did you mean `tool`?"
    );
}

#[test]
fn a_value_that_does_not_fit_the_field_is_a_load_error() {
    let error = load_steps(
        "Check(Resource(path: \"Editor.tool\", is: Eq(Lya)))",
        &registry_of(&app()),
    )
    .unwrap_err();
    assert!(
        matches!(&error, LoadError::BadValue { value, used_by, .. } if value == "Lya" && used_by == "step 2"),
        "{error:?}"
    );
    let error = load_steps(
        "Check(Within(5, InState(state: \"Mode\", value: \"Editing\")))",
        &registry_of(&app()),
    )
    .unwrap_err();
    assert!(matches!(&error, LoadError::BadValue { .. }), "{error:?}");
}

#[test]
fn ordering_values_that_have_no_order_is_a_load_error() {
    let error = load_steps(
        "Check(Resource(path: \"Editor.tool\", is: Lt(Lay)))",
        &registry_of(&app()),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "step 2: `Tool` values have no order; compare them with `Eq` or `Ne`"
    );
}

#[test]
fn a_type_of_the_wrong_kind_is_a_load_error() {
    let error = load_steps(
        "Check(Resource(path: \"Ghost\", is: Eq(())))",
        &registry_of(&app()),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "step 2: `Ghost` is not a reflected resource; add `#[reflect(Resource)]`"
    );
}

#[test]
fn a_type_the_app_never_registered_fails_when_the_check_runs() {
    #[derive(Component, Reflect, Debug)]
    #[reflect(no_auto_register)]
    struct Unregistered;
    let report = Scenario::new("unregistered")
        .setup(spawn)
        .step(Step::check(!Check::count::<Unregistered>().eq(0)))
        .run_in(&mut app());
    assert_eq!(
        outcomes(&report),
        [Outcome::Fail("no type `Unregistered` is registered".into())]
    );
}

#[test]
fn the_same_scenario_gives_the_same_report_every_time() {
    let scenario = every_kind().setup(spawn);
    assert_eq!(scenario.run_in(&mut app()), scenario.run_in(&mut app()));
}

#[test]
fn a_misspelled_field_in_rust_cannot_run_even_inside_not() {
    let report = Scenario::new("misspelled")
        .setup(spawn)
        .step(Step::check(!Check::resource::<Editor>("tol").eq(Tool::Lay)))
        .run_in(&mut app());
    assert_eq!(
        outcomes(&report),
        [Outcome::Fail(
            "`Editor` has no field `tol`; did you mean `tool`?".into()
        )]
    );
}

#[test]
fn installing_adds_state_type_data_to_a_state_the_app_registered_without_it() {
    let mut app = App::new();
    app.add_plugins((HeadlessPlugins::default(), StatesPlugin))
        .init_state::<Mode>()
        .register_type::<Mode>();
    app.finish();
    app.cleanup();
    let mut registry = Registry::default();
    registry.register_state::<Mode>();
    let scenario = Scenario::from_ron_with(
        "(format_version: 3, name: \"x\", steps: [Check(InState(state: \"Mode\", value: Menu))])",
        &registry,
    )
    .unwrap();
    registry.install(app.world_mut());
    let report = scenario.run_in(&mut app);
    assert_eq!(outcomes(&report), [Outcome::Pass]);
}

#[test]
fn every_comparison_holds_only_on_its_side_of_the_value() {
    // The app has 2 `Ghost`s and a zoom of 1.5; the script's value is above, at or below that.
    const COUNTS: [usize; 3] = [3, 2, 1];
    const ZOOMS: [f32; 3] = [2.0, 1.5, 1.0];
    type Row = (
        &'static str,
        fn(usize) -> Check,
        fn(f32) -> Check,
        [bool; 3],
    );
    let count = Check::count::<Ghost>;
    let zoom = || Check::resource::<Editor>(".zoom");
    let rows: [Row; 6] = [
        (
            "Eq",
            |n| Check::count::<Ghost>().eq(n),
            |z| Check::resource::<Editor>(".zoom").eq(z),
            [false, true, false],
        ),
        (
            "Ne",
            |n| Check::count::<Ghost>().ne(n),
            |z| Check::resource::<Editor>(".zoom").ne(z),
            [true, false, true],
        ),
        (
            "Lt",
            |n| Check::count::<Ghost>().lt(n),
            |z| Check::resource::<Editor>(".zoom").lt(z),
            [true, false, false],
        ),
        (
            "Le",
            |n| Check::count::<Ghost>().le(n),
            |z| Check::resource::<Editor>(".zoom").le(z),
            [true, true, false],
        ),
        (
            "Gt",
            |n| Check::count::<Ghost>().gt(n),
            |z| Check::resource::<Editor>(".zoom").gt(z),
            [false, false, true],
        ),
        (
            "Ge",
            |n| Check::count::<Ghost>().ge(n),
            |z| Check::resource::<Editor>(".zoom").ge(z),
            [false, true, true],
        ),
    ];
    let mut cases = Vec::new();
    for (name, of_count, of_zoom, holds) in rows {
        for ((n, z), holds) in COUNTS.into_iter().zip(ZOOMS).zip(holds) {
            cases.push((format!("count {name} {n}"), of_count(n), holds));
            cases.push((format!("zoom {name} {z}"), of_zoom(z), holds));
        }
    }
    for (low, high, holds) in [
        (3, 4, false),
        (2, 4, true),
        (1, 3, true),
        (0, 2, true),
        (0, 1, false),
    ] {
        cases.push((
            format!("count Between {low} {high}"),
            count().between(low, high),
            holds,
        ));
    }
    for (low, high, holds) in [
        (2.0_f32, 3.0_f32, false),
        (1.5, 3.0, true),
        (1.0, 2.0, true),
        (0.0, 1.5, true),
        (0.0, 1.0, false),
    ] {
        cases.push((
            format!("zoom Between {low} {high}"),
            zoom().between(low, high),
            holds,
        ));
    }
    assert_outcomes(cases);
}

#[test]
fn every_text_match_holds_only_on_the_text_it_names() {
    let label = |matching| Check::text_of(Target::role(WidgetRole::Button, "Later"), matching);
    let cases = [
        (TextMatch::exact("Later"), true),
        (TextMatch::exact("Late"), false),
        (TextMatch::contains("ate"), true),
        (TextMatch::contains("Lay"), false),
        (TextMatch::starts_with("Lat"), true),
        (TextMatch::starts_with("ate"), false),
    ]
    .map(|(matching, holds)| (matching.to_string(), label(matching), holds));
    assert_outcomes(cases.into());
}

fn assert_outcomes(cases: Vec<(String, Check, bool)>) {
    let scenario = cases.iter().fold(
        Scenario::new("comparisons").setup(spawn),
        |scenario, (_, check, _)| scenario.expect_check(check.clone()),
    );
    let report = scenario.run_in(&mut app());
    assert_eq!(report.checks.len(), cases.len(), "{:?}", report.failures());
    let wrong: Vec<_> = cases
        .iter()
        .zip(&report.checks)
        .filter(|((_, _, holds), record)| record.outcome.is_pass() != *holds)
        .map(|((name, ..), record)| (name, &record.outcome))
        .collect();
    assert!(wrong.is_empty(), "{wrong:?}");
}
