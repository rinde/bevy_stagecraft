//! Pick mode: turning it on and placing a picked check.

use bevy::ecs::world::World;

use super::playback::set_drive;
use crate::{
    check::Check,
    gallery::{
        catalogue::Gallery,
        pick::spelled,
        run::Drive,
        state::{GalleryAction, GalleryState, Picking},
    },
    player::ScenarioPlayer,
    session,
};

/// Needs a selected scenario without a recording; pauses it so a picked check
/// is about the state on screen.
pub(super) fn toggle_pick(world: &mut World, state: &mut GalleryState, recording: bool) {
    if state.is_picking() {
        state.picking = Picking::Off;
        state.status.clear();
        return;
    }
    if !recording && state.selected().is_none() {
        "Select a scenario or start recording to pick".clone_into(&mut state.status);
        return;
    }
    if !recording && !state.is_taken_over() {
        set_drive(world, state, Drive::Paused);
    }
    state.picking = Picking::On { picked: None };
    "Pick: point at a node in the app window and click it (Escape ends)"
        .clone_into(&mut state.status);
}

fn place_check(world: &mut World, state: &mut GalleryState, check: Check, recording: bool) {
    let written = spelled(&check);
    if recording {
        if let Err(error) = session::add_check(world, check.clone()) {
            state.status = format!("Cannot add the check: {error}");
            return;
        }
        state.status = format!("Added Check({written}) to the recording here");
    } else {
        let Some(index) = state.selected() else {
            "Select a scenario to add the check to".clone_into(&mut state.status);
            return;
        };
        let name = world
            .get_resource_mut::<Gallery>()
            .and_then(|mut gallery| {
                let entry = gallery.get_mut(index)?;
                entry.add_expect(check.clone());
                Some(entry.scenario.name().to_owned())
            })
            .unwrap_or_default();
        if let Some(mut player) = world.get_resource_mut::<ScenarioPlayer>() {
            player.add_expect(check.clone());
        }
        state.revision = state.revision.wrapping_add(1);
        state.status = format!("Added {written} to the expect of {name}; Export RON writes it out");
    }
    if let Some(picked) = state.picked_mut() {
        picked.mark_added(check);
    }
}

pub(super) fn apply_pick(
    world: &mut World,
    state: &mut GalleryState,
    action: &GalleryAction,
    recording: bool,
) {
    let chosen = match *action {
        GalleryAction::PickTarget(index) => {
            if let Some(picked) = state.picked_mut() {
                picked.choose_target(world, index);
            }
            None
        }
        GalleryAction::StepFormField { form, field, up } => {
            if let Some(picked) = state.picked_mut() {
                picked.step_field(world, form, field, up);
            }
            None
        }
        GalleryAction::AddPickedCheck(index) => state
            .picked()
            .and_then(|picked| picked.checks().get(index).cloned()),
        GalleryAction::AddFormCheck(index) => state
            .picked()
            .and_then(|picked| picked.forms().get(index))
            .and_then(|form| form.check.clone().ok()),
        _ => None,
    };
    if let Some(check) = chosen {
        place_check(world, state, check, recording);
    }
}
