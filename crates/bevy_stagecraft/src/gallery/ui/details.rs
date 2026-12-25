//! The details panel redraws on `DetailsKey`, not every frame; the Scenario tab
//! then rewrites its lines in place, so a click on a step survives playback.

use bevy::{
    color::Color,
    ecs::{
        component::Component,
        entity::Entity,
        hierarchy::ChildSpawnerCommands,
        query::With,
        system::{Commands, Local, Query, Res, ResMut},
    },
    picking::{events::PointerClick, pointer::PointerButton},
    prelude::On,
    text::TextColor,
    ui::{BorderRadius, Node, UiRect, px, widget::Text},
};

use super::{
    controls::{Control, control_action, panel_button},
    outcomes,
    pick::spawn_pick_panel,
    trace::{TraceKey, noise_types, shown_step, spawn_trace_panel, step_titles, trace_key},
    widgets::{BORDER, DIM, PADDING, TEXT, label, outcome_mark, shade},
};
use crate::{
    check::{Check, pick::Picked},
    gallery::{
        Gallery, GalleryEntry, GalleryState,
        state::{GalleryTab, Suggestions},
    },
    overlay::OverlayTheme,
    player::{CheckKind, CheckRecord, Outcome, ScenarioPlayer, ScenarioReport},
    scenario::{Scenario, Step, flatten},
    targets::NotUnderTest,
    trace::StepView,
    wording::{TargetDescriptions, step_line},
};

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct Details;

/// A text of the Scenario tab that the run changes, by its index.
#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) enum ScenarioLine {
    Check(usize),
    Step(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::gallery) struct DetailsKey {
    selected: Option<usize>,
    suggestions: Option<Suggestions>,
    picking: bool,
    picked: Option<Picked>,
    revision: u32,
    tab: GalleryTab,
    trace: Option<TraceKey>,
    errors: Vec<String>,
}

/// What the run changes on the Scenario tab. A change here must not respawn rows.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::gallery) struct RunKey {
    steps: Vec<Outcome>,
    checks: Vec<CheckRecord>,
}

