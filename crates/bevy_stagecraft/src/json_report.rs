//! `report.json`: a recording's results for a program to read (feature `record`).
//!
//! `agent-docs/usage/recording.md` describes the fields.

use alloc::collections::BTreeMap;
use std::{io, path::Path};

use serde::Serialize;

use crate::{
    annotation::Disabled,
    outcome::Outcome,
    player::{ScenarioReport, ScenarioStatus},
    recording::{PictureFiles, RecordError, RecordingOutcome, ScenarioRecording, write_file},
    variant::DEFAULT_VARIANT_NAME,
};

pub const REPORT_FILE: &str = "report.json";
/// Raise it when a field changes its meaning or goes away.
pub const REPORT_FORMAT_VERSION: u32 = 1;

#[derive(Serialize)]
struct Report<'a> {
    format_version: u32,
    scenarios: Vec<Entry<'a>>,
}

#[derive(Serialize)]
struct Entry<'a> {
    name: &'a str,
    variant: &'a str,
    group: &'a str,
    status: &'static str,
    messages: Vec<String>,
    failed_step: Option<FailedStep>,
    pictures: Pictures,
}

#[derive(Serialize)]
struct FailedStep {
    /// Counted from 1, as in the messages.
    number: usize,
    group: Vec<String>,
    words: String,
}

/// Paths below the folder `report.json` is in.
#[derive(Serialize)]
struct Pictures {
    frames: Vec<String>,
    filmstrip: Option<String>,
    gif: Option<String>,
    screenshots: Vec<String>,
}

fn status(scenario: &ScenarioRecording) -> &'static str {
    match &scenario.outcome {
        RecordingOutcome::Disabled(Disabled::Fixme(_)) => "fixme",
        RecordingOutcome::Disabled(Disabled::Skip(_)) | RecordingOutcome::Skipped => "skipped",
        RecordingOutcome::Errored(_) => "errored",
        RecordingOutcome::Played { report, .. } => {
            match report.status(scenario.should_fail.is_some()) {
                ScenarioStatus::Passed => "passed",
                ScenarioStatus::Failed => "failed",
                ScenarioStatus::FailedAsExpected => "failed_as_expected",
                ScenarioStatus::PassedUnexpectedly => "passed_unexpectedly",
            }
        }
    }
}

fn messages(scenario: &ScenarioRecording) -> Vec<String> {
    match &scenario.outcome {
        RecordingOutcome::Disabled(disabled) => vec![disabled.describe()],
        RecordingOutcome::Skipped => vec!["does not run in this variant".into()],
        RecordingOutcome::Played { .. } | RecordingOutcome::Errored(_) => scenario.failures(),
    }
}

fn failed_step(report: &ScenarioReport) -> Option<FailedStep> {
    report
        .steps
        .iter()
        .enumerate()
        .find(|(_, record)| matches!(record.outcome, Outcome::Fail(_)))
        .map(|(index, record)| FailedStep {
            number: index + 1,
            group: record.group.clone(),
            words: report.words(index),
        })
}

fn pictures(slug: &str, files: PictureFiles) -> Pictures {
    let below = |file: String| format!("{slug}/{file}");
    Pictures {
        frames: files.frames.into_iter().map(below).collect(),
        filmstrip: files.filmstrip.map(below),
        gif: files.gif.map(below),
        screenshots: files.screenshots.into_iter().map(below).collect(),
    }
}

fn to_json(
    scenarios: &[ScenarioRecording],
    written: &BTreeMap<String, PictureFiles>,
) -> serde_json::Result<Vec<u8>> {
    let scenarios = scenarios
        .iter()
        .map(|scenario| Entry {
            name: &scenario.name,
            variant: if scenario.variant.is_empty() {
                DEFAULT_VARIANT_NAME
            } else {
                &scenario.variant
            },
            group: &scenario.group,
            status: status(scenario),
            messages: messages(scenario),
            failed_step: scenario.report().and_then(failed_step),
            pictures: pictures(
                &scenario.slug,
                written.get(&scenario.slug).cloned().unwrap_or_default(),
            ),
        })
        .collect();
    serde_json::to_vec_pretty(&Report {
        format_version: REPORT_FORMAT_VERSION,
        scenarios,
    })
}

