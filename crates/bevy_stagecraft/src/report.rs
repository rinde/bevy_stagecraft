//! What a run records: the [`ScenarioReport`] and how it is written to.

#![expect(
    clippy::redundant_pub_crate,
    reason = "`unreachable_pub` forbids `pub` here"
)]

use bevy::ecs::resource::Resource;

use crate::{
    check::ScreenshotRecord,
    outcome::Outcome,
    scenario::{Scenario, Step, with_group_path},
    wording::{TargetDescriptions, step_words},
};

#[derive(Debug, Clone, PartialEq)]
pub struct StepRecord {
    pub step: Step,
    pub group: Vec<String>,
    pub outcome: Outcome,
    pub frame: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckKind {
    Step,
    Expect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRecord {
    pub name: String,
    pub kind: CheckKind,
    pub outcome: Outcome,
}

/// What a [`ScenarioReport`] means for a scenario that should or should not fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenarioStatus {
    Passed,
    Failed,
    FailedAsExpected,
    PassedUnexpectedly,
}

impl ScenarioStatus {
    #[must_use]
    pub const fn is_success(self) -> bool {
        matches!(self, Self::Passed | Self::FailedAsExpected)
    }
}

pub(crate) const TESTS_NOTHING: &str = "it has no steps and no checks, so it tests nothing";

#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct ScenarioReport {
    pub name: String,
    pub steps: Vec<StepRecord>,
    /// Each step in the gallery's words, with the app's `TargetDescriptions`.
    pub step_words: Vec<String>,
    pub checks: Vec<CheckRecord>,
    pub caption: Option<String>,
    pub frames: u32,
    pub finished: bool,
    pub setup_failure: Option<String>,
    /// An error the app raised in a run while no step had started.
    pub run_error: Option<String>,
    pub screenshots: Vec<ScreenshotRecord>,
}

impl ScenarioReport {
    /// A check skipped because it cannot run here counts as neither.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.finished
            && !self.tests_nothing()
            && self.setup_failure.is_none()
            && self.run_error.is_none()
            && self.steps.iter().all(|record| record.outcome.is_pass())
            && !self
                .checks
                .iter()
                .any(|record| matches!(record.outcome, Outcome::Fail(_)))
    }

    /// Only a failed step or check, or a run error, of a finished run is an expected failure;
    /// with no steps and no checks, nothing is.
    #[must_use]
    pub fn status(&self, should_fail: bool) -> ScenarioStatus {
        match (self.passed(), should_fail) {
            (true, false) => ScenarioStatus::Passed,
            (true, true) => ScenarioStatus::PassedUnexpectedly,
            (false, true) if self.failed_in_the_run() => ScenarioStatus::FailedAsExpected,
            (false, _) => ScenarioStatus::Failed,
        }
    }

    /// Why [`Self::status`] is not a success; empty when it is.
    pub(crate) fn failure_lines(&self, should_fail: Option<&str>) -> Vec<String> {
        match self.status(should_fail.is_some()) {
            ScenarioStatus::Passed | ScenarioStatus::FailedAsExpected => Vec::new(),
            ScenarioStatus::PassedUnexpectedly => should_fail
                .iter()
                .map(|reason| {
                    format!(
                        "expected to fail ({reason}) but passed: the bug is fixed, \
                         remove should_fail"
                    )
                })
                .collect(),
            ScenarioStatus::Failed => {
                let mut failures = self.failures();
                if failures.is_empty() {
                    failures.push("the scenario did not finish".into());
                }
                failures
            }
        }
    }

    /// A report of a setup failure may list no steps for a scenario that has some.
    pub(crate) const fn tests_nothing(&self) -> bool {
        self.finished
            && self.setup_failure.is_none()
            && self.steps.is_empty()
            && self.checks.is_empty()
    }

    fn failed_in_the_run(&self) -> bool {
        self.finished
            && !self.tests_nothing()
            && self.setup_failure.is_none()
            && (self.run_error.is_some()
                || self
                    .steps
                    .iter()
                    .map(|record| &record.outcome)
                    .chain(self.checks.iter().map(|record| &record.outcome))
                    .any(|outcome| matches!(outcome, Outcome::Fail(_))))
    }

    pub(crate) fn errors_outside_steps(&self) -> Vec<String> {
        let setup = self.setup_failure.iter().map(|m| format!("setup: {m}"));
        let run = self.run_error.iter().map(|m| format!("run: {m}"));
        let nothing = self.tests_nothing().then(|| TESTS_NOTHING.to_owned());
        setup.chain(run).chain(nothing).collect()
    }

    #[must_use]
    pub fn failures(&self) -> Vec<String> {
        let steps =
            self.steps
                .iter()
                .enumerate()
                .filter_map(|(index, record)| match &record.outcome {
                    Outcome::Fail(message) => Some(with_group_path(
                        &record.group,
                        &format!("step {} ({}): {message}", index + 1, self.words(index)),
                    )),
                    Outcome::Pass | Outcome::Skipped => None,
                });
        // A failed step check is already reported by its step.
        let checks = self
            .checks
            .iter()
            .filter(|record| record.kind == CheckKind::Expect)
            .filter_map(|record| match &record.outcome {
                Outcome::Fail(message) => Some(format!("check `{}`: {message}", record.name)),
                Outcome::Pass | Outcome::Skipped => None,
            });
        self.errors_outside_steps()
            .into_iter()
            .chain(steps)
            .chain(checks)
            .collect()
    }

    pub(crate) fn words(&self, index: usize) -> String {
        self.step_words.get(index).cloned().unwrap_or_else(|| {
            let steps = self.steps.iter().map(|record| &record.step);
            step_words(steps, index, &TargetDescriptions::default())
        })
    }
}

