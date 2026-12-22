//! `release_held` cancels every finger the script holds so the app sees a cancel.
//! A jump pauses at its step and is refused while recording.

use std::fs;

use bevy::{
    app::AppExit,
    ecs::world::World,
    input::{ButtonInput, keyboard::KeyCode, mouse::MouseButton, touch::Touches},
    log::{error, info, warn},
    math::Vec2,
    picking::input::PointerInputSettings,
    text::RemSize,
    window::{PrimaryWindow, Window},
};

use super::{
    GalleryReset,
    catalogue::Gallery,
    pick::spelled,
    state::{
        FilterFocus, GalleryAction, GalleryPhase, GalleryState, GalleryTab, PendingStep, Picking,
        Recording, ScenarioOutcome, ScenarioResult, Suggestions, TraceWorld,
    },
    ui::followed_step,
};
use crate::{
    check::{Check, suggest::NoiseFilter},
    extension::Setup,
    input::SyntheticInput,
    player::{
        ScenarioPlayer, ScenarioReport, ScenarioStatus, advance_world, sync_error_handler,
        with_panics,
    },
    save,
    scenario::Scenario,
    script::check_scale_factor,
    session::{
        self, DEFAULT_CHECKPOINT_KEY, SavedSession, SessionConfig, SessionError, SessionRecorder,
    },
    variant::Variant,
};

const RECORDING_NAME: &str = "Recording";

/// Updates before the script starts, so layout and picking have seen the new
/// UI. Matches the headless runner.
const SETTLE_UPDATES: u8 = 2;

fn release_held(world: &mut World) {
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
}

fn chosen_variant(world: &World, state: &GalleryState) -> Variant {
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
    for mut window in world
        .query_filtered::<&mut Window, bevy::ecs::query::With<PrimaryWindow>>()
        .iter_mut(world)
    {
        let resolution = &mut window.resolution;
        let (original_width, original_height, original_scale) =
            *state.original_window.get_or_insert_with(|| {
                (
                    resolution.width(),
                    resolution.height(),
                    resolution.scale_factor_override(),
                )
            });
        let (width, height) = scenario
            .window()
            .map_or((original_width, original_height), |(width, height)| {
                (pixels(width), pixels(height))
            });
        let scale = scale.or(original_scale);
        if resolution.scale_factor_override() != scale {
            resolution.set_scale_factor_override(scale);
        }
        if (resolution.width(), resolution.height()) != (width, height) {
            resolution.set(width, height);
        }
    }
}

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

fn select(world: &mut World, state: &mut GalleryState, index: usize) {
    let Some(entry) = world
        .get_resource::<Gallery>()
        .and_then(|gallery| gallery.get(index))
        .cloned()
    else {
        bevy::log::warn!("the gallery has no entry {index}");
        return;
    };
    if let Some(error) = entry.error().filter(|_| entry.is_unloaded()) {
        let first = error.lines().next().unwrap_or_default();
        state.status = format!("{} does not load: {first}", entry.scenario.name());
        return;
    }
    let variant = chosen_variant(world, state);
    let refused = variant.problem(&entry.scenario);
    let scenario = variant.varied(&entry.scenario);
    release_held(world);
    if let Some(mut player) = world.get_resource_mut::<ScenarioPlayer>() {
        player.stop();
        drop(player.take_trace());
    }
    if let Some(reset) = world.get_resource::<GalleryReset>().cloned() {
        (reset.0)(world);
    }
    if let Some(mut input) = world.get_resource_mut::<SyntheticInput>() {
        input.forget_cursor();
    }
    fit_window(world, state, &scenario);
    let disabled = entry.scenario.disabled();
    if variant.skips(&entry.scenario) || disabled.is_some() {
        world.insert_resource(ScenarioReport {
            name: scenario.name().into(),
            ..ScenarioReport::default()
        });
        state.selected = Some(index);
        state
            .results
            .insert((index, state.variant), ScenarioResult::Skipped);
        state.phase = GalleryPhase::Idle;
        state.playing = false;
        state.taken_over = false;
        state.step = None;
        state.jump = None;
        state.tick = 0;
        state.setup = Ok(false);
        state.status = disabled.map_or_else(
            || format!("Skipped: {} does not run in this variant", scenario.name()),
            |disabled| format!("Not run: {} ({})", scenario.name(), disabled.describe()),
        );
        return;
    }
    if let Some(mut player) = world.remove_resource::<ScenarioPlayer>() {
        player.hold_panics(world);
        world.insert_resource(player);
    }
    let setup = refused.map_or_else(
        || scenario.run_setup(world),
        |problem| Err(problem.to_string()),
    );
    let view = match &setup {
        Ok(_) => scenario.run_view(world),
        Err(_) => Ok(false),
    };
    world.insert_resource(ScenarioReport {
        name: scenario.name().into(),
        ..ScenarioReport::default()
    });
    state.selected = Some(index);
    state.phase = GalleryPhase::Settling(SETTLE_UPDATES);
    state.playing = true;
    state.taken_over = false;
    state.step = None;
    state.jump = None;
    state.tick = 0;
    state.status = match (&setup, view) {
        (Err(error), _) => format!("Setup failed: {error}"),
        (Ok(_), Err(error)) => format!("View failed: {error}"),
        (Ok(_), Ok(_)) => String::new(),
    };
    state.setup = setup;
}

