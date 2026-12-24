#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::panic,
    unreachable_pub,
    reason = "tests may panic on a broken setup; the twin components are `pub` in private modules"
)]

mod app_types;
mod common;

use app_types::UiCheck;
use bevy::{
    prelude::*,
    ui::px,
    ui_widgets::{Activate, Button, Checkbox, MenuButton, MenuItem, RadioButton},
};
use bevy_stagecraft::{
    Check, LoadError, Outcome, Registry, Scenario, ScenarioReport, Step, Target, TextMatch,
    WidgetRole, entity_of, target_alternatives,
};
use common::{Activations, center, click, failure, headless_app, load_steps, outcomes, play};

#[derive(Component, Reflect, Debug, Default)]
#[reflect(Component)]
struct PauseButton;

#[derive(Component, Reflect, Debug, Default)]
#[reflect(Component)]
struct Row;

#[derive(Reflect, Debug, Default)]
struct NotAComponent;

mod first {
    use bevy::prelude::*;

    #[derive(Component, Reflect, Debug, Default)]
    #[reflect(Component)]
    pub struct Twin;
}

mod second {
    use bevy::prelude::*;

    #[derive(Component, Reflect, Debug, Default)]
    #[reflect(Component)]
    pub struct Twin;
}

#[derive(Resource, Default, Debug)]
struct Clicks {
    pauses: u32,
    deleted: Vec<String>,
}

fn button(label: &str) -> impl Bundle {
    (
        Button,
        Node {
            width: px(100),
            height: px(30),
            ..Node::default()
        },
        children![Text::new(label)],
    )
}

fn spawn(world: &mut World) {
    world.init_resource::<Clicks>();
    world.spawn(Camera2d);
    let column = world
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            ..Node::default()
        })
        .id();
    world
        .spawn((
            button("Pause"),
            PauseButton,
            Name::new("pause"),
            ChildOf(column),
        ))
        .observe(|_: On<Activate>, mut clicks: ResMut<Clicks>| clicks.pauses += 1);
    for (row, fruit) in [("first row", "Apples"), ("second row", "Pears")] {
        let row = world
            .spawn((
                Row,
                Name::new(row),
                Node {
                    flex_direction: FlexDirection::Row,
                    ..Node::default()
                },
                ChildOf(column),
            ))
            .id();
        world.spawn((Text::new(fruit), ChildOf(row)));
        world.spawn((button("Delete"), ChildOf(row))).observe(
            move |_: On<Activate>, mut clicks: ResMut<Clicks>| {
                clicks.deleted.push(fruit.to_owned());
            },
        );
    }
    world.spawn((
        Checkbox,
        Node {
            width: px(100),
            height: px(30),
            ..Node::default()
        },
        children![Text::new("Dark mode")],
        ChildOf(column),
    ));
}

fn run(scenario: &Scenario) -> (ScenarioReport, Clicks) {
    let mut app = headless_app();
    let report = scenario.run_in(&mut app);
    let clicks = app
        .world_mut()
        .remove_resource::<Clicks>()
        .expect("the setup ran");
    (report, clicks)
}

fn delete_in(row: &str) -> Target {
    Target::within(
        Target::name(row),
        Target::role(WidgetRole::Button, "Delete"),
    )
}

#[test]
fn a_click_through_each_locator_lands_on_the_widget_it_names() {
    let scenario = Scenario::new("locators")
        .setup(spawn)
        .steps(click(Target::component::<PauseButton>()))
        .steps(click(Target::name("pause")))
        .steps(click(Target::role(WidgetRole::Button, "Pause")))
        .steps(click(delete_in("second row")))
        .steps(click(Target::nth(0, Target::text("Delete"))))
        .steps([
            Step::check(Check::exists(Target::of_role(WidgetRole::Checkbox))),
            Step::check(!Check::checked(Target::role(
                WidgetRole::Checkbox,
                "Dark mode",
            ))),
            Step::check(Check::hovered(Target::nth(
                0,
                Target::role(WidgetRole::Button, "Delete"),
            ))),
            Step::check(Check::text_of(
                Target::within(Target::component::<PauseButton>(), Target::text("Pause")),
                TextMatch::exact("Pause"),
            )),
        ]);
    let (report, clicks) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicks.pauses, 3, "three ways to the same button");
    assert_eq!(
        clicks.deleted,
        ["Pears", "Apples"],
        "the second row's by nesting, then the first in document order"
    );
}