pub(crate) fn fail_step(report: &mut ScenarioReport, index: usize, message: String) {
    if let Some(record) = report.steps.get_mut(index) {
        record.outcome = Outcome::Fail(message);
    }
}

pub(crate) fn record_check(
    report: &mut ScenarioReport,
    name: &str,
    kind: CheckKind,
    outcome: Outcome,
) {
    report.checks.push(CheckRecord {
        name: name.into(),
        kind,
        outcome,
    });
}

/// An expected check with no outcome yet is recorded as skipped.
pub(crate) fn record_expects(
    report: &mut ScenarioReport,
    scenario: &Scenario,
    outcomes: &[Option<Outcome>],
    descriptions: &TargetDescriptions,
) {
    for (index, expect) in scenario.expects().iter().enumerate() {
        let outcome = outcomes
            .get(index)
            .cloned()
            .flatten()
            .unwrap_or(Outcome::Skipped);
        record_check(
            report,
            &expect.words(descriptions),
            CheckKind::Expect,
            outcome,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::Check;

    #[test]
    fn failure_lines_explain_every_status_that_is_not_a_success() {
        let passed = ScenarioReport {
            finished: true,
            checks: vec![CheckRecord {
                name: "count".into(),
                kind: CheckKind::Expect,
                outcome: Outcome::Pass,
            }],
            ..ScenarioReport::default()
        };
        assert_eq!(passed.failure_lines(None), Vec::<String>::new());
        assert_eq!(
            passed.failure_lines(Some("issue 7")),
            ["expected to fail (issue 7) but passed: the bug is fixed, remove should_fail"]
        );

        let unfinished = ScenarioReport::default();
        for should_fail in [None, Some("issue 7")] {
            assert_eq!(
                unfinished.failure_lines(should_fail),
                ["the scenario did not finish"]
            );
        }

        let failed = ScenarioReport {
            finished: true,
            checks: vec![CheckRecord {
                name: "count".into(),
                kind: CheckKind::Expect,
                outcome: Outcome::Fail("was 1".into()),
            }],
            ..ScenarioReport::default()
        };
        assert_eq!(failed.failure_lines(None), ["check `count`: was 1"]);
        assert_eq!(failed.failure_lines(Some("issue 7")), Vec::<String>::new());
    }

    #[test]
    fn a_report_with_no_steps_and_no_checks_is_never_a_success() {
        let empty = ScenarioReport {
            finished: true,
            ..ScenarioReport::default()
        };
        let panicked = ScenarioReport {
            run_error: Some("boom".into()),
            ..empty.clone()
        };
        for should_fail in [false, true] {
            assert_eq!(empty.status(should_fail), ScenarioStatus::Failed);
            assert_eq!(panicked.status(should_fail), ScenarioStatus::Failed);
        }
        assert_eq!(empty.failures(), [TESTS_NOTHING]);
        assert_eq!(panicked.failures(), ["run: boom", TESTS_NOTHING]);
    }

    #[test]
    fn a_failed_step_check_is_reported_once_and_counted_from_1() {
        let check = Check::shows("Row 99");
        let record = |step, outcome| StepRecord {
            step,
            group: vec!["open the list".into()],
            outcome,
            frame: 0,
        };
        let failure = Outcome::Fail("no UI node shows \"Row 99\"".into());
        let report = ScenarioReport {
            finished: true,
            steps: vec![
                record(Step::wait(1), Outcome::Pass),
                record(Step::check(check.clone()), failure.clone()),
            ],
            checks: vec![CheckRecord {
                name: check.to_string(),
                kind: CheckKind::Step,
                outcome: failure,
            }],
            ..ScenarioReport::default()
        };
        assert_eq!(
            report.failures(),
            ["open the list > step 2 (Check: \"Row 99\" is shown): no UI node shows \"Row 99\""]
        );
    }
}