fn select_variant(world: &mut World, state: &mut GalleryState, variant: usize) {
    let count = world
        .get_resource::<Gallery>()
        .map_or(1, Gallery::variant_count);
    if variant >= count {
        warn!("the gallery has no variant {variant}");
        return;
    }
    state.variant = variant;
    if let Some(index) = state.selected {
        select(world, state, index);
    }
}

fn jump_to(world: &mut World, state: &mut GalleryState, step: usize) {
    let Some(index) = state.selected else {
        "Select a scenario to jump in".clone_into(&mut state.status);
        return;
    };
    select(world, state, index);
    if state.selected != Some(index) || state.phase == GalleryPhase::Idle {
        return;
    }
    state.jump = Some(step);
    state.status = format!("Playing up to step {}", step + 1);
}

fn cancel_jump(world: &mut World, state: &mut GalleryState) {
    if state.jump.take().is_some()
        && let Some(mut player) = world.get_resource_mut::<ScenarioPlayer>()
    {
        player.pause_before(None);
    }
}

/// Sizes above 65535 are not real windows.
fn pixels(size: u32) -> f32 {
    f32::from(u16::try_from(size).unwrap_or(u16::MAX))
}

fn file_stem(name: &str) -> String {
    let stem: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if stem.is_empty() {
        "scenario".into()
    } else {
        stem
    }
}

fn export(world: &World, state: &mut GalleryState) {
    let Some(entry) = state
        .selected
        .and_then(|index| world.get_resource::<Gallery>()?.get(index))
    else {
        "Select a scenario to export".clone_into(&mut state.status);
        return;
    };
    let ron = match entry.scenario.to_ron() {
        Ok(ron) => ron,
        Err(error) => {
            state.status = format!("Export failed: {error}");
            return;
        }
    };
    let path = state
        .export_dir
        .join(format!("{}.ron", file_stem(entry.scenario.name())));
    let written = fs::create_dir_all(&state.export_dir).and_then(|()| fs::write(&path, ron));
    state.status = match written {
        Ok(()) => format!("Exported {}", path.display()),
        Err(error) => format!("Export failed: {error}"),
    };
}

/// Does nothing but say so while a script plays: the world differs every frame.
fn save_as_setup(world: &mut World, state: &mut GalleryState) {
    if !state.can_save_as_setup() {
        "Pause the script to save it as a setup".clone_into(&mut state.status);
        return;
    }
    let stem = state
        .selected
        .and_then(|index| world.get_resource::<Gallery>()?.get(index))
        .map_or_else(
            || file_stem(RECORDING_NAME),
            |entry| file_stem(entry.scenario.name()),
        );
    let noise = world
        .get_resource::<SessionConfig>()
        .map_or_else(NoiseFilter::default, |config| config.hooks.noise().clone());
    state.status = match save::save_setup(world, &state.export_dir, &stem, &noise) {
        Ok(saved) => {
            let wrote = saved.path.as_ref().map_or_else(
                || "the app's own format".to_owned(),
                |path| path.display().to_string(),
            );
            let setup = match &saved.setup {
                Setup::Scene(name) => format!("setup: Scene({name:?})"),
                Setup::App(value) => format!("setup: App({value})"),
            };
            format!("Saved setup {wrote}; use it in a scenario as {setup}")
        }
        Err(error) => format!("Save as setup failed: {error}"),
    };
}