#[test]
fn a_target_that_matches_several_fails_the_step_and_lists_them() {
    let (report, clicks) = run(&Scenario::new("ambiguous").setup(spawn).steps([
        Step::check(Check::exists(Target::component::<Row>())),
        Step::move_to(Target::text("Delete")),
    ]));
    let outcomes = outcomes(&report);
    let Outcome::Fail(rows) = &outcomes[0] else {
        panic!("{outcomes:?}");
    };
    assert!(
        rows.starts_with("Component(\"Row\") is ambiguous: it matches 2 widgets: `first row` (")
            && rows.contains("`second row` (")
            && rows.ends_with("; pick one with Nth(..) or narrow it with Within(..)"),
        "{rows}"
    );
    let Outcome::Fail(deletes) = &outcomes[1] else {
        panic!("{outcomes:?}");
    };
    assert!(
        deletes.starts_with("Text(\"Delete\") is ambiguous: it matches 2 widgets: ")
            && deletes.matches("a node showing \"Delete\" (").count() == 2
            && deletes.contains(") at ("),
        "each match is listed with where it is: {deletes}"
    );
    assert!(clicks.deleted.is_empty(), "nothing was clicked");
}

#[test]
fn an_ambiguous_target_says_where_each_match_is_in_logical_pixels() {
    let at = |left: i32| {
        (
            Name::new("twin"),
            Node {
                position_type: PositionType::Absolute,
                left: px(left),
                top: px(20),
                width: px(101),
                height: px(40),
                ..Node::default()
            },
        )
    };
    let scenario = Scenario::new("twins")
        .setup(move |world| {
            world.spawn(Camera2d);
            world.spawn(at(100));
            world.spawn(at(300));
        })
        .steps([Step::check(Check::exists(Target::name("twin")))]);
    let report = scenario.run_headless();
    let message = failure(&report, 0);
    assert!(
        message.contains(") at (150.5, 40)") && message.contains(") at (350.5, 40)"),
        "{message}"
    );
}

#[test]
fn an_ambiguous_target_fails_a_check_even_inside_not_or_any() {
    let deletes = Target::role(WidgetRole::Button, "Delete");
    let checks = [
        !Check::exists(Target::text("Delete")),
        !Check::disabled(deletes.clone()),
        !Check::hovered(Target::component::<Row>()),
        Check::any([Check::exists(deletes), Check::exists(Target::text("Pause"))]),
    ];
    for check in checks {
        let (report, _) = run(&Scenario::new("ambiguous inverted")
            .setup(spawn)
            .steps([Step::check(check.clone())]));
        let outcomes = outcomes(&report);
        let [Outcome::Fail(message)] = outcomes.as_slice() else {
            panic!("{check} should fail, but came to {outcomes:?}");
        };
        assert!(
            message.contains(" is ambiguous: it matches 2 widgets: ")
                && message.ends_with("; pick one with Nth(..) or narrow it with Within(..)"),
            "{check} lists the matches: {message}"
        );
    }
}

#[test]
fn a_hovered_target_that_can_never_be_looked_up_fails_even_inside_not() {
    let cases = [
        (Target::Component("PauseButon".into()), true, "`PauseButon`"),
        (Target::name("lens"), true, "which is not a UI node"),
        (
            Target::world(Vec3::ZERO),
            false,
            "there is no active camera",
        ),
    ];
    for (target, camera, why) in cases {
        let scenario = Scenario::new("never")
            .setup(move |world: &mut World| {
                world.spawn(Name::new("lens"));
                if camera {
                    world.spawn(Camera2d);
                }
            })
            .step(Step::check(!Check::hovered(target.clone())));
        let report = scenario.run_in(&mut headless_app());
        let failures = report.failures();
        assert!(
            failures.iter().any(|line| line.contains(why)),
            "{target:?}: {failures:?}"
        );
    }
}

