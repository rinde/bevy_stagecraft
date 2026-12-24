#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests may panic on a broken setup"
)]

use bevy::{input::keyboard::KeyCode, prelude::*};
use bevy_stagecraft::{
    Check, Comparison, Measure, Outcome, Registry, Scenario, Step, Target, Value,
    check::screenshot::Tolerance,
};

#[derive(Component, Reflect, Debug)]
#[reflect(Component)]
struct Ghost;

#[derive(Component, Reflect, Debug)]
#[reflect(Component)]
struct Depth(u8);

#[derive(Resource, Reflect, Debug)]
#[reflect(Resource)]
struct Zoom {
    level: f32,
}

fn registry() -> Registry {
    let mut registry = Registry::default();
    registry.register_type::<Ghost>();
    registry.register_type::<Depth>();
    registry.register_type::<Zoom>();
    registry
}

fn load_error(scenario: &Scenario) -> String {
    let text = scenario.to_ron().unwrap();
    Scenario::from_ron_with(&text, &registry())
        .expect_err("the file should be refused")
        .to_string()
}

/// The same mistake, built in Rust and loaded from a file.
fn refused(scenario: &Scenario) -> String {
    let report = scenario.run_headless();
    assert!(!report.passed(), "{:?}", scenario.script());
    assert!(
        report
            .checks
            .iter()
            .all(|record| record.outcome == Outcome::Skipped),
        "{:?}",
        report.checks
    );
    assert_eq!(
        report.checks.len(),
        scenario.expects().len(),
        "{:?}",
        report.checks
    );
    assert!(
        report
            .steps
            .iter()
            .all(|record| record.outcome == Outcome::Skipped),
        "{:?}",
        report.steps
    );
    let message = report.setup_failure.expect("a setup failure");
    assert_eq!(message, load_error(scenario), "Rust and file differ");
    message
}

fn steps(steps: impl IntoIterator<Item = Step>) -> Scenario {
    Scenario::new("broken").steps(steps)
}

fn count_ghosts(name: &str) -> Step {
    Step::capture(name, Measure::count::<Ghost>())
}

#[test]
fn a_forced_key_tap_is_refused() {
    let message = refused(&steps([Step::tap(KeyCode::Enter).forced()]));
    assert!(message.starts_with("step 1: `Timeout(..)`"), "{message}");
}

#[test]
fn a_timeout_around_a_group_is_refused() {
    let group = Step::group("g", [Step::tap(KeyCode::Enter)]);
    let message = refused(&steps([group.with_timeout(9)]));
    assert!(message.starts_with("step 1: `Timeout(..)`"), "{message}");
}

#[test]
fn a_blank_group_name_is_refused() {
    let message = refused(&steps([Step::group(" ", [Step::wait(1)])]));
    assert_eq!(message, "step 1: a `Group` needs a name");
}

#[test]
fn capturing_a_name_twice_is_refused() {
    let message = refused(&steps([count_ghosts("a"), count_ghosts("a")]));
    assert!(
        message.starts_with("step 2: `a` is captured twice"),
        "{message}"
    );
}

#[test]
fn using_a_captured_value_before_it_is_taken_is_refused() {
    let check = Check::count::<Ghost>().is(Comparison::Eq(Value::captured("a")));
    let message = refused(&steps([Step::check(check), count_ghosts("a")]));
    assert!(
        message.starts_with("step 1: nothing is captured as \"a\""),
        "{message}"
    );
}

#[test]
fn a_malformed_tree_is_refused_inside_not_on_a_missing_target() {
    let check = !Check::tree(Target::name("Nowhere"), "panel");
    let message = refused(&steps([Step::check(check.clone())]));
    assert!(message.starts_with("step 1: line 1: "), "{message}");
    let message = refused(&steps([Step::wait(1)]).expect_check(check));
    assert!(
        message.starts_with("the expect list: line 1: "),
        "{message}"
    );
}

#[test]
fn a_bad_screenshot_name_or_tolerance_is_refused() {
    let name = refused(&steps([Step::check(Check::screenshot("a/b"))]));
    assert!(name.contains("cannot be a file name"), "{name}");
    let loose = Check::screenshot("ok").with_tolerance(Tolerance::default().with_pixels(2.0));
    let tolerance = refused(&steps([Step::check(loose)]));
    assert!(tolerance.contains("from 0 to 1"), "{tolerance}");
}

#[test]
fn a_reversed_count_is_refused_even_inside_not() {
    let check = !Check::count::<Ghost>().between(5, 1);
    let message = refused(&steps([Step::check(check.clone())]));
    assert!(message.starts_with("step 1: `Between(5, 1)`"), "{message}");
    let message = refused(&steps([Step::wait(1)]).expect_check(check));
    assert!(
        message.starts_with("the expect list: `Between(5, 1)`"),
        "{message}"
    );
}

#[test]
fn a_reversed_field_bound_is_refused_even_inside_not() {
    let checks = [
        Check::resource::<Zoom>("level").between(5.0_f32, 1.0),
        Check::component::<Depth>(Target::name("Nowhere"), "0").between(5_u8, 1),
    ];
    for check in checks {
        let message = refused(&steps([Step::check(Check::within(3, !check))]));
        assert!(message.contains("can never hold"), "{message}");
    }
}

#[test]
fn a_count_over_no_components_is_refused() {
    let check = Check::count_of(Vec::<String>::new()).eq(0);
    let message = refused(&steps([Step::check(check)]));
    assert_eq!(message, "step 1: a count needs at least one component");
}

#[test]
fn capturing_a_count_over_no_components_is_refused() {
    let capture = Step::capture("n", Measure::count_of(Vec::<String>::new()));
    let message = refused(&steps([Step::wait(1), capture]));
    assert_eq!(message, "step 2: a count needs at least one component");
}

#[test]
fn a_count_compared_with_what_is_not_a_count_is_refused() {
    let check = Check::Count {
        with: vec!["Ghost".into()],
        is: Comparison::Eq(Value::of(&"x".to_owned())),
    };
    let message = refused(&steps([Step::wait(1), Step::check(!check.clone())]));
    assert_eq!(
        message,
        r#"step 2: `"x"` does not fit: `"x"` is not a count"#
    );
    let message = refused(&steps([Step::wait(1)]).expect_check(check));
    assert!(message.starts_with("the expect list: `\"x\"`"), "{message}");
}

#[test]
fn a_bad_scale_factor_is_refused() {
    for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let message = refused(&steps([Step::wait(1)]).scale_factor(bad));
        assert!(message.starts_with("the scale factor"), "{message}");
    }
}

#[test]
fn a_between_with_equal_or_captured_bounds_loads() {
    let text = r#"(format_version: 3, name: "ok", steps: [
        Capture(name: "n", value: Count(with: ["Ghost"])),
        Check(Count(with: ["Ghost"], is: Between(1, 1))),
        Check(Count(with: ["Ghost"], is: Between(5, Captured("n")))),
        Check(Resource(path: "Zoom.level", is: Between(Captured("n"), 1.0))),
    ])"#;
    Scenario::from_ron_with(text, &registry()).unwrap();
}