fn record(world: &mut World, state: &mut GalleryState) {
    let (taken_over, playing) = (state.taken_over, state.playing);
    // Release the window first so the captured state is the one on screen.
    if state.selected.is_some() {
        state.taken_over = true;
        state.playing = false;
        state.step = None;
        release_held(world);
    }
    match session::start(world, RECORDING_NAME) {
        Ok(()) => {
            let key = world
                .get_resource::<SessionConfig>()
                .map_or(DEFAULT_CHECKPOINT_KEY, |config| config.hooks.checkpoint());
            state.status = format!(
                "Recording: use the app ({key:?} takes a checkpoint), then press Stop recording"
            );
        }
        Err(error) => {
            state.taken_over = taken_over;
            state.playing = playing;
            state.status = format!("Cannot record: {error}");
        }
    }
}

fn clear(world: &mut World, state: &mut GalleryState) {
    release_held(world);
    if let Some(mut player) = world.get_resource_mut::<ScenarioPlayer>() {
        player.stop();
        drop(player.take_trace());
    }
    if let Some(reset) = world.get_resource::<GalleryReset>().cloned() {
        (reset.0)(world);
    }
    if let Some(mut input) = world.get_resource_mut::<SyntheticInput>() {
        input.forget_cursor();
    }
    world.insert_resource(ScenarioReport::default());
    state.trace = None;
    state.trace_step = None;
    state.selected = None;
    state.phase = GalleryPhase::Idle;
    state.playing = false;
    state.taken_over = false;
    state.step = None;
    state.jump = None;
    state.tick = 0;
    state.setup = Ok(false);
}

fn new_recording(world: &mut World, state: &mut GalleryState, empty: bool) {
    if empty {
        clear(world, state);
    }
    record(world, state);
}

fn stop_recording(world: &mut World, state: &mut GalleryState) {
    match session::stop(world) {
        Ok(saved) => show_saved(state, saved),
        Err(error @ SessionError::Unsaved { .. }) => state.status = cannot_save(&error),
        Err(error) => state.status = format!("Cannot save the recording: {error}"),
    }
}

fn show_saved(state: &mut GalleryState, saved: SavedSession) {
    let suggestions = Suggestions::new(saved);
    let (ticked, all) = suggestions.tally();
    state.status = format!(
        "{}, {}",
        suggestions.session().describe(),
        suggested(ticked, all)
    );
    state.suggestions = Some(suggestions);
}

fn cannot_save(error: &SessionError) -> String {
    format!("Cannot save the recording: {error}. Press Retry save to try again")
}

fn retry_save(world: &mut World, state: &mut GalleryState, recording: bool) {
    let Some(mut recorder) = world.get_resource_mut::<SessionRecorder>() else {
        return;
    };
    let (mut written, result) = recorder.save_unsaved();
    // A checklist would cover the panel of the recording that is on.
    if let Some(saved) = written.pop() {
        if recording {
            state.status = saved.describe();
        } else {
            state.tab = GalleryTab::Scenario;
            show_saved(state, saved);
        }
    }
    if let Err(error) = result {
        state.status = cannot_save(&error);
    }
}

fn suggested(ticked: usize, all: usize) -> String {
    match all {
        0 => "no checks suggested".to_owned(),
        1 => format!("{ticked} of 1 suggested check kept"),
        _ => format!("{ticked} of {all} suggested checks kept"),
    }
}

fn toggle_suggestion(state: &mut GalleryState, checkpoint: Option<usize>, index: usize) {
    let Some(suggestions) = state.suggestions.as_mut() else {
        return;
    };
    let saved = match checkpoint {
        Some(checkpoint) => suggestions.toggle_at_checkpoint(checkpoint, index),
        None => suggestions.toggle(index),
    };
    state.status = match saved {
        Ok(()) => {
            let (ticked, all) = suggestions.tally();
            format!(
                "Saved {}, {}",
                suggestions.session().path.display(),
                suggested(ticked, all)
            )
        }
        Err(error) => format!("Cannot save the checks: {error}"),
    };
}

