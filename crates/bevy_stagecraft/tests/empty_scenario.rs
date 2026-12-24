#![allow(clippy::expect_used, reason = "tests may panic on a broken setup")]

use std::fs;

use bevy_stagecraft::{Check, Registry, Scenario, ScenarioStatus, Step, run_ron_files};

const TESTS_NOTHING: &str = "it has no steps and no checks, so it tests nothing";

#[test]
fn a_scenario_with_no_steps_and_no_checks_fails() {
    for scenario in [
        Scenario::new("empty"),
        Scenario::new("empty group").step(Step::group("to do", [])),
    ] {
        let report = scenario.run_headless();
        assert!(report.finished && !report.passed(), "{report:?}");
        assert_eq!(report.failures(), [TESTS_NOTHING]);
    }
}

#[test]
fn an_empty_should_fail_scenario_is_not_the_expected_failure() {
    let report = Scenario::new("empty").should_fail("issue 7").run_headless();
    assert_eq!(report.status(true), ScenarioStatus::Failed);
}

#[test]
fn only_a_wait_or_only_a_check_is_enough() {
    for scenario in [
        Scenario::new("wait").step(Step::wait(1)),
        Scenario::new("check").expect_check(!Check::shows("never shown")),
    ] {
        let report = scenario.run_headless();
        assert!(report.passed(), "{:?}", report.failures());
    }
}

#[test]
fn a_file_with_no_steps_and_no_checks_fails_unless_it_is_not_played() {
    let dir = std::env::temp_dir().join(format!("bevy_stagecraft_empty_{}", std::process::id()));
    fs::remove_dir_all(&dir).ok();
    fs::create_dir_all(&dir).expect("a directory");
    for (name, extra) in [
        ("a_empty", ""),
        ("b_should_fail", "should_fail: Some(\"issue 7\"),"),
        ("c_skip", "skip: Some(\"why\"),"),
        ("d_fixme", "fixme: Some(\"why\"),"),
    ] {
        let body = format!("(format_version: 3, name: \"{name}\", {extra} steps: [])");
        fs::write(dir.join(format!("{name}.ron")), body).expect("writes");
    }
    let results = run_ron_files(&dir, &Registry::default(), "", Scenario::run_headless)
        .expect("reads the directory");
    fs::remove_dir_all(&dir).ok();
    let outcomes: Vec<_> = results
        .iter()
        .map(|result| (result.name.as_str(), result.passed(), result.failures()))
        .collect();
    let failed = vec![TESTS_NOTHING.to_owned()];
    assert_eq!(
        outcomes,
        [
            ("a_empty", false, failed.clone()),
            ("b_should_fail", false, failed),
            ("c_skip", true, Vec::new()),
            ("d_fixme", true, Vec::new()),
        ]
    );
}