#[test]
fn a_check_of_the_ui_over_an_entity_outside_it_fails_even_inside_not() {
    let lens = || Target::name("lens");
    let checks = [
        Check::disabled(lens()),
        Check::checked(lens()),
        Check::selected(lens()),
        Check::pressed(lens()),
        Check::focused(lens()),
        Check::visible(lens()),
        Check::on_top(lens()),
        Check::text_of(lens(), TextMatch::exact("x")),
        Check::tree(lens(), "- button"),
    ];
    for check in checks.into_iter().flat_map(|check| [!check.clone(), check]) {
        let scenario = Scenario::new("outside the UI")
            .setup(|world: &mut World| {
                world.spawn(Name::new("lens"));
            })
            .step(Step::check(check.clone()));
        let (outcomes, message) = {
            let report = scenario.run_in(&mut headless_app());
            (outcomes(&report), report.failures().join("\n"))
        };
        assert!(
            matches!(outcomes.as_slice(), [Outcome::Fail(_)])
                && message.contains("which is not a UI node"),
            "{check}: {message}"
        );
    }
}

#[test]
fn exists_holds_for_an_entity_outside_the_ui() {
    let scenario = Scenario::new("outside the UI")
        .setup(|world: &mut World| {
            world.spawn(Name::new("lens"));
        })
        .step(Step::check(Check::exists(Target::name("lens"))));
    let report = scenario.run_in(&mut headless_app());
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn a_bare_entity_below_a_widget_is_judged_as_the_widget() {
    let scenario = Scenario::new("part of a widget")
        .setup(|world: &mut World| {
            let go = world.spawn(button("Go")).id();
            world.spawn((Name::new("part"), ChildOf(go)));
        })
        .step(Step::check(!Check::disabled(Target::name("part"))));
    let report = scenario.run_in(&mut headless_app());
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn not_hovered_over_a_target_that_is_only_missing_still_holds() {
    let scenario = Scenario::new("absent")
        .setup(spawn)
        .step(Step::check(!Check::hovered(Target::text("Quit"))));
    let (report, _) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn a_target_that_names_an_entity_outside_the_ui_says_it_is_not_a_ui_node() {
    let (report, _) = run(&Scenario::new("camera")
        .setup(|world: &mut World| {
            spawn(world);
            world.spawn((
                Camera2d,
                Name::new("spare camera"),
                Camera {
                    is_active: false,
                    ..Camera::default()
                },
            ));
        })
        .steps([Step::move_to(Target::name("spare camera"))]));
    let outcomes = outcomes(&report);
    let [Outcome::Fail(message)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert!(
        message.starts_with("Name(\"spare camera\") names `spare camera` (")
            && message.ends_with("), which is not a UI node"),
        "{message}"
    );
}

#[test]
fn not_exists_over_a_target_that_matches_nothing_still_holds() {
    let (report, _) = run(&Scenario::new("absent").setup(spawn).steps([
        Step::check(!Check::exists(Target::text("Quit"))),
        Step::check(!Check::exists(Target::within(
            Target::name("first row"),
            Target::text("Pears"),
        ))),
    ]));
    assert_eq!(outcomes(&report), [Outcome::Pass, Outcome::Pass]);
}

#[test]
fn nth_inside_within_counts_only_below_the_outer_match() {
    let scenario = Scenario::new("narrowed")
        .setup(spawn)
        .steps(click(Target::within(
            Target::name("second row"),
            Target::nth(0, Target::text("Delete")),
        )));
    let (report, clicks) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicks.deleted, ["Pears"]);
}

#[test]
fn a_target_that_matches_nothing_suggests_close_matches() {
    let misses = [
        (
            Target::text("Pasue"),
            "no widget shows \"Pasue\"; did you mean \"Pause\"?",
        ),
        (
            Target::name("paus"),
            "no entity is named \"paus\"; did you mean \"pause\"?",
        ),
        (
            Target::role(WidgetRole::Button, "Delte"),
            "no Button is labeled \"Delte\"; did you mean \"Delete\"?",
        ),
        (Target::of_role(WidgetRole::Slider), "there is no Slider"),
        (
            Target::nth(2, Target::text("Delete")),
            "Nth(2, Text(\"Delete\")) counts from 0, but only 2 widgets match Text(\"Delete\")",
        ),
        (
            Target::nth(1, Target::text("Pears")),
            "Nth(1, Text(\"Pears\")) counts from 0, but only 1 widget matches Text(\"Pears\")",
        ),
        (
            Target::within(Target::name("first row"), Target::text("Pears")),
            "Text(\"Pears\") matches 1 widget, but none below Name(\"first row\")",
        ),
        (
            Target::within(
                Target::name("first row"),
                Target::nth(0, Target::text("Pears")),
            ),
            "Text(\"Pears\") matches 1 widget, but none below Name(\"first row\")",
        ),
        (
            Target::within(
                Target::name("first row"),
                Target::nth(1, Target::text("Delete")),
            ),
            "Nth(1, Text(\"Delete\")) counts from 0, but only 1 widget matches Text(\"Delete\") \
             below Name(\"first row\")",
        ),
        (
            Target::within(Target::name("first row"), Target::text("Pasue")),
            "no widget shows \"Pasue\"; did you mean \"Pause\"?, below Name(\"first row\") or anywhere",
        ),
        (
            Target::within(Target::name("frist row"), Target::text("Pears")),
            "no entity is named \"frist row\"; did you mean \"first row\"?",
        ),
    ];
    let scenario = Scenario::new("misses").setup(spawn).steps(
        misses
            .iter()
            .map(|(target, _)| Step::check(Check::exists(target.clone()))),
    );
    let (report, _) = run(&scenario);
    let wanted: Vec<Outcome> = misses
        .iter()
        .map(|(_, message)| Outcome::Fail((*message).to_owned()))
        .collect();
    assert_eq!(outcomes(&report), wanted);
}

fn every_locator() -> Scenario {
    Scenario::new("every locator")
        .steps(click(Target::component::<PauseButton>()))
        .steps(click(Target::name("pause")))
        .steps(click(Target::role(WidgetRole::Button, "Pause")))
        .steps(click(delete_in("second row")))
        .steps(click(Target::nth(1, Target::text("Delete"))))
        .steps([
            Step::check(Check::exists(Target::of_role(WidgetRole::Checkbox))),
            Step::check(Check::app(UiCheck::Found(Target::nth(
                0,
                Target::component::<Row>(),
            )))),
        ])
}

#[test]
fn every_locator_is_spelled_out_in_ron_and_plays_from_a_file() {
    let ron = every_locator().to_ron().unwrap();
    for written in [
        "MoveTo(Component(\"PauseButton\"))",
        "MoveTo(Name(\"pause\"))",
        "MoveTo(Within(Name(\"second row\"), Role(",
        "MoveTo(Nth(1, Text(\"Delete\")))",
        "role: Checkbox,",
        "label: \"Pause\",",
        "Check(App(Found(Nth(0,Component(\"Row\")))))",
    ] {
        assert!(ron.contains(written), "{written} in {ron}");
    }
    let by_hand = "(format_version: 3, name: \"x\", steps: [\
        MoveTo(Role(role: Button, label: \"Pause\")), Check(Exists(Role(role: Checkbox)))])";
    let read = Scenario::from_ron_with(by_hand, &Registry::default()).unwrap();
    assert_eq!(
        read.to_script().steps,
        [
            Step::move_to(Target::role(WidgetRole::Button, "Pause")),
            Step::check(Check::exists(Target::of_role(WidgetRole::Checkbox))),
        ]
    );
    let loaded = Scenario::from_ron_with(&ron, &Registry::default()).unwrap();

    let (report, clicks) = run(&loaded.setup(spawn));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicks.pauses, 3);
    assert_eq!(clicks.deleted, ["Pears", "Pears"]);
}

#[test]
fn a_misspelled_component_is_a_load_error_wherever_the_target_is() {
    for steps in [
        "MoveTo(Component(\"PauseButon\"))",
        "Check(Exists(Within(Name(\"pause\"), Component(\"PauseButon\"))))",
        "Check(Not(Hovered(Nth(0, Component(\"PauseButon\")))))",
        "Check(App(Found(Component(\"PauseButon\"))))",
    ] {
        let error = load_steps(steps, &Registry::default()).unwrap_err();
        assert!(
            matches!(
                &error,
                LoadError::UnknownType { name, used_by, suggestions }
                    if name == "PauseButon" && used_by == "step 2"
                        && suggestions.first().is_some_and(|first| first == "PauseButton")
            ),
            "{steps}: {error:?}"
        );
        assert!(
            error.to_string().starts_with(
                "step 2 names type `PauseButon`, which is not registered; did you mean `PauseButton`"
            ),
            "{error}"
        );
    }
}

#[test]
fn a_component_target_must_name_one_reflected_component_and_nesting_must_name_widgets() {
    let error =
        load_steps("MoveTo(Component(\"NotAComponent\"))", &Registry::default()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "step 2: `NotAComponent` is not a reflected component; add `#[reflect(Component)]`"
    );
    let error = load_steps("MoveTo(Component(\"Twin\"))", &Registry::default()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("`Twin` names more than one registered type"),
        "{error}"
    );
    let error = load_steps("MoveTo(Nth(0, Screen((1.0, 2.0))))", &Registry::default()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "step 2: `Nth(..)` narrows down targets that name widgets, and Screen(Vec2(1.0, 2.0)) is a position"
    );
    assert!(
        load_steps(
            "MoveTo(Component(\"bevy_ui_widgets::button::Button\"))",
            &Registry::default()
        )
        .is_ok()
    );
}

fn laid_out() -> App {
    let mut app = headless_app();
    spawn(app.world_mut());
    for _ in 0..3 {
        app.update();
    }
    app
}

fn named(app: &mut App, name: &str) -> Entity {
    let world = app.world_mut();
    world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find(|(_, named)| named.as_str() == name)
        .expect("an entity has the name")
        .0
}

#[test]
fn targets_rank_a_test_id_then_role_and_label_then_text_then_name_then_the_position() {
    let mut app = laid_out();
    let pause = named(&mut app, "pause");
    let at = center(&app, pause);
    assert_eq!(
        target_alternatives(app.world(), Some(pause), None),
        [
            Target::component::<PauseButton>(),
            Target::role(WidgetRole::Button, "Pause"),
            Target::text("Pause"),
            Target::name("pause"),
            Target::screen(at),
        ]
    );
    let row = named(&mut app, "first row");
    let at = center(&app, row);
    assert_eq!(
        target_alternatives(app.world(), Some(row), Some(at)),
        [Target::name("first row"), Target::screen(at)]
    );
}

#[test]
fn a_bevy_ui_button_is_no_button_role_and_a_widgets_button_is() {
    let mut world = World::new();
    // Bevy 0.20's `Button` alias is crate-private: insert it through
    // reflection, as a scene would.
    let registry = AppTypeRegistry::new_with_derived_types();
    let registration = registry
        .read()
        .get_with_type_path("bevy_ui::widget::button::DeprecatedButton")
        .cloned()
        .expect("bevy_ui's deprecated Button is reflected");
    let value = registration
        .data::<ReflectDefault>()
        .expect("it has a default")
        .default();
    let ui_button = world.spawn_empty().id();
    registration
        .data::<ReflectComponent>()
        .expect("it is a component")
        .insert(
            &mut world.entity_mut(ui_button),
            value.as_partial_reflect(),
            &registry.read(),
        );
    let widget_button = world.spawn(Button).id();
    let fits = |entity: Entity| {
        world
            .get_entity(entity)
            .is_ok_and(|entity| WidgetRole::Button.fits(&entity))
    };
    assert!(!fits(ui_button), "bevy_ui's Button is deprecated");
    assert!(fits(widget_button));
}

#[test]
fn radio_buttons_and_menu_widgets_are_found_by_their_own_role() {
    let mut world = World::new();
    let radio = world.spawn(RadioButton).id();
    let item = world.spawn(MenuItem).id();
    // A `MenuButton` requires a `Button`, so it is both.
    let menu = world.spawn(MenuButton).id();
    let button = world.spawn(Button).id();
    let found = |role| entity_of(&world, &Target::of_role(role));

    assert_eq!(found(WidgetRole::RadioButton), Ok(radio));
    assert_eq!(found(WidgetRole::MenuItem), Ok(item));
    assert_eq!(found(WidgetRole::MenuButton), Ok(menu));
    assert!(world.get::<Button>(menu).is_some(), "it is a button too");
    let buttons = found(WidgetRole::Button).expect_err("both are buttons");
    assert!(buttons.contains("matches 2 widgets"), "{buttons}");
    for (entity, role) in [
        (radio, WidgetRole::RadioButton),
        (item, WidgetRole::MenuItem),
        (menu, WidgetRole::MenuButton),
        (button, WidgetRole::Button),
    ] {
        assert_eq!(WidgetRole::of(&world.entity(entity)), Some(role));
    }
}

fn spawn_mail(world: &mut World) {
    world.init_resource::<Activations>();
    world.spawn(Camera2d);
    let column = world
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            ..Node::default()
        })
        .id();
    for label in ["Inbox (3 unread)", "Sent (3 unread)"] {
        world
            .spawn((button(label), Name::new(label), ChildOf(column)))
            .observe(|_: On<Activate>, mut count: ResMut<Activations>| count.0 += 1);
    }
}

