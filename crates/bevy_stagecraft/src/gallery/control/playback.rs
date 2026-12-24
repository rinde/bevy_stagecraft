//! `release_held` cancels every finger the script holds so the app sees a cancel.
//! A jump pauses at its step and is refused while recording.

use bevy::{
    ecs::{entity::Entity, query::With, world::World},
    input::{ButtonInput, keyboard::KeyCode, mouse::MouseButton, touch::Touches},
    log::warn,
    math::Vec2,
    picking::{
        events::{Pointer, PointerCancel, PointerState},
        pointer::{PointerAction, PointerButton, PointerId, PointerInput, PointerLocation},
    },
    text::RemSize,
    window::{PrimaryWindow, Window},
};

use super::Verdict;
use crate::{
    extension::call_app,
    gallery::{
        GalleryReset,
        catalog::Gallery,
        run::{Drive, Run, RunPhase, SETTLE_UPDATES},
        state::{GalleryState, PendingStep, ScenarioResult},
    },
    input::SyntheticInput,
    player::{ScenarioPlayer, ScenarioReport, sync_error_handler},
    scenario::Scenario,
    script::check_scale_factor,
    variant::Variant,
    window_change::set_window,
};

/// A state or message set on a release takes effect only in the next update.
const RELEASE_UPDATES: u8 = 2;

/// Every change of drive goes through here, so a jump left behind never halts the player.
pub(super) fn set_drive(world: &mut World, state: &mut GalleryState, to: Drive) {
    state.drop_playback_status();
    let jumping = state.jumping_to().is_some();
    let Run::Active { drive, .. } = &mut state.run else {
        return;
    };
    *drive = to;
    if jumping
        && !matches!(to, Drive::Jumping(_))
        && let Some(mut player) = world.get_resource_mut::<ScenarioPlayer>()
    {
        player.pause_before(None);
    }
}

pub(super) fn give_to_user(world: &mut World, state: &mut GalleryState) {
    if let Run::Skipped { taken_over, .. } = &mut state.run {
        *taken_over = true;
    }
    set_drive(world, state, Drive::TakenOver);
}

fn give_to_script(world: &mut World, state: &mut GalleryState) {
    if let Run::Skipped { taken_over, .. } = &mut state.run {
        *taken_over = false;
    }
    set_drive(world, state, Drive::Playing);
}

/// Returns whether anything was held.
pub(super) fn release_held(world: &mut World) -> bool {
    let buttons: Vec<MouseButton> = world
        .get_resource::<ButtonInput<MouseButton>>()
        .map_or_default(|input| input.get_pressed().copied().collect());
    let keys: Vec<KeyCode> = world
        .get_resource::<ButtonInput<KeyCode>>()
        .map_or_default(|input| input.get_pressed().copied().collect());
    let fingers: Vec<(u64, Vec2)> = world.get_resource::<Touches>().map_or_default(|touches| {
        touches
            .iter()
            .map(|touch| (touch.id(), touch.position()))
            .collect()
    });
    let held = !(buttons.is_empty() && keys.is_empty() && fingers.is_empty());
    if let Some(mut input) = world.get_resource_mut::<SyntheticInput>() {
        for (finger, position) in fingers {
            input.touch_cancel(finger, position);
        }
        for button in buttons {
            input.release_button(button);
        }
        for key in keys {
            input.release_key(key);
        }
    }
    if let Some(mut player) = world.get_resource_mut::<ScenarioPlayer>() {
        player.forget_pressed();
    }
    held
}

/// Ends the mouse's presses and drags, so that the release that follows clicks and drops nothing.
pub(super) fn cancel_mouse_presses(world: &mut World) {
    let Some(location) = world
        .query::<(&PointerId, &PointerLocation)>()
        .iter(world)
        .find(|(id, _)| **id == PointerId::Mouse)
        .and_then(|(_, pointer)| pointer.location.clone())
    else {
        return;
    };
    // Picking clears its state on a canceled pointer, but triggers nothing: its hover is emptied.
    let pressed: Vec<PointerCancel> =
        world
            .get_resource::<PointerState>()
            .map_or_default(|state| {
                [
                    PointerButton::Primary,
                    PointerButton::Secondary,
                    PointerButton::Middle,
                ]
                .into_iter()
                .filter_map(|button| state.get(PointerId::Mouse, button))
                .flat_map(|held| &held.pressing)
                .map(|(&entity, (_, _, hit))| PointerCancel {
                    entity,
                    pointer: Pointer::new(PointerId::Mouse, location.clone()),
                    hit: hit.clone(),
                })
                .collect()
            });
    // Canceling takes the hover off for a frame: leave a pointer that presses nothing alone.
    if pressed.is_empty() {
        return;
    }
    for cancel in pressed {
        world.write_message(cancel.clone());
        if let Err(panic) = call_app(format_args!("an observer of a canceled press"), || {
            world.trigger(cancel);
        }) {
            warn!("{panic}");
        }
    }
    world.write_message(PointerInput::new(
        PointerId::Mouse,
        location,
        PointerAction::Cancel,
    ));
}