/// Needs a selected scenario without a recording; pauses it so a picked check
/// is about the state on screen.
fn toggle_pick(state: &mut GalleryState, recording: bool) {
    if state.is_picking() {
        state.picking = Picking::Off;
        state.picked = None;
        state.status.clear();
        return;
    }
    if !recording && state.selected.is_none() {
        "Select a scenario or start recording to pick".clone_into(&mut state.status);
        return;
    }
    if !recording {
        state.playing = false;
        state.step = None;
    }
    state.picking = Picking::On;
    state.picked = None;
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
        let Some(index) = state.selected else {
            "Select a scenario to add the check to".clone_into(&mut state.status);
            return;
        };
        let name = world
            .get_resource_mut::<Gallery>()
            .and_then(|mut gallery| {
                let entry = gallery.get_mut(index)?;
                entry.scenario.push_expect(check.clone());
                Some(entry.scenario.name().to_owned())
            })
            .unwrap_or_default();
        if let Some(mut player) = world.get_resource_mut::<ScenarioPlayer>() {
            player.add_expect(check.clone());
        }
        state.revision = state.revision.wrapping_add(1);
        state.status = format!("Added {written} to the expect of {name}; Export RON writes it out");
    }
    if let Some(picked) = state.picked.as_mut() {
        picked.mark_added(check);
    }
}

fn apply_pick(
    world: &mut World,
    state: &mut GalleryState,
    action: &GalleryAction,
    recording: bool,
) {
    let chosen = match *action {
        GalleryAction::PickTarget(index) => {
            if let Some(picked) = state.picked.as_mut() {
                picked.choose_target(world, index);
            }
            None
        }
        GalleryAction::StepFormField { form, field, up } => {
            if let Some(picked) = state.picked.as_mut() {
                picked.step_field(world, form, field, up);
            }
            None
        }
        GalleryAction::AddPickedCheck(index) => state
            .picked
            .as_ref()
            .and_then(|picked| picked.checks().get(index).cloned()),
        GalleryAction::AddFormCheck(index) => state
            .picked
            .as_ref()
            .and_then(|picked| picked.forms().get(index))
            .and_then(|form| form.check.clone().ok()),
        _ => None,
    };
    if let Some(check) = chosen {
        place_check(world, state, check, recording);
    }
}

fn forget_for(state: &mut GalleryState, action: &GalleryAction) {
    // A jump replays the same run, so the trace stays.
    if matches!(
        action,
        GalleryAction::Select(_) | GalleryAction::SelectVariant(_) | GalleryAction::Restart
    ) {
        state.trace = None;
        state.trace_step = None;
    }
    if matches!(
        action,
        GalleryAction::Select(_)
            | GalleryAction::SelectVariant(_)
            | GalleryAction::JumpTo(_)
            | GalleryAction::Restart
            | GalleryAction::Record
            | GalleryAction::NewEmpty
            | GalleryAction::NewFromCurrent
    ) {
        state.suggestions = None;
    }
    if matches!(
        action,
        GalleryAction::Select(_)
            | GalleryAction::SelectVariant(_)
            | GalleryAction::JumpTo(_)
            | GalleryAction::Restart
            | GalleryAction::TogglePlay
            | GalleryAction::StepFrame
            | GalleryAction::StepStep
            | GalleryAction::TakeOver
            | GalleryAction::Resume
            | GalleryAction::Record
            | GalleryAction::NewEmpty
            | GalleryAction::NewFromCurrent
            | GalleryAction::StopRecording
    ) {
        state.picking = Picking::Off;
        state.picked = None;
    }
}

const fn spoils_a_recording(action: &GalleryAction) -> bool {
    matches!(
        action,
        GalleryAction::Select(_)
            | GalleryAction::SelectVariant(_)
            | GalleryAction::JumpTo(_)
            | GalleryAction::Restart
            | GalleryAction::TogglePlay
            | GalleryAction::StepFrame
            | GalleryAction::StepStep
            | GalleryAction::Resume
            | GalleryAction::TakeOver
            | GalleryAction::Record
            | GalleryAction::NewEmpty
            | GalleryAction::NewFromCurrent
    )
}