pub(crate) fn write(
    path: &Path,
    scenarios: &[ScenarioRecording],
    written: &BTreeMap<String, PictureFiles>,
) -> Result<(), RecordError> {
    let json = to_json(scenarios, written)
        .map_err(|error| RecordError::Io(path.to_path_buf(), io::Error::from(error)))?;
    write_file(path, &json)
}

#[cfg(test)]
#[expect(
    clippy::indexing_slicing,
    reason = "a missing JSON field reads as null and fails the assert"
)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::{player::StepRecord, recording::ScenarioError, scenario::Step};

    fn recording(slug: &str, outcome: RecordingOutcome) -> ScenarioRecording {
        ScenarioRecording {
            name: slug.into(),
            variant: String::new(),
            group: "Buttons".into(),
            slug: slug.into(),
            tags: Vec::new(),
            should_fail: None,
            folder: false,
            outcome,
        }
    }

    fn played(outcomes: &[Outcome]) -> RecordingOutcome {
        let steps = outcomes
            .iter()
            .map(|outcome| StepRecord {
                step: Step::wait(1),
                group: vec!["menu".into()],
                outcome: outcome.clone(),
                frame: 0,
            })
            .collect();
        RecordingOutcome::Played {
            report: Box::new(ScenarioReport {
                steps,
                finished: true,
                ..ScenarioReport::default()
            }),
            pictures: 0,
            trace: None,
        }
    }

    #[test]
    fn every_outcome_has_its_status_messages_and_failed_step() {
        let failing = [
            Outcome::Pass,
            Outcome::Fail("boom".into()),
            Outcome::Skipped,
        ];
        let mut expected_to_fail = recording("expected", played(&failing));
        expected_to_fail.should_fail = Some("a bug".into());
        let mut fixed = recording("fixed", played(&[Outcome::Pass]));
        fixed.should_fail = Some("a bug".into());
        let scenarios = [
            recording("passes", played(&[Outcome::Pass])),
            recording("fails", played(&failing)),
            expected_to_fail,
            fixed,
            recording(
                "errors",
                RecordingOutcome::Errored(ScenarioError::NeverSettled),
            ),
            recording("variant", RecordingOutcome::Skipped),
            recording(
                "skip",
                RecordingOutcome::Disabled(Disabled::Skip("later".into())),
            ),
            recording(
                "fixme",
                RecordingOutcome::Disabled(Disabled::Fixme("broken".into())),
            ),
        ];
        let written = BTreeMap::from([(
            "passes".to_owned(),
            PictureFiles {
                frames: vec!["frame-00000.png".into()],
                gif: Some("scenario.gif".into()),
                ..PictureFiles::default()
            },
        )]);

        let json: Value = to_json(&scenarios, &written)
            .and_then(|bytes| serde_json::from_slice(&bytes))
            .unwrap_or_default();

        assert_eq!(json["format_version"], 1);
        assert_eq!(json["scenarios"][0]["variant"], "default");
        let column = |field: &str| -> Vec<Value> {
            json["scenarios"]
                .as_array()
                .map_or_default(|all| all.iter().map(|one| one[field].clone()).collect())
        };
        assert_eq!(
            column("status"),
            [
                "passed",
                "failed",
                "failed_as_expected",
                "passed_unexpectedly",
                "errored",
                "skipped",
                "skipped",
                "fixme"
            ]
        );
        let step = json!({"number": 2, "group": ["menu"], "words": "Wait 1 frame"});
        assert_eq!(
            column("failed_step"),
            [
                Value::Null,
                step.clone(),
                step,
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null
            ]
        );
        let messages = column("messages");
        assert_eq!(
            messages.get(1),
            Some(&json!(["menu > step 2 (Wait 1 frame): boom"]))
        );
        assert_eq!(messages.get(4), Some(&json!(["the app never settled"])));
        assert_eq!(messages.get(6), Some(&json!(["skip: later"])));
        assert_eq!(
            column("pictures").first(),
            Some(&json!({
                "frames": ["passes/frame-00000.png"],
                "filmstrip": null,
                "gif": "passes/scenario.gif",
                "screenshots": []
            }))
        );
    }
}