pub(super) fn reset_app(world: &mut World) -> Result<(), String> {
    let Some(reset) = world.get_resource::<GalleryReset>().cloned() else {
        return Ok(());
    };
    call_app(format_args!("the gallery's reset closure"), || {
        (reset.0)(world);
    })
}

pub(super) fn distinct_name(world: &World, index: usize) -> String {
    world
        .get_resource::<Gallery>()
        .and_then(|gallery| gallery.distinct_name(index))
        .unwrap_or_default()
}

pub(super) fn chosen_variant(world: &World, state: &GalleryState) -> Variant {
    world
        .get_resource::<Gallery>()
        .and_then(|gallery| gallery.variant(state.variant))
        .cloned()
        .unwrap_or_default()
}

/// Restores what the app had where the scenario sets none; the first call
/// remembers it.
fn fit_window(world: &mut World, state: &mut GalleryState, scenario: &Scenario) {
    let original_rem = *state
        .original_rem
        .get_or_insert_with(|| world.get_resource::<RemSize>().copied().unwrap_or_default());
    if scenario.fit_rem_size(world).is_none() {
        world.insert_resource(original_rem);
    }
    let scale = scenario
        .scale()
        .filter(|scale| check_scale_factor(*scale).is_ok());
    let windows: Vec<(Entity, f32, f32, Option<f32>)> = world
        .query_filtered::<(Entity, &Window), With<PrimaryWindow>>()
        .iter(world)
        .map(|(entity, window)| {
            let resolution = &window.resolution;
            (
                entity,
                resolution.width(),
                resolution.height(),
                resolution.scale_factor_override(),
            )
        })
        .collect();
    for (window, width, height, scale_override) in windows {
        let (original_width, original_height, original_scale) = *state
            .original_window
            .get_or_insert((width, height, scale_override));
        let (width, height) = scenario
            .window()
            .map_or((original_width, original_height), |(width, height)| {
                (pixels(width), pixels(height))
            });
        set_window(
            world,
            window,
            Vec2::new(width, height),
            scale.or(original_scale),
        );
    }
}

pub(super) fn select(world: &mut World, state: &mut GalleryState, index: usize) -> Verdict {
    if let Some(why) = world.get_resource::<Gallery>().and_then(Gallery::refusal) {
        state.status = why;
        return Verdict::Refused;
    }
    let Some(entry) = world
        .get_resource::<Gallery>()
        .and_then(|gallery| gallery.get(index))
        .cloned()
    else {
        bevy::log::warn!("the gallery has no entry {index}");
        return Verdict::Refused;
    };
    if let Some(error) = entry.error().filter(|_| entry.is_unloaded()) {
        let first = error.lines().next().unwrap_or_default();
        let name = distinct_name(world, index);
        state.status = format!("{name} does not load: {first}");
        return Verdict::Refused;
    }
    let releasing = if let Run::Active {
        phase: RunPhase::Releasing(left),
        ..
    } = state.run
    {
        Some(left)
    } else {
        let held = release_held(world);
        if let Some(mut player) = world.get_resource_mut::<ScenarioPlayer>() {
            player.stop();
            drop(player.take_trace());
        }
        held.then_some(RELEASE_UPDATES)
    };
    state.begin_run(index);
    state.clock_ahead = false;
    state.status.clear();
    state.setup = Ok(());
    let Some(left) = releasing else {
        set_up(world, state, index, Drive::Playing);
        return Verdict::Accepted;
    };
    // What the app panics with on the release fails the setup.
    if !chosen_variant(world, state).skips(&entry.scenario) && entry.scenario.disabled().is_none() {
        hold_panics(world);
    }
    world.insert_resource(ScenarioReport {
        name: entry.scenario.name().into(),
        ..ScenarioReport::default()
    });
    state.run = Run::Active {
        entry: index,
        phase: RunPhase::Releasing(left),
        drive: Drive::Playing,
    };
    Verdict::Accepted
}

/// Where no script starts, nothing else would hand the app its error handler back.
fn drop_held_panics(world: &mut World) {
    if let Some(mut player) = world.remove_resource::<ScenarioPlayer>() {
        if player.holds_panics() {
            for panic in player.release_panics(world) {
                warn!("{panic}");
            }
        }
        world.insert_resource(player);
    }
    sync_error_handler(world);
}

fn hold_panics(world: &mut World) {
    if let Some(mut player) = world.remove_resource::<ScenarioPlayer>() {
        player.hold_panics(world);
        world.insert_resource(player);
    }
}

