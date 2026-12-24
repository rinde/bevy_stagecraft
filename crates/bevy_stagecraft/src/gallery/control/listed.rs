//! **Run all** and **Run failed**: the listed scenarios, one after another, in an open window.

use bevy::ecs::world::World;

use super::{
    Forget, Verdict, forget,
    playback::{select, select_variant, set_drive},
};
use crate::gallery::{
    catalog::Gallery,
    run::Drive,
    state::{GalleryState, ListedKind, ListedRun, ScenarioResult},
};

fn queue(gallery: &Gallery, state: &GalleryState, kind: ListedKind) -> Vec<(usize, usize)> {
    gallery
        .listed(state.filter(), state.tag_in_force(gallery))
        .into_iter()
        .flat_map(|entry| (0..gallery.variant_count()).map(move |variant| (entry, variant)))
        .filter(|key| kind == ListedKind::All || state.failed_last.contains(key))
        .collect()
}

pub(super) fn start(world: &mut World, state: &mut GalleryState, kind: ListedKind) -> Verdict {
    if let Some(why) = world.get_resource::<Gallery>().and_then(Gallery::refusal) {
        state.status = why;
        return Verdict::Refused;
    }
    let queue = world
        .get_resource::<Gallery>()
        .map_or_default(|gallery| queue(gallery, state, kind));
    if queue.is_empty() {
        match kind {
            ListedKind::All => "No scenario in the list to run",
            ListedKind::Failed => "No scenario in the list has failed",
        }
        .clone_into(&mut state.status);
        return Verdict::Refused;
    }
    // A running one has `state.variant` on the variant it plays.
    let chosen = state
        .listed
        .as_ref()
        .filter(|_| state.is_running_listed())
        .map_or(state.variant, |run| run.chosen);
    state.status.clear();
    state.listed = Some(ListedRun::new(kind, queue, chosen));
    // Its first scenario may be the selected one, scrolled out of view.
    state.reveal_selected();
    if !play_next(world, state) {
        leave_paused(world, state);
    }
    Verdict::Accepted
}

/// Ends on the user's variant, paused: a looping replay would take the end of the run off the screen.
pub(super) fn leave_paused(world: &mut World, state: &mut GalleryState) {
    set_drive(world, state, Drive::Paused);
    let Some(chosen) = state
        .listed
        .as_ref()
        .filter(|run| run.is_done())
        .map(|run| run.chosen)
    else {
        return;
    };
    if chosen == state.variant {
        return;
    }
    state.variant = chosen;
    if let Some(entry) = state.selected() {
        forget(state, Forget::Trace);
        if select(world, state, entry) == Verdict::Accepted {
            set_drive(world, state, Drive::Paused);
        }
    }
}

/// Plays the entry in the user's variant, not the one a list run has reached.
pub(super) fn choose(world: &mut World, state: &mut GalleryState, index: usize) -> Verdict {
    let shown = state.variant;
    if let Some(run) = state.listed.as_ref() {
        state.variant = run.chosen;
    }
    let verdict = select(world, state, index);
    if verdict == Verdict::Refused {
        state.variant = shown;
    }
    verdict
}

pub(super) fn choose_variant(
    world: &mut World,
    state: &mut GalleryState,
    variant: usize,
) -> Verdict {
    let verdict = select_variant(world, state, variant);
    if verdict == Verdict::Accepted
        && let Some(run) = state.listed.as_mut()
    {
        run.chosen = variant;
    }
    verdict
}

/// Counts the scenario that just ended and starts the next one; `false` once none is left.
pub(super) fn advance(world: &mut World, state: &mut GalleryState, ended: ScenarioResult) -> bool {
    if let Some(run) = state.listed.as_mut() {
        run.count(ended);
    }
    play_next(world, state)
}

fn play_next(world: &mut World, state: &mut GalleryState) -> bool {
    while let Some((entry, variant)) = state.listed.as_ref().and_then(ListedRun::next) {
        let without_playing = world.get_resource::<Gallery>().and_then(|gallery| {
            let found = gallery.get(entry)?;
            if found.is_unloaded() && found.error().is_some() {
                return Some(ScenarioResult::Failed);
            }
            let skips = gallery
                .variant(variant)
                .is_some_and(|variant| variant.skips(&found.scenario));
            (skips || found.scenario.disabled().is_some()).then_some(ScenarioResult::Skipped)
        });
        if let Some(result) = without_playing {
            state.record_result((entry, variant), result);
            if let Some(run) = state.listed.as_mut() {
                run.count(result);
            }
            continue;
        }
        state.variant = variant;
        forget(state, Forget::Trace);
        if select(world, state, entry) == Verdict::Accepted {
            return true;
        }
        if let Some(run) = state.listed.as_mut() {
            run.count(ScenarioResult::Failed);
        }
    }
    if let Some(run) = state.listed.as_mut() {
        run.finish();
    }
    false
}
