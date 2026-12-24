//! The Scenarios window of the gallery.

mod catalog;
mod controls;
mod details;
mod follow;
mod layout;
mod pick;
mod trace;
mod widgets;
mod window;

use bevy::{
    ecs::{
        component::Component,
        query::{With, Without},
        system::{Query, Res},
    },
    text::TextColor,
    ui::widget::Text,
};

pub use self::{
    controls::GalleryToolbar,
    window::{RECORDING_WINDOW_SIZE, SCENARIOS_WINDOW_SIZE, ScenariosCamera, ScenariosWindow},
};

pub(super) use self::{
    catalog::{filter_entries, name_failed_variants, rebuild_catalog},
    controls::style_controls,
    details::update_details,
    follow::{follow_steps, reveal_selected},
    layout::{scroll_catalog, split_panels},
    trace::followed_step,
    window::{RecordingOnly, place_scenarios_window, spawn_window},
};

use self::{
    catalog::EntryResult,
    controls::{Control, ControlLabel, control_text, is_disabled},
    widgets::{DIM, TEXT},
};
use super::{
    Gallery, GalleryState,
    state::{GalleryPhase, ScenarioResult},
};
use crate::{
    overlay::{OverlayTheme, recording_name_text},
    player::{Outcome, ScenarioReport, ScenarioStatus},
    session::SessionRecorder,
};

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct StatusLine;

pub(super) fn update_labels(
    state: Res<GalleryState>,
    report: Res<ScenarioReport>,
    theme: Res<OverlayTheme>,
    gallery: Res<Gallery>,
    mut labels: Query<
        (&ControlLabel, &mut Text, &mut TextColor),
        (Without<EntryResult>, Without<StatusLine>),
    >,
    mut results: Query<
        (&EntryResult, &mut Text, &mut TextColor),
        (Without<ControlLabel>, Without<StatusLine>),
    >,
    recorder: Option<Res<SessionRecorder>>,
    mut status: Query<
        &mut Text,
        (
            With<StatusLine>,
            Without<ControlLabel>,
            Without<EntryResult>,
        ),
    >,
) {
    for (ControlLabel(control), mut text, mut color) in &mut labels {
        let wanted = control_text(*control, &state);
        if text.0 != wanted {
            text.0 = wanted;
        }
        let placeholder = matches!(control, Control::Filter)
            && state.filter().is_empty()
            && !state.is_filter_focused();
        let tint = if is_disabled(*control, &state) || placeholder {
            DIM
        } else {
            TEXT
        };
        if color.0 != tint {
            color.0 = tint;
        }
    }
    for (EntryResult(index), mut text, mut color) in &mut results {
        let (mark, tint) = match state.result(*index) {
            Some(ScenarioResult::Passed) => (theme.pass_mark.clone(), theme.pass_text),
            Some(ScenarioResult::Failed) => (theme.fail_mark.clone(), theme.fail_text),
            Some(ScenarioResult::Skipped) | None => (theme.skipped_mark.clone(), DIM),
        };
        if text.0 != mark {
            text.0 = mark;
        }
        color.0 = tint;
    }
    let mut line = recorder
        .as_deref()
        .and_then(SessionRecorder::naming_recording)
        .map_or_else(
            || status_text(&state, &report, &gallery),
            recording_name_text,
        );
    // Not written to `state.status`, which a restart or the next action replaces.
    if let Some(tag) = state.tag().filter(|tag| !gallery.has_tag(tag)) {
        line = format!("No scenario is tagged #{tag}, showing all. {line}");
    }
    if let Some(progress) = state.listed_progress() {
        line = format!("{progress}. {line}");
    }
    for mut text in &mut status {
        if text.0 != line {
            text.0.clone_from(&line);
        }
    }
}

fn status_text(state: &GalleryState, report: &ScenarioReport, gallery: &Gallery) -> String {
    if !state.status().is_empty() {
        return state.status().to_owned();
    }
    let Some(entry) = state.selected().and_then(|index| gallery.get(index)) else {
        return "Pick a scenario to play it".into();
    };
    let reached = report
        .steps
        .iter()
        .filter(|record| !matches!(record.outcome, Outcome::Skipped))
        .count();
    let mode = if state.is_taken_over() {
        "taken over: the real mouse and keyboard have the app"
    } else {
        match state.phase() {
            GalleryPhase::Idle | GalleryPhase::Settling(_) => "starting",
            GalleryPhase::Running if state.is_playing() => "playing",
            GalleryPhase::Running => "paused",
            GalleryPhase::Finished(_) => {
                match report.status(entry.scenario.should_fail_reason().is_some()) {
                    ScenarioStatus::Passed => "finished, passed",
                    ScenarioStatus::Failed => "finished, failed",
                    ScenarioStatus::FailedAsExpected => "finished, failed as expected",
                    ScenarioStatus::PassedUnexpectedly => "finished, passed unexpectedly",
                }
            }
        }
    };
    let name = state
        .selected()
        .and_then(|index| gallery.distinct_name(index))
        .unwrap_or_default();
    let name = match gallery.variant(state.variant()) {
        Some(variant) => variant.label(&name),
        None => name,
    };
    format!("{name}: {mode} (step {reached}/{})", report.steps.len())
}

fn outcomes(report: &ScenarioReport) -> Vec<Outcome> {
    report
        .steps
        .iter()
        .map(|record| record.outcome.clone())
        .collect()
}
