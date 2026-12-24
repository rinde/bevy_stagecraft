//! Playing every entry once and ending the app with the result.

use bevy::{
    app::AppExit,
    ecs::{message::Messages, world::World},
    log::{error, info, warn},
};

use super::playback::select;
use crate::{
    gallery::{
        catalogue::Gallery,
        run::Run,
        state::{GalleryState, ScenarioOutcome},
    },
    player::ScenarioReport,
    scenario::Scenario,
};

fn hidden_by_tag(gallery: &Gallery, state: &GalleryState, scenario: &Scenario) -> bool {
    state
        .tag_in_force(gallery)
        .is_some_and(|tag| !scenario.tag_names().iter().any(|own| own == tag))
}

/// Why the filter and the tag leave no entry for a run-all.
fn nothing_to_play(gallery: &Gallery, state: &GalleryState) -> Option<String> {
    if gallery.is_empty() {
        return Some("The gallery has no scenarios to run".to_owned());
    }
    let any = gallery
        .matching(&state.filter)
        .into_iter()
        .filter_map(|index| gallery.get(index))
        .any(|entry| !hidden_by_tag(gallery, state, &entry.scenario));
    (!any).then(|| {
        let tag = state
            .tag_in_force(gallery)
            .map_or_else(String::new, |tag| format!(" and the tag {tag:?}"));
        format!("No scenario matches the filter {:?}{tag}", state.filter)
    })
}

fn outcome_name(gallery: Option<&Gallery>, entry: usize, variant: usize) -> Option<String> {
    let gallery = gallery?;
    let name = gallery.listed_names().into_iter().nth(entry)?;
    Some(
        gallery
            .variant(variant)
            .cloned()
            .unwrap_or_default()
            .label(&name),
    )
}

fn played_name(world: &World, state: &GalleryState, report: &ScenarioReport) -> String {
    state
        .selected()
        .and_then(|entry| outcome_name(world.get_resource::<Gallery>(), entry, state.variant))
        .unwrap_or_else(|| report.name.clone())
}

pub(super) fn record_outcome(world: &World, state: &mut GalleryState) {
    let Some(report) = world.get_resource::<ScenarioReport>() else {
        return;
    };
    let should_fail = state
        .selected()
        .and_then(|index| world.get_resource::<Gallery>()?.get(index))
        .and_then(|entry| entry.scenario.should_fail_reason());
    let failures = report.failure_lines(should_fail);
    let name = played_name(world, state, report);
    if let Some(run) = state.run_all.as_mut() {
        run.report.outcomes.push(ScenarioOutcome {
            name,
            failures,
            skipped: false,
        });
    }
}

/// An exit that gets this far ends the app: report what a run-all leaves unplayed.
pub(in crate::gallery) fn cut_run_short(world: &mut World) {
    if world
        .get_resource::<Messages<AppExit>>()
        .is_none_or(Messages::is_empty)
    {
        return;
    }
    let Some(mut state) = world.remove_resource::<GalleryState>() else {
        return;
    };
    let playing = matches!(state.run, Run::Active { .. });
    let unfinished = world
        .get_resource::<ScenarioReport>()
        .filter(|_| playing)
        .map(|report| played_name(world, &state, report));
    if let Some(run) = state.run_all.as_mut() {
        if let Some(name) = unfinished {
            run.report.outcomes.push(ScenarioOutcome {
                name,
                failures: vec!["not finished: the run ended early".to_owned()],
                skipped: false,
            });
        }
        run.cut_short = true;
        run_next(world, &mut state);
    }
    world.insert_resource(state);
}

const fn advance_slot(state: &mut GalleryState) {
    if let Some(run) = state.run_all.as_mut() {
        run.slot += 1;
    }
}

pub(super) fn run_next(world: &mut World, state: &mut GalleryState) {
    let refusal = world.get_resource::<Gallery>().and_then(Gallery::refusal);
    loop {
        let Some(next) = state.run_all.as_ref().map(|run| run.slot) else {
            return;
        };
        if refusal.is_some() {
            break;
        }
        let variants = world
            .get_resource::<Gallery>()
            .map_or(1, Gallery::variant_count);
        let (entry, at) = (next / variants, next % variants);
        let filtered_out = world.get_resource::<Gallery>().is_some_and(|gallery| {
            gallery.get(entry).is_some() && !gallery.matching(&state.filter).contains(&entry)
        });
        if filtered_out {
            advance_slot(state);
            continue;
        }
        let Some((scenario, variant, broken)) =
            world.get_resource::<Gallery>().and_then(|gallery| {
                let found = gallery.get(entry)?;
                let broken = found
                    .error()
                    .filter(|_| found.is_unloaded())
                    .map(str::to_owned);
                let variant = gallery.variant(at).cloned().unwrap_or_default();
                Some((found.scenario.clone(), variant, broken))
            })
        else {
            break;
        };
        advance_slot(state);
        let name = outcome_name(world.get_resource::<Gallery>(), entry, at)
            .unwrap_or_else(|| variant.label(scenario.name()));
        if let Some(error) = broken {
            if let Some(run) = state.run_all.as_mut() {
                run.report.outcomes.push(ScenarioOutcome {
                    name,
                    failures: vec![format!("does not load: {error}")],
                    skipped: false,
                });
            }
            continue;
        }
        let hidden = world
            .get_resource::<Gallery>()
            .is_some_and(|gallery| hidden_by_tag(gallery, state, &scenario));
        if variant.skips(&scenario) || scenario.disabled().is_some() || hidden {
            if let Some(run) = state.run_all.as_mut() {
                run.report.outcomes.push(ScenarioOutcome {
                    name,
                    failures: Vec::new(),
                    skipped: true,
                });
            }
            continue;
        }
        if let Some(run) = state.run_all.as_mut().filter(|run| run.cut_short) {
            run.report.outcomes.push(ScenarioOutcome {
                name,
                failures: vec!["not played: the run ended early".to_owned()],
                skipped: false,
            });
            continue;
        }
        state.variant = at;
        select(world, state, entry);
        return;
    }
    let report = state.run_all.take().unwrap_or_default().report;
    // A file that does not load is reported as a failure whatever the tag.
    let nothing = refusal.or_else(|| {
        world
            .get_resource::<Gallery>()
            .and_then(|gallery| nothing_to_play(gallery, state))
            .filter(|_| report.passed())
    });
    let exit = if let Some(why) = nothing {
        error!("{why}");
        state.status = why;
        AppExit::error()
    } else {
        state.status = format!(
            "Done: {}",
            report.summary().lines().next().unwrap_or_default()
        );
        if report.passed() {
            info!("{}", report.summary());
            AppExit::Success
        } else {
            error!("{}", report.summary());
            AppExit::error()
        }
    };
    world.insert_resource(report);
    state.exiting = true;
    if world.write_message(exit).is_none() {
        warn!("could not end the app after running every scenario");
    }
}