fn redraw(
    commands: &mut Commands,
    details: &Query<Entity, With<Details>>,
    errors: &[String],
    theme: &OverlayTheme,
    fill: impl Fn(&mut ChildSpawnerCommands<'_>),
) {
    for entity in details {
        commands
            .entity(entity)
            .despawn_children()
            .with_children(|panel| {
                for error in errors {
                    label(panel, error.clone(), theme.fail_text);
                }
                fill(panel);
            });
    }
}

pub(in crate::gallery) fn update_details(
    mut commands: Commands,
    mut state: ResMut<GalleryState>,
    report: Res<ScenarioReport>,
    gallery: Res<Gallery>,
    theme: Res<OverlayTheme>,
    descriptions: Option<Res<TargetDescriptions>>,
    player: Option<Res<ScenarioPlayer>>,
    details: Query<Entity, With<Details>>,
    mut lines: Query<(&ScenarioLine, &mut Text, &mut TextColor)>,
    mut shown: Local<Option<DetailsKey>>,
    mut drawn: Local<Option<RunKey>>,
) {
    let tracing_tab =
        state.tab() == GalleryTab::Trace && !state.is_picking() && state.suggestions().is_none();
    let trace = state
        .trace()
        .or_else(|| player.as_deref().and_then(ScenarioPlayer::trace));
    let step = shown_step(&state, &report, player.as_deref());
    let trace_key = tracing_tab.then(|| trace_key(&state, &report, trace, step));
    let errors = report.errors_outside_steps();
    let key = DetailsKey {
        selected: state.selected(),
        suggestions: state.suggestions().cloned(),
        picking: state.is_picking(),
        picked: state.picked().cloned(),
        revision: state.revision,
        tab: state.tab(),
        trace: trace_key,
        errors: errors.clone(),
    };
    let run = (!tracing_tab).then(|| RunKey {
        steps: outcomes(&report),
        checks: report.checks.clone(),
    });
    let rebuild = shown.as_ref() != Some(&key);
    if !rebuild && *drawn == run {
        return;
    }
    *shown = Some(key);
    *drawn = run;
    if !rebuild {
        if let Some(entry) = state.selected().and_then(|index| gallery.get(index)) {
            let descriptions = descriptions.as_deref().cloned().unwrap_or_default();
            rewrite_scenario(&mut lines, &entry.scenario, &report, &theme, &descriptions);
        }
        return;
    }
    if state.is_picking() {
        let destination = if state.is_recording() {
            "the recording, here"
        } else {
            "the expect"
        };
        redraw(&mut commands, &details, &errors, &theme, |panel| {
            spawn_pick_panel(panel, state.picked(), destination, &theme);
        });
        return;
    }
    if let Some(suggestions) = state.suggestions() {
        redraw(&mut commands, &details, &errors, &theme, |panel| {
            spawn_checklist(panel, suggestions);
        });
        return;
    }
    let descriptions = descriptions.as_deref().cloned().unwrap_or_default();
    if tracing_tab {
        let view = step.zip(trace).and_then(|(step, trace)| {
            StepView::new(step, &report.steps, trace, &descriptions, state.noise())
        });
        let titles = step_titles(&report, &descriptions);
        let types = noise_types(view.as_ref(), state.shows_hidden_changes());
        redraw(&mut commands, &details, &errors, &theme, |panel| {
            spawn_trace_panel(panel, &titles, view.as_ref(), &state, &theme);
        });
        if state.noise_types != types {
            state.noise_types = types;
        }
        return;
    }
    let Some((index, entry)) = state
        .selected()
        .and_then(|index| Some((index, gallery.get(index)?)))
    else {
        redraw(&mut commands, &details, &errors, &theme, |panel| {
            label(panel, "Pick a scenario to see its checks and steps", DIM);
        });
        return;
    };
    let name = gallery.distinct_name(index).unwrap_or_default();
    redraw(&mut commands, &details, &errors, &theme, |panel| {
        spawn_scenario(panel, &name, entry, &report, &theme, &descriptions);
    });
}

fn spawn_scenario(
    panel: &mut ChildSpawnerCommands<'_>,
    name: &str,
    entry: &GalleryEntry,
    report: &ScenarioReport,
    theme: &OverlayTheme,
    descriptions: &TargetDescriptions,
) {
    let scenario = &entry.scenario;
    label(panel, name.to_owned(), TEXT);
    if !entry.description.is_empty() {
        label(panel, entry.description.clone(), DIM);
    }
    let checks = check_lines(scenario, report, theme, descriptions);
    if checks.is_empty() {
        label(panel, "No checks", DIM);
    }
    for (index, (words, tint)) in checks.into_iter().enumerate() {
        let line = label(panel, words, tint);
        panel
            .commands()
            .entity(line)
            .insert(ScenarioLine::Check(index));
    }
    let steps = step_lines(scenario, report, theme, descriptions);
    if !steps.is_empty() {
        label(panel, "Steps (click to play up to one and pause)", DIM);
    }
    for (index, words) in steps.into_iter().enumerate() {
        let (_, line) = panel_button(panel, Control::JumpTo(index), words, false);
        panel
            .commands()
            .entity(line)
            .insert(ScenarioLine::Step(index));
    }
}

fn rewrite_scenario(
    lines: &mut Query<(&ScenarioLine, &mut Text, &mut TextColor)>,
    scenario: &Scenario,
    report: &ScenarioReport,
    theme: &OverlayTheme,
    descriptions: &TargetDescriptions,
) {
    let checks = check_lines(scenario, report, theme, descriptions);
    let steps = step_lines(scenario, report, theme, descriptions);
    for (line, mut text, mut color) in lines {
        let wanted = match *line {
            ScenarioLine::Check(index) => checks.get(index).cloned(),
            ScenarioLine::Step(index) => steps.get(index).map(|words| (words.clone(), TEXT)),
        };
        let Some((words, tint)) = wanted else {
            continue;
        };
        if text.0 != words {
            text.0 = words;
        }
        if color.0 != tint {
            color.0 = tint;
        }
    }
}

fn check_lines(
    scenario: &Scenario,
    report: &ScenarioReport,
    theme: &OverlayTheme,
    descriptions: &TargetDescriptions,
) -> Vec<(String, Color)> {
    let step_checks = flatten(scenario.script())
        .into_iter()
        .filter_map(|flat| match flat.step {
            Step::Check(check) => Some((CheckKind::Step, check.words(descriptions))),
            _ => None,
        });
    let expects = scenario
        .expects()
        .into_iter()
        .map(|check| (CheckKind::Expect, check.words(descriptions)));
    let mut seen_step = 0;
    let mut seen_expect = 0;
    let mut lines = Vec::new();
    for (kind, name) in step_checks.chain(expects) {
        let nth = match kind {
            CheckKind::Step => &mut seen_step,
            CheckKind::Expect => &mut seen_expect,
        };
        let record = report
            .checks
            .iter()
            .filter(|record| record.kind == kind)
            .nth(*nth);
        *nth += 1;
        let (mark, tint, why) = match record.map(|record| &record.outcome) {
            Some(Outcome::Pass) => (theme.pass_mark.clone(), theme.pass_text, String::new()),
            Some(Outcome::Fail(message)) => (
                theme.fail_mark.clone(),
                theme.fail_text,
                format!(": {message}"),
            ),
            Some(Outcome::Skipped) | None => (theme.skipped_mark.clone(), DIM, String::new()),
        };
        lines.push((format!("{mark} {name}{why}"), tint));
    }
    lines
}

fn step_lines(
    scenario: &Scenario,
    report: &ScenarioReport,
    theme: &OverlayTheme,
    descriptions: &TargetDescriptions,
) -> Vec<String> {
    let flat = flatten(scenario.script());
    flat.iter()
        .enumerate()
        .map(|(index, step)| {
            let outcome = report
                .steps
                .get(index)
                .map_or(&Outcome::Skipped, |record| &record.outcome);
            let (mark, _) = outcome_mark(outcome, theme);
            let earlier = flat
                .get(..index)
                .into_iter()
                .flatten()
                .map(|earlier| earlier.step);
            let group: Vec<String> = step.group.iter().map(|name| (*name).to_owned()).collect();
            let title = step_line(step.step, earlier, &group, Some(index + 1), descriptions);
            format!("{mark} {title}")
        })
        .collect()
}

/// ASCII: the bundled font has no tick.
const TICKED: &str = "[x]";

const UNTICKED: &str = "[ ]";

/// A tick replaces the status line, so the files written are named here too.
fn spawn_written(panel: &mut ChildSpawnerCommands<'_>, suggestions: &Suggestions) {
    let path = suggestions.session().path.display();
    label(panel, format!("Saved {path}"), DIM);
    let others: Vec<String> = suggestions
        .also_saved()
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    if !others.is_empty() {
        label(panel, format!("Also saved {}", others.join(", ")), DIM);
    }
}

fn spawn_checklist(panel: &mut ChildSpawnerCommands<'_>, suggestions: &Suggestions) {
    spawn_written(panel, suggestions);
    if suggestions.checkpoints() == 0 {
        if suggestions.is_empty() {
            label(panel, "Nothing changed that a check could say", DIM);
            return;
        }
        label(panel, "Suggested checks (click to tick or untick)", TEXT);
        spawn_rows(panel, suggestions.entries(), Control::Suggestion);
        return;
    }
    label(panel, "Suggested checks (click to tick or untick)", TEXT);
    for checkpoint in 0..suggestions.checkpoints() {
        let number = checkpoint + 1;
        if suggestions.checkpoint_entries(checkpoint).next().is_none() {
            label(panel, format!("Checkpoint {number}: nothing changed"), DIM);
            continue;
        }
        label(panel, format!("Checkpoint {number}"), DIM);
        spawn_rows(panel, suggestions.checkpoint_entries(checkpoint), |index| {
            Control::CheckpointSuggestion(checkpoint, index)
        });
    }
    if suggestions.is_empty() {
        label(panel, "At the end: nothing changed", DIM);
    } else {
        label(panel, "At the end", DIM);
        spawn_rows(panel, suggestions.entries(), Control::Suggestion);
    }
}

fn spawn_rows<'a>(
    panel: &mut ChildSpawnerCommands<'_>,
    entries: impl Iterator<Item = (&'a Check, bool)>,
    control: impl Fn(usize) -> Control,
) {
    for (index, (check, ticked)) in entries.enumerate() {
        let control = control(index);
        panel
            .spawn((
                control,
                NotUnderTest,
                Node {
                    padding: UiRect::axes(px(PADDING - BORDER), px(0)),
                    border: UiRect::all(px(BORDER)),
                    border_radius: BorderRadius::all(px(3)),
                    ..Node::default()
                },
                shade(ticked),
            ))
            .observe(
                move |click: On<PointerClick>, mut state: ResMut<GalleryState>| {
                    if click.button == PointerButton::Primary {
                        let action = control_action(control, &state);
                        state.request(action);
                    }
                },
            )
            .with_children(|row| {
                let mark = if ticked { TICKED } else { UNTICKED };
                label(row, format!("{mark} {check}"), TEXT);
            });
    }
}