/// Resets the app and sets up the entry, which [`select`] has made the selected one.
pub(super) fn set_up(world: &mut World, state: &mut GalleryState, index: usize, drive: Drive) {
    let Some(entry) = world
        .get_resource::<Gallery>()
        .and_then(|gallery| gallery.get(index))
        .cloned()
    else {
        state.run = Run::None;
        return;
    };
    let variant = chosen_variant(world, state);
    let refused = variant.problem(&entry.scenario);
    let scenario = variant.varied(&entry.scenario);
    let reset = reset_app(world);
    if let Some(mut input) = world.get_resource_mut::<SyntheticInput>() {
        input.forget_cursor();
    }
    fit_window(world, state, &scenario);
    let disabled = entry.scenario.disabled();
    if variant.skips(&entry.scenario) || disabled.is_some() {
        drop_held_panics(world);
        world.insert_resource(ScenarioReport {
            name: scenario.name().into(),
            ..ScenarioReport::default()
        });
        state.run = Run::Skipped {
            entry: index,
            taken_over: drive == Drive::TakenOver,
        };
        state.record_result((index, state.variant), ScenarioResult::Skipped);
        let name = distinct_name(world, index);
        state.status = disabled.map_or_else(
            || format!("Skipped: {name} does not run in this variant"),
            |disabled| format!("Not run: {name} ({})", disabled.describe()),
        );
        if let Err(error) = reset {
            state.status = format!("Reset failed: {error}");
        }
        return;
    }
    hold_panics(world);
    // A half-reset world is not one to set up.
    let mut setup = reset.and_then(|()| {
        refused.map_or_else(
            || scenario.run_setup(world),
            |problem| Err(problem.to_string()),
        )
    });
    let mut view = Ok(());
    if setup.is_ok() {
        match scenario.run_view_catching(world) {
            Ok(arranged) => view = arranged,
            Err(panic) => setup = Err(panic),
        }
    }
    world.insert_resource(ScenarioReport {
        name: scenario.name().into(),
        ..ScenarioReport::default()
    });
    state.run = Run::Active {
        entry: index,
        phase: RunPhase::Settling(SETTLE_UPDATES),
        drive,
    };
    match (&setup, view) {
        (Err(error), _) => state.status = format!("Setup failed: {error}"),
        (Ok(()), Err(error)) => state.status = format!("View failed: {error}"),
        (Ok(()), Ok(())) => {}
    }
    state.setup = setup;
}

pub(super) fn select_variant(
    world: &mut World,
    state: &mut GalleryState,
    variant: usize,
) -> Verdict {
    let count = world
        .get_resource::<Gallery>()
        .map_or(1, Gallery::variant_count);
    if variant >= count {
        warn!("the gallery has no variant {variant}");
        return Verdict::Refused;
    }
    state.variant = variant;
    state
        .selected()
        .map_or(Verdict::Accepted, |index| select(world, state, index))
}

pub(super) fn restart(world: &mut World, state: &mut GalleryState) -> Verdict {
    state
        .selected()
        .map_or(Verdict::Refused, |index| select(world, state, index))
}

pub(super) fn jump_to(world: &mut World, state: &mut GalleryState, step: usize) -> Verdict {
    let Some(index) = state.selected() else {
        "Select a scenario to jump in".clone_into(&mut state.status);
        return Verdict::Refused;
    };
    let verdict = select(world, state, index);
    if verdict == Verdict::Accepted && state.run.drive().is_some() {
        set_drive(world, state, Drive::Jumping(step));
        // A failed setup or view stays on the line.
        if state.status.is_empty() {
            state.set_playback_status(format!("Playing up to step {}", step + 1));
        }
    }
    verdict
}

pub(super) fn toggle_play(world: &mut World, state: &mut GalleryState) -> Verdict {
    match state.run {
        Run::Active {
            drive: Drive::TakenOver,
            ..
        }
        | Run::Skipped {
            taken_over: true, ..
        } => give_to_script(world, state),
        Run::None | Run::Skipped { .. } => return Verdict::Refused,
        Run::Active {
            entry,
            phase: RunPhase::Finished(_),
            ..
        } if !state.looping => return select(world, state, entry),
        Run::Active {
            drive: Drive::Playing | Drive::Jumping(_),
            ..
        } => set_drive(world, state, Drive::Paused),
        Run::Active { .. } => set_drive(world, state, Drive::Playing),
    }
    Verdict::Accepted
}

pub(super) fn step(world: &mut World, state: &mut GalleryState, whole: bool) -> Verdict {
    if state.run.drive().is_none() || state.is_finished() {
        return Verdict::Refused;
    }
    let pending = if whole {
        let player = world.get_resource::<ScenarioPlayer>();
        PendingStep::Step {
            from_started: player.map_or(0, ScenarioPlayer::steps_started),
            from_boundary: player.is_none_or(ScenarioPlayer::at_step_boundary),
        }
    } else {
        PendingStep::Frame
    };
    set_drive(world, state, Drive::Stepping(pending));
    Verdict::Accepted
}

pub(super) fn take_over(world: &mut World, state: &mut GalleryState) -> Verdict {
    if state.selected().is_none() || state.is_taken_over() {
        return Verdict::Refused;
    }
    give_to_user(world, state);
    release_held(world);
    Verdict::Accepted
}

pub(super) fn resume(world: &mut World, state: &mut GalleryState) -> Verdict {
    if !state.is_taken_over() {
        return Verdict::Refused;
    }
    give_to_script(world, state);
    Verdict::Accepted
}

/// Sizes above 65535 are not real windows.
fn pixels(size: u32) -> f32 {
    f32::from(u16::try_from(size).unwrap_or(u16::MAX))
}