fn mail_steps(steps: &str) -> Scenario {
    load_steps(steps, &Registry::default())
        .expect("the script loads")
        .setup(spawn_mail)
}

#[test]
fn a_click_on_part_of_a_text_lands_on_its_button() {
    let scenario = Scenario::new("part of a text")
        .setup(spawn_mail)
        .steps(click(Target::text_like(TextMatch::starts_with("Inbox"))))
        .step(Step::check(Check::hovered(Target::name(
            "Inbox (3 unread)",
        ))));
    let (report, activations) = play(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(activations, 1);
}

#[test]
fn a_text_like_target_loads_from_ron_and_matches_as_written() {
    let report = mail_steps(
        r#"Check(Exists(TextLike(Exact("Inbox (3 unread)")))),
        Check(Exists(TextLike(StartsWith("Inbox")))),
        Check(Exists(TextLike(Contains("box (")))),
        Check(Not(Exists(TextLike(Exact("Inbox"))))),
        Check(Not(Exists(TextLike(StartsWith("unread"))))),
        Check(Not(Exists(Text("Inbox"))))"#,
    )
    .run_headless();
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn a_part_that_several_texts_share_is_ambiguous_until_narrowed() {
    let report = mail_steps(
        r#"Check(Exists(Nth(1, TextLike(Contains("unread"))))),
        Check(TextOf(Nth(1, TextLike(Contains("unread"))), StartsWith("Sent"))),
        Check(Exists(Within(Name("Sent (3 unread)"), TextLike(Contains("unread"))))),
        Check(Not(Exists(TextLike(Contains("unread")))))"#,
    )
    .run_headless();
    let message = failure(&report, 4);
    assert!(
        message.starts_with("TextLike(Contains(\"unread\")) is ambiguous: it matches 2 widgets: "),
        "{message}"
    );
    assert_eq!(report.failures().len(), 1, "{:?}", report.failures());
}

#[test]
fn a_part_that_no_text_has_fails_in_words() {
    let report = mail_steps(r#"Check(Exists(TextLike(StartsWith("Drafts"))))"#).run_headless();
    let message = failure(&report, 1);
    assert!(
        message.contains("no widget shows a text that starts with \"Drafts\""),
        "{message}"
    );
}