fn show_tab(state: &mut GalleryState, tab: GalleryTab) {
    state.tab = tab;
    if state.is_picking() {
        "Stop picking to see the panel".clone_into(&mut state.status);
    }
}

fn toggle_trace_follow(world: &World, state: &mut GalleryState) {
    state.trace_step = if state.trace_step.is_some() {
        None
    } else {
        world
            .get_resource::<ScenarioReport>()
            .map(|report| followed_step(report, world.get_resource::<ScenarioPlayer>()))
    };
}

fn apply(world: &mut World, state: &mut GalleryState, action: GalleryAction) {
    if state.is_running_all() {
        "Running every scenario: the controls are off until it is done"
            .clone_into(&mut state.status);
        return;
    }
    let recording = world
        .get_resource::<SessionRecorder>()
        .is_some_and(SessionRecorder::is_recording);
    if recording && spoils_a_recording(&action) {
        "Stop recording first".clone_into(&mut state.status);
        return;
    }
    forget_for(state, &action);
    match action {
        GalleryAction::TogglePick => toggle_pick(state, recording),
        GalleryAction::PickTarget(_)
        | GalleryAction::StepFormField { .. }
        | GalleryAction::AddPickedCheck(_)
        | GalleryAction::AddFormCheck(_) => apply_pick(world, state, &action, recording),
        GalleryAction::ToggleSuggestion(index) => toggle_suggestion(state, None, index),
        GalleryAction::ToggleCheckpointSuggestion { checkpoint, index } => {
            toggle_suggestion(state, Some(checkpoint), index);
        }
        GalleryAction::Record => record(world, state),
        GalleryAction::NewEmpty => new_recording(world, state, true),
        GalleryAction::NewFromCurrent => new_recording(world, state, false),
        GalleryAction::StopRecording => {
            state.tab = GalleryTab::Scenario;
            stop_recording(world, state);
        }
        GalleryAction::RetrySave => retry_save(world, state, recording),
        GalleryAction::ShowTab(tab) => show_tab(state, tab),
        GalleryAction::ToggleTraceFollow => toggle_trace_follow(world, state),
        GalleryAction::InspectStep(step) => state.trace_step = Some(step),
        GalleryAction::ShowTraceWorld(shown) => state.trace_world = shown,
        GalleryAction::ToggleType(index) => state.toggle_noise_type(index),
        GalleryAction::UseNoise(preset) => state.use_noise(preset),
        GalleryAction::ToggleHiddenChanges => state.toggle_hidden_list(),
        GalleryAction::Select(index) => select(world, state, index),
        GalleryAction::SelectVariant(variant) => select_variant(world, state, variant),
        GalleryAction::SelectTag(tag) => state.tag = tag,
        GalleryAction::FocusFilter => state.filter_focus = FilterFocus::Field,
        GalleryAction::JumpTo(step) => jump_to(world, state, step),
        GalleryAction::Restart => {
            if let Some(index) = state.selected {
                select(world, state, index);
            }
        }
        GalleryAction::TogglePlay => {
            cancel_jump(world, state);
            if state.taken_over {
                state.taken_over = false;
                state.playing = true;
            } else if matches!(state.phase, GalleryPhase::Finished(_)) && !state.looping {
                if let Some(index) = state.selected {
                    select(world, state, index);
                }
            } else if state.selected.is_some() {
                state.playing = !state.playing;
                state.step = None;
            }
        }
        GalleryAction::StepFrame | GalleryAction::StepStep => {
            if matches!(state.phase, GalleryPhase::Idle | GalleryPhase::Finished(_)) {
                return;
            }
            cancel_jump(world, state);
            state.taken_over = false;
            state.playing = false;
            state.step = Some(if action == GalleryAction::StepFrame {
                PendingStep::Frame
            } else {
                let player = world.get_resource::<ScenarioPlayer>();
                PendingStep::Step {
                    from_started: player.map_or(0, ScenarioPlayer::steps_started),
                    from_boundary: player.is_none_or(ScenarioPlayer::at_step_boundary),
                }
            });
        }
        GalleryAction::SetSpeed(speed) => state.speed = speed,
        GalleryAction::ToggleLoop => state.looping = !state.looping,
        GalleryAction::TakeOver => {
            cancel_jump(world, state);
            if state.selected.is_some() && !state.taken_over {
                state.taken_over = true;
                state.playing = false;
                state.step = None;
                release_held(world);
            }
        }
        GalleryAction::Resume => {
            if state.taken_over {
                state.taken_over = false;
                state.playing = true;
            }
        }
        GalleryAction::Export => export(world, state),
        GalleryAction::SaveAsSetup => save_as_setup(world, state),
    }
}

