#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "tests may panic on a broken setup"
)]

use std::fs;

use bevy::math::Vec2;
use bevy_stagecraft::{
    Check, CheckKind, CheckRecord, Outcome, Registry, Scenario, ScenarioReport, ScenarioStatus,
    Step, Target, Variant, run_ron_files, run_ron_variants,
};

fn run(name: &str, body: &str, variant: Variant) -> (bool, bool, Vec<String>) {
    let dir = std::env::temp_dir().join(format!(
        "bevy_stagecraft_should_fail_{}_{name}",
        std::process::id()
    ));
    fs::remove_dir_all(&dir).ok();
    fs::create_dir_all(&dir).expect("a directory");
    fs::write(dir.join(format!("{name}.ron")), body).expect("writes");
    let registry = Registry::default();
    let results = if variant.is_default() {
        run_ron_files(&dir, &registry, "", Scenario::run_headless)
    } else {
        run_ron_variants(&dir, &registry, "", &[variant], Scenario::run_headless)
    }
    .expect("reads the directory");
    let result = &results[0];
    (
        result.passed(),
        result.failed_as_expected(),
        result.failures(),
    )
}

fn known_bug(name: &str) -> Scenario {
    Scenario::new(name).should_fail("issue 7")
}

fn ron(scenario: &Scenario) -> String {
    scenario.to_ron().expect("exports")
}

#[test]
fn a_should_fail_scenario_whose_setup_fails_fails() {
    let body = r#"(
        format_version: 3,
        name: "broken",
        should_fail: Some("issue 7"),
        setup: Some(Scene("missing.scene.ron")),
        steps: [],
    )"#;
    let (passed, expected, failures) = run("broken", body, Variant::default());
    assert!(!passed && !expected, "{failures:?}");
    assert!(
        failures
            .iter()
            .any(|line| line.contains("missing.scene.ron")),
        "{failures:?}"
    );
}

#[test]
fn a_should_fail_scenario_that_a_variant_refuses_fails() {
    let body = ron(&known_bug("refused").step(Step::move_to(Target::screen(Vec2::splat(10.0)))));
    let narrow = Variant::new("narrow").window_size(640, 480);
    let (passed, expected, failures) = run("refused", &body, narrow);
    assert!(!passed && !expected, "{failures:?}");
    assert!(
        failures.iter().any(|line| line.contains("Screen")),
        "{failures:?}"
    );
}

#[test]
fn a_should_fail_scenario_with_a_failed_check_is_the_expected_failure() {
    let body = ron(&known_bug("bug").expect_check(Check::shows("never shown")));
    let (passed, expected, failures) = run("bug", &body, Variant::default());
    assert!(passed && expected, "{failures:?}");
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn a_should_fail_scenario_that_passes_fails() {
    let body = ron(&known_bug("fixed").step(Step::wait(1)));
    let (passed, expected, failures) = run("fixed", &body, Variant::default());
    assert!(!passed && !expected, "{failures:?}");
    assert!(
        failures
            .iter()
            .any(|line| line.contains("remove should_fail")),
        "{failures:?}"
    );
}

#[test]
fn a_should_fail_run_that_does_not_finish_fails_even_with_a_failed_check() {
    let mut report = ScenarioReport {
        checks: vec![CheckRecord {
            name: "bug".into(),
            kind: CheckKind::Expect,
            outcome: Outcome::Fail("no".into()),
        }],
        ..ScenarioReport::default()
    };
    assert_eq!(report.status(true), ScenarioStatus::Failed);
    report.finished = true;
    assert_eq!(report.status(true), ScenarioStatus::FailedAsExpected);
    assert_eq!(report.status(false), ScenarioStatus::Failed);
}
