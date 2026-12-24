#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "tests may panic on a broken setup"
)]

mod common;

use bevy::{
    prelude::*,
    ui::px,
    ui_widgets::{Activate, Button},
};
use bevy_stagecraft::{
    Check, NoiseFilter, Registry, Scenario, Step, Target, TextMatch, WidgetRole, WorldSnapshot,
    suggest_checks, target_alternatives,
};
use common::{Activations, click, failure, headless_app, load_steps, play};

fn score(value: &str) -> impl Bundle {
    (
        Text::new("Score: "),
        Name::new("Score"),
        children![(TextSpan::new(""), children![TextSpan::new(value)])],
    )
}

fn spawn_score(world: &mut World) {
    world.spawn(Camera2d);
    world.spawn(score("42"));
}

fn spawn_button(world: &mut World) {
    world.init_resource::<Activations>();
    world.spawn(Camera2d);
    world
        .spawn((
            Button,
            Node {
                width: px(200),
                height: px(40),
                ..Node::default()
            },
            children![(Text::new("Save "), children![TextSpan::new("game")])],
        ))
        .observe(|_: On<Activate>, mut count: ResMut<Activations>| count.0 += 1);
}

fn assert_passes(setup: fn(&mut World), checks: impl IntoIterator<Item = Check>) {
    let report = Scenario::new("spans")
        .setup(setup)
        .steps(core::iter::once(Step::wait(2)).chain(checks.into_iter().map(Step::check)))
        .run_headless();
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn a_text_of_several_spans_is_found_by_its_whole_text() {
    assert_passes(
        spawn_score,
        [
            Check::shows("Score: 42"),
            Check::exists(Target::text("Score: 42")),
            Check::exists(Target::text_like(TextMatch::contains(": 4"))),
            Check::text_of(Target::name("Score"), TextMatch::exact("Score: 42")),
        ],
    );
}

#[test]
fn a_script_finds_a_text_of_several_spans_by_its_first_part() {
    let report = load_steps(
        r#"Check(Shows("Score: ")), Check(Exists(Text("Score: "))), MoveTo(Text("Score: "))"#,
        &Registry::default(),
    )
    .expect("the script loads")
    .setup(spawn_score)
    .run_headless();
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn a_button_whose_label_has_two_spans_is_clicked_by_text_or_role() {
    for target in [
        Target::text("Save game"),
        Target::role(WidgetRole::Button, "Save game"),
    ] {
        let scenario = Scenario::new("click")
            .setup(spawn_button)
            .steps(click(target));
        let (report, activations) = play(&scenario);
        assert!(report.passed(), "{:?}", report.failures());
        assert_eq!(activations, 1);
    }
}

#[test]
fn a_whole_text_wins_over_a_first_part() {
    let setup = |world: &mut World| {
        world.spawn(Camera2d);
        let column = Node {
            flex_direction: FlexDirection::Column,
            ..Node::default()
        };
        world.spawn((
            column.clone(),
            children![
                (Name::new("split"), column, children![score("42")]),
                (Text::new("Score: "), Name::new("whole")),
            ],
        ));
    };
    assert_passes(
        setup,
        [
            Check::text_of(Target::text("Score: "), TextMatch::exact("Score: ")),
            // Within narrows first, so a whole text elsewhere does not hide this one.
            Check::text_of(
                Target::within(Target::name("split"), Target::text("Score: ")),
                TextMatch::exact("Score: 42"),
            ),
            Check::text_of(
                Target::within(
                    Target::name("split"),
                    Target::nth(0, Target::text("Score: ")),
                ),
                TextMatch::exact("Score: 42"),
            ),
        ],
    );
}

#[test]
fn a_missed_text_suggests_the_whole_text() {
    let report = Scenario::new("miss")
        .setup(spawn_score)
        .steps([
            Step::wait(2),
            Step::check(Check::exists(Target::text("Score: 43"))),
        ])
        .run_headless();
    let message = failure(&report, 1);
    assert!(message.contains("did you mean \"Score: 42\"?"), "{message}");
}

#[test]
fn suggested_checks_and_targets_name_the_whole_text() {
    let mut app = headless_app();
    app.world_mut().spawn(Camera2d);
    app.update();
    let filter = NoiseFilter::default();
    let before = WorldSnapshot::take(app.world(), &filter);
    let text = app.world_mut().spawn(score("42")).id();
    app.update();
    let after = WorldSnapshot::take(app.world(), &filter);

    let suggested = suggest_checks(&before, &after, app.world());
    assert!(
        suggested.contains(&Check::shows("Score: 42")),
        "{suggested:?}"
    );
    assert!(
        !suggested.contains(&Check::shows("Score: ")),
        "{suggested:?}"
    );
    let targets = target_alternatives(app.world(), Some(text), None);
    assert!(targets.contains(&Target::text("Score: 42")), "{targets:?}");
}