pub(super) fn apply_requests(world: &mut World) {
    let Some(mut state) = world.remove_resource::<GalleryState>() else {
        return;
    };
    for action in core::mem::take(&mut state.pending) {
        apply(world, &mut state, action);
    }
    // Bevy's mouse picking may read this update's input before the gallery
    // sorts it: switch it off as soon as the script or pick mode takes over.
    let owned = state.input_is_scripted() || state.is_picking();
    if let Some(mut settings) = world.get_resource_mut::<PointerInputSettings>()
        && settings.is_mouse_enabled == owned
    {
        settings.is_mouse_enabled = !owned;
        settings.is_touch_enabled = !owned;
    }
    state.recording = if world
        .get_resource::<SessionRecorder>()
        .is_some_and(SessionRecorder::is_recording)
    {
        Recording::On
    } else {
        Recording::Off
    };
    world.insert_resource(state);
}

pub(super) fn drive(world: &mut World) {
    let Some(mut state) = world.remove_resource::<GalleryState>() else {
        return;
    };
    drive_state(world, &mut state);
    world.insert_resource(state);
}

fn drive_state(world: &mut World, state: &mut GalleryState) {
    if state.taken_over {
        return;
    }
    match state.phase {
        GalleryPhase::Idle => {
            if state.is_running_all() {
                run_next(world, state);
            }
        }
        GalleryPhase::Settling(left) => {
            if left > 1 {
                state.phase = GalleryPhase::Settling(left - 1);
                return;
            }
            start(world, state);
            state.phase = GalleryPhase::Running;
        }
        GalleryPhase::Running => run_frames(world, state),
        GalleryPhase::Finished(wait) => {
            if !(state.playing && state.looping) {
                return;
            }
            if wait == 0 {
                if let Some(index) = state.selected {
                    select(world, state, index);
                }
            } else {
                state.phase = GalleryPhase::Finished(wait - 1);
            }
        }
    }
}

fn start(world: &mut World, state: &mut GalleryState) {
    let variant = chosen_variant(world, state);
    let scenario = state
        .selected
        .and_then(|index| world.get_resource::<Gallery>()?.get(index))
        .map(|entry| variant.varied(&entry.scenario));
    let Some(mut player) = world.remove_resource::<ScenarioPlayer>() else {
        return;
    };
    let panics = player.release_panics(world);
    if let Some(scenario) = scenario {
        let setup = with_panics(state.setup.clone(), &panics);
        if let Err(error) = &setup
            && !panics.is_empty()
        {
            state.status = format!("Setup failed: {error}");
        }
        player.pause_before(state.jump);
        if !state.is_running_all() {
            // Take everything; the Trace tab filters when it draws.
            player.enable_trace(NoiseFilter::nothing());
        }
        player.start_after_setup(scenario, setup);
    }
    world.insert_resource(player);
    // The rest of this update is the player's too.
    sync_error_handler(world);
}

