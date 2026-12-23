//! The Trace tab. The gallery traces unfiltered and the tab filters when drawing.

use bevy::ecs::hierarchy::ChildSpawnerCommands;

use super::{
    controls::{Control, StaticShade, control_text},
    outcomes,
    widgets::{DIM, TEXT, label, outcome_mark, panel_button, row},
};
use crate::{
    check::suggest::SnapshotChange,
    gallery::{
        GalleryState,
        state::{NoisePreset, TraceWorld},
    },
    overlay::OverlayTheme,
    player::{Outcome, ScenarioPlayer, ScenarioReport},
    trace::{ScenarioTrace, StepView, TargetTrace, TraceCaptured, TraceCheck, step_title},
    wording::TargetDescriptions,
};

/// Indent of a UI tree line per level of depth.
const TREE_INDENT: &str = "  ";

#[derive(Debug, Clone, PartialEq)]
pub(super) struct TraceKey {
    step: Option<usize>,
    follow: bool,
    world: TraceWorld,
    outcomes: Vec<Outcome>,
    points: usize,
    trace_revision: u32,
    found: (Vec<TargetTrace>, Vec<TraceCheck>, Vec<TraceCaptured>),
}

pub(in crate::gallery) fn followed_step(
    report: &ScenarioReport,
    player: Option<&ScenarioPlayer>,
) -> usize {
    let last = report.steps.len().saturating_sub(1);
    player.filter(|player| player.is_active()).map_or_else(
        || {
            report
                .steps
                .iter()
                .position(|record| matches!(record.outcome, Outcome::Fail(_)))
                .unwrap_or(last)
        },
        |player| player.steps_started().saturating_sub(1).min(last),
    )
}

pub(super) fn shown_step(
    state: &GalleryState,
    report: &ScenarioReport,
    player: Option<&ScenarioPlayer>,
) -> Option<usize> {
    let last = report.steps.len().checked_sub(1)?;
    Some(
        state
            .trace_step()
            .map_or_else(|| followed_step(report, player), |step| step.min(last)),
    )
}

pub(super) fn trace_key(
    state: &GalleryState,
    report: &ScenarioReport,
    trace: Option<&ScenarioTrace>,
    step: Option<usize>,
) -> TraceKey {
    TraceKey {
        step,
        follow: state.is_following_trace(),
        world: state.trace_world(),
        outcomes: outcomes(report),
        points: trace.map_or(0, |trace| trace.points().len()),
        trace_revision: state.trace_revision,
        found: step
            .and_then(|step| trace?.step(step))
            .map_or_default(|step| {
                (
                    step.targets.clone(),
                    step.checks.clone(),
                    step.captured.clone(),
                )
            }),
    }
}

pub(super) fn step_titles(
    report: &ScenarioReport,
    descriptions: &TargetDescriptions,
) -> Vec<(String, Outcome)> {
    (0..report.steps.len())
        .filter_map(|index| {
            let title = step_title(index, &report.steps, descriptions)?;
            Some((title, report.steps.get(index)?.outcome.clone()))
        })
        .collect()
}

const MAX_CHANGES: usize = 30;

/// A real app's tree has hundreds of lines, each an entity.
const MAX_TREE_LINES: usize = 150;

pub(super) fn spawn_trace_panel(
    panel: &mut ChildSpawnerCommands<'_>,
    titles: &[(String, Outcome)],
    view: Option<&StepView<'_>>,
    state: &GalleryState,
    theme: &OverlayTheme,
) {
    let Some(view) = view else {
        let words = if state.selected().is_none() {
            "Pick a scenario to trace it"
        } else {
            "No trace yet: it fills in as the script plays"
        };
        label(panel, words, DIM);
        return;
    };
    row(panel, |row| {
        panel_button(
            row,
            Control::TraceFollow,
            control_text(Control::TraceFollow, state),
            state.is_following_trace(),
        );
        for world in TraceWorld::ALL {
            panel_button(
                row,
                Control::TraceWorld(world),
                control_text(Control::TraceWorld(world), state),
                state.trace_world() == world,
            );
        }
        panel_button(
            row,
            Control::JumpTo(view.index),
            "Jump to the start of it",
            false,
        );
    });
    let (mark, tint) = outcome_mark(&view.outcome, theme);
    label(panel, format!("{mark} {}", view.title), tint);
    if let Some(why) = view.failure() {
        label(panel, why, theme.fail_text);
    }
    if !view.ran() {
        label(panel, "Never ran", DIM);
    }
    for target in view.targets {
        let tint = if target.is_found() {
            TEXT
        } else {
            theme.fail_text
        };
        label(
            panel,
            format!("target {}: {}", target.target, target.answer()),
            tint,
        );
    }
    for captured in view.captured {
        label(panel, format!("captured {}", captured.describe()), TEXT);
    }
    for check in view.checks {
        let (mark, tint) = outcome_mark(&check.outcome, theme);
        let why = match check.failure() {
            "" => String::new(),
            message => format!(": {message}"),
        };
        label(panel, format!("{mark} {}{why}", check.name), tint);
    }
    spawn_trace_changes(panel, view, state);
    label(panel, "Steps (click to look at one)", DIM);
    for (index, (title, outcome)) in titles.iter().enumerate() {
        let (mark, _) = outcome_mark(outcome, theme);
        let (button, _) = panel_button(
            panel,
            Control::InspectStep(index),
            format!("{mark} {title}"),
            index == view.index,
        );
        // `style_controls` has nothing to say about which step is shown.
        panel.commands().entity(button).insert(StaticShade);
    }
    spawn_trace_tree(panel, view, state.trace_world());
}

pub(super) fn noise_types(view: Option<&StepView<'_>>, show_hidden: bool) -> Vec<String> {
    let Some(view) = view else {
        return Vec::new();
    };
    let hidden = if show_hidden {
        view.hidden.as_slice()
    } else {
        &[]
    };
    view.changes
        .iter()
        .take(MAX_CHANGES)
        .chain(hidden.iter().take(MAX_CHANGES))
        .filter_map(|change| change.type_path.clone())
        .collect()
}

fn spawn_trace_changes(
    panel: &mut ChildSpawnerCommands<'_>,
    view: &StepView<'_>,
    state: &GalleryState,
) {
    row(panel, |row| {
        label(row, "Changes under the filter:", DIM);
        for preset in NoisePreset::ALL {
            panel_button(
                row,
                Control::NoisePreset(preset),
                control_text(Control::NoisePreset(preset), state),
                state.noise_preset() == Some(preset),
            );
        }
        if state.noise_preset().is_none() {
            let (hidden, shown) = state.noise_edits();
            label(
                row,
                format!("(edited: {hidden} hidden, {shown} shown)"),
                DIM,
            );
        }
    });
    if view.changes.is_empty() {
        label(panel, "Changed nothing in the world's state", DIM);
    } else {
        label(panel, "Changed", DIM);
    }
    let mut next = 0;
    for change in view.changes.iter().take(MAX_CHANGES) {
        spawn_change(panel, change, "Hide", &mut next);
    }
    if let Some(more) = view
        .changes
        .len()
        .checked_sub(MAX_CHANGES)
        .filter(|more| *more > 0)
    {
        label(panel, format!("... and {more} more"), DIM);
    }
    if !view.hidden.is_empty() || state.shows_hidden_changes() {
        row(panel, |row| {
            label(
                row,
                format!("Hidden by the filter ({})", view.hidden.len()),
                DIM,
            );
            panel_button(
                row,
                Control::HiddenChanges,
                control_text(Control::HiddenChanges, state),
                state.shows_hidden_changes(),
            );
        });
    }
    if state.shows_hidden_changes() {
        for change in view.hidden.iter().take(MAX_CHANGES) {
            spawn_change(panel, change, "Show", &mut next);
        }
        if let Some(more) = view
            .hidden
            .len()
            .checked_sub(MAX_CHANGES)
            .filter(|more| *more > 0)
        {
            label(panel, format!("... and {more} more"), DIM);
        }
    }
    label(panel, format!("As code: {}", state.noise().to_code()), DIM);
}

fn spawn_change(
    panel: &mut ChildSpawnerCommands<'_>,
    change: &SnapshotChange,
    action: &str,
    next: &mut usize,
) {
    let text = change_text(change);
    if change.type_path.is_none() {
        label(panel, text, TEXT);
        return;
    }
    let index = *next;
    *next += 1;
    row(panel, |row| {
        panel_button(row, Control::NoiseType(index), action, false);
        label(row, text, TEXT);
    });
}

fn spawn_trace_tree(panel: &mut ChildSpawnerCommands<'_>, view: &StepView<'_>, world: TraceWorld) {
    let (point, words) = match world {
        TraceWorld::Before => (view.before, "UI before the step"),
        TraceWorld::After => (view.after, "UI after the step"),
    };
    let Some(point) = point else {
        label(panel, "The step has not finished yet", DIM);
        return;
    };
    label(panel, format!("{words} (frame {})", point.frame), DIM);
    for line in point.ui.iter().take(MAX_TREE_LINES) {
        let indent = TREE_INDENT.repeat(line.depth);
        label(panel, format!("{indent}{}", line.describe()), TEXT);
    }
    if let Some(more) = point
        .ui
        .len()
        .checked_sub(MAX_TREE_LINES)
        .filter(|more| *more > 0)
    {
        label(panel, format!("... and {more} more"), DIM);
    }
}

fn change_text(change: &SnapshotChange) -> String {
    let words = |value: &Option<String>| value.clone().unwrap_or_else(|| "(none)".into());
    format!(
        "{}: {} -> {}",
        change.key,
        words(&change.before),
        words(&change.after)
    )
}