fn run_frames(world: &mut World, state: &mut GalleryState) {
    state.tick = state.tick.wrapping_add(1);
    // A jump plays one frame per update at any speed, as the headless runner does.
    let frames = if state.step.is_some() || state.jump.is_some() {
        1
    } else if state.playing {
        state.speed.frames_at(state.tick)
    } else {
        0
    };
    for index in 0..frames {
        // Only the first frame of an update sees fresh layout and picking.
        advance_world(world, index == 0);
    }
    let halted = world
        .get_resource::<ScenarioPlayer>()
        .is_some_and(ScenarioPlayer::halted);
    if halted {
        arrive(world, state);
    }
    let (active, boundary, started) =
        world
            .get_resource::<ScenarioPlayer>()
            .map_or((false, true, 0), |player| {
                (
                    player.is_active(),
                    player.at_step_boundary(),
                    player.steps_started(),
                )
            });
    match state.step {
        Some(PendingStep::Frame) if frames > 0 => state.step = None,
        Some(PendingStep::Step {
            from_started,
            from_boundary,
        }) if !active || (boundary && (started != from_started || !from_boundary)) => {
            state.step = None;
        }
        _ => {}
    }
    if !active {
        if let Some(index) = state.selected {
            let should_fail = world
                .get_resource::<Gallery>()
                .and_then(|gallery| gallery.get(index))
                .is_some_and(|entry| entry.scenario.should_fail_reason().is_some());
            let passed = world
                .get_resource::<ScenarioReport>()
                .is_some_and(|report| report.status(should_fail).is_success());
            let result = if passed {
                ScenarioResult::Passed
            } else {
                ScenarioResult::Failed
            };
            state.results.insert((index, state.variant), result);
        }
        state.step = None;
        state.jump = None;
        if let Some(trace) = world
            .get_resource_mut::<ScenarioPlayer>()
            .and_then(|mut player| player.take_trace())
        {
            state.trace = Some(trace);
            state.trace_revision = state.trace_revision.wrapping_add(1);
        }
        if state.is_running_all() {
            record_outcome(world, state);
            run_next(world, state);
            return;
        }
        state.phase = GalleryPhase::Finished(state.loop_pause);
    }
}

fn arrive(world: &mut World, state: &mut GalleryState) {
    let Some(step) = state.jump.take() else {
        return;
    };
    if let Some(mut player) = world.get_resource_mut::<ScenarioPlayer>() {
        player.pause_before(None);
    }
    state.playing = false;
    state.step = None;
    state.trace_step = Some(step);
    state.trace_world = TraceWorld::Before;
    state.status = format!("Paused before step {}", step + 1);
}

fn record_outcome(world: &World, state: &mut GalleryState) {
    let Some(report) = world.get_resource::<ScenarioReport>() else {
        return;
    };
    let should_fail = state
        .selected
        .and_then(|index| world.get_resource::<Gallery>()?.get(index))
        .and_then(|entry| entry.scenario.should_fail_reason());
    let failures = match report.status(should_fail.is_some()) {
        ScenarioStatus::Passed | ScenarioStatus::FailedAsExpected => Vec::new(),
        ScenarioStatus::PassedUnexpectedly => should_fail
            .iter()
            .map(|reason| format!("expected to fail ({reason}) but passed: remove should_fail"))
            .collect(),
        ScenarioStatus::Failed => {
            let mut failures = report.failures();
            if failures.is_empty() {
                failures.push("the scenario did not finish".into());
            }
            failures
        }
    };
    if let Some(run) = state.run_all.as_mut() {
        run.outcomes.push(ScenarioOutcome {
            name: report.name.clone(),
            failures,
            skipped: false,
        });
    }
}

fn run_next(world: &mut World, state: &mut GalleryState) {
    loop {
        if state.run_all.is_none() {
            return;
        }
        let next = state.run_slot;
        let variants = world
            .get_resource::<Gallery>()
            .map_or(1, Gallery::variant_count);
        let (entry, at) = (next / variants, next % variants);
        let filtered_out = world.get_resource::<Gallery>().is_some_and(|gallery| {
            gallery.get(entry).is_some() && !gallery.matching(&state.filter).contains(&entry)
        });
        if filtered_out {
            state.run_slot += 1;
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
        state.run_slot += 1;
        if let Some(error) = broken {
            let name = variant.label(scenario.name());
            if let Some(run) = state.run_all.as_mut() {
                run.outcomes.push(ScenarioOutcome {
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
            let name = variant.label(scenario.name());
            if let Some(run) = state.run_all.as_mut() {
                run.outcomes.push(ScenarioOutcome {
                    name,
                    failures: Vec::new(),
                    skipped: true,
                });
            }
            continue;
        }
        state.variant = at;
        select(world, state, entry);
        return;
    }
    let report = state.run_all.take().unwrap_or_default();
    // A file that does not load is reported as a failure whatever the tag.
    let nothing = world
        .get_resource::<Gallery>()
        .and_then(|gallery| nothing_to_play(gallery, state))
        .filter(|_| report.passed());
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
    if world.write_message(exit).is_none() {
        warn!("could not end the app after running every scenario");
    }
}
