//! `release_held` cancels every finger the script holds so the app sees a cancel.
//! A jump pauses at its step and is refused while recording.

use std::{
    fs,
    io::{self, ErrorKind, Write as _},
    path::{Path, PathBuf},
};

use bevy::{
    app::AppExit,
    ecs::{message::Messages, world::World},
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
    run::{Drive, Run, RunPhase},
    state::{
        FilterFocus, GalleryAction, GalleryState, GalleryTab, PendingStep, Picking, Recording,
        ScenarioOutcome, ScenarioResult, Suggestions, TraceWorld,
    },
    ui::followed_step,
};
use crate::{
    check::{Check, suggest::NoiseFilter},
    extension::Setup,
    input::SyntheticInput,
    player::{ScenarioPlayer, ScenarioReport, advance_world, sync_error_handler, with_panics},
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Accepted,
    Refused,
}

/// Each level forgets what the ones before it do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Forget {
    Nothing,
    Pick,
    Checklist,
    /// A jump replays the same run, so it keeps the trace.
    Trace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WhileRecording {
    Allowed,
    Refused,
}

const fn rule(action: &GalleryAction) -> (Forget, WhileRecording) {
    match action {
        GalleryAction::Select(_)
        | GalleryAction::SelectVariant(_)
        | GalleryAction::Restart
        | GalleryAction::NewEmpty => (Forget::Trace, WhileRecording::Refused),
        GalleryAction::JumpTo(_) | GalleryAction::Record | GalleryAction::NewFromCurrent => {
            (Forget::Checklist, WhileRecording::Refused)
        }
        GalleryAction::TogglePlay
        | GalleryAction::StepFrame
        | GalleryAction::StepStep
        | GalleryAction::TakeOver
        | GalleryAction::Resume => (Forget::Pick, WhileRecording::Refused),
        GalleryAction::StopRecording => (Forget::Pick, WhileRecording::Allowed),
        GalleryAction::SelectTag(_)
        | GalleryAction::FocusFilter
        | GalleryAction::SetSpeed(_)
        | GalleryAction::ToggleLoop
        | GalleryAction::Export
        | GalleryAction::SaveAsSetup
        | GalleryAction::RetrySave
        | GalleryAction::ToggleSuggestion(_)
        | GalleryAction::ToggleCheckpointSuggestion { .. }
        | GalleryAction::TogglePick
        | GalleryAction::PickTarget(_)
        | GalleryAction::AddPickedCheck(_)
        | GalleryAction::StepFormField { .. }
        | GalleryAction::AddFormCheck(_)
        | GalleryAction::ShowTab(_)
        | GalleryAction::ToggleTraceFollow
        | GalleryAction::InspectStep(_)
        | GalleryAction::ShowTraceWorld(_)
        | GalleryAction::ToggleType(_)
        | GalleryAction::UseNoise(_)
        | GalleryAction::ToggleHiddenChanges => (Forget::Nothing, WhileRecording::Allowed),
    }
}

fn forget(state: &mut GalleryState, forget: Forget) {
    if forget >= Forget::Trace {
        state.trace = None;
        state.trace_step = None;
    }
    if forget >= Forget::Checklist {
        state.suggestions = None;
    }
    if forget >= Forget::Pick {
        state.picking = Picking::Off;
    }
}

/// Every change of drive goes through here, so a jump left behind never halts the player.
fn set_drive(world: &mut World, state: &mut GalleryState, to: Drive) {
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

const fn set_phase(state: &mut GalleryState, to: RunPhase) {
    if let Run::Active { phase, .. } = &mut state.run {
        *phase = to;
    }
}

fn give_to_user(world: &mut World, state: &mut GalleryState) {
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
    if let Some(mut player) = world.get_resource_mut::<ScenarioPlayer>() {
        player.forget_pressed();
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

fn select(world: &mut World, state: &mut GalleryState, index: usize) -> Verdict {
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
        state.status = format!("{} does not load: {first}", entry.scenario.name());
        return Verdict::Refused;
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
        state.run = Run::Skipped {
            entry: index,
            taken_over: false,
        };
        state
            .results
            .insert((index, state.variant), ScenarioResult::Skipped);
        state.tick = 0;
        state.setup = Ok(());
        state.status = disabled.map_or_else(
            || format!("Skipped: {} does not run in this variant", scenario.name()),
            |disabled| format!("Not run: {} ({})", scenario.name(), disabled.describe()),
        );
        return Verdict::Accepted;
    }
    if let Some(mut player) = world.remove_resource::<ScenarioPlayer>() {
        player.hold_panics(world);
        world.insert_resource(player);
    }
    let mut setup = refused.map_or_else(
        || scenario.run_setup(world),
        |problem| Err(problem.to_string()),
    );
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
        drive: Drive::Playing,
    };
    state.tick = 0;
    state.clock_ahead = false;
    state.status = match (&setup, view) {
        (Err(error), _) => format!("Setup failed: {error}"),
        (Ok(()), Err(error)) => format!("View failed: {error}"),
        (Ok(()), Ok(())) => String::new(),
    };
    state.setup = setup;
    Verdict::Accepted
}

fn select_variant(world: &mut World, state: &mut GalleryState, variant: usize) -> Verdict {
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

fn restart(world: &mut World, state: &mut GalleryState) -> Verdict {
    state
        .selected()
        .map_or(Verdict::Refused, |index| select(world, state, index))
}

fn jump_to(world: &mut World, state: &mut GalleryState, step: usize) -> Verdict {
    let Some(index) = state.selected() else {
        "Select a scenario to jump in".clone_into(&mut state.status);
        return Verdict::Refused;
    };
    let verdict = select(world, state, index);
    if verdict == Verdict::Accepted && state.run.drive().is_some() {
        set_drive(world, state, Drive::Jumping(step));
        state.status = format!("Playing up to step {}", step + 1);
    }
    verdict
}

fn toggle_play(world: &mut World, state: &mut GalleryState) -> Verdict {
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

fn step(world: &mut World, state: &mut GalleryState, whole: bool) -> Verdict {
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

fn take_over(world: &mut World, state: &mut GalleryState) -> Verdict {
    if state.selected().is_none() || state.is_taken_over() {
        return Verdict::Refused;
    }
    give_to_user(world, state);
    release_held(world);
    Verdict::Accepted
}

fn resume(world: &mut World, state: &mut GalleryState) -> Verdict {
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
        .selected()
        .and_then(|index| world.get_resource::<Gallery>()?.get(index))
    else {
        "Select a scenario to export".clone_into(&mut state.status);
        return;
    };
    if let Some(source) = entry.source()
        && !entry.is_edited()
        && is_below(source, &state.export_dir)
    {
        state.status = format!("Nothing to export: loaded from {}", source.display());
        return;
    }
    let ron = match entry.scenario.to_ron() {
        Ok(ron) => ron,
        Err(error) => {
            state.status = format!("Export failed: {error}");
            return;
        }
    };
    let stem = file_stem(entry.scenario.name());
    state.status = match write_without_replacing(&state.export_dir, &stem, &ron) {
        Ok(Exported::Written(path)) => format!("Exported {}", path.display()),
        Ok(Exported::AlreadyThere(path)) => {
            format!("Nothing to export: {} holds this scenario", path.display())
        }
        Err(error) => format!("Export failed: {error}"),
    };
}

fn is_below(file: &Path, dir: &Path) -> bool {
    let parent = file
        .parent()
        .and_then(|parent| fs::canonicalize(parent).ok());
    file.exists()
        && parent
            .is_some_and(|parent| fs::canonicalize(dir).is_ok_and(|dir| parent.starts_with(dir)))
}

#[derive(Debug)]
enum Exported {
    Written(PathBuf),
    AlreadyThere(PathBuf),
}

/// Takes the first of `{stem}.ron`, `{stem}-2.ron`, ... that is free or holds `ron`.
fn write_without_replacing(dir: &Path, stem: &str, ron: &str) -> io::Result<Exported> {
    fs::create_dir_all(dir)?;
    for number in 1..=u32::MAX {
        let path = dir.join(format!("{}.ron", save::numbered_stem(stem, number)));
        match fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(ron.as_bytes())?;
                return Ok(Exported::Written(path));
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                if fs::read(&path).is_ok_and(|held| held == ron.as_bytes()) {
                    return Ok(Exported::AlreadyThere(path));
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("every file name is taken"))
}

/// Does nothing but say so while a script plays: the world differs every frame.
fn save_as_setup(world: &mut World, state: &mut GalleryState) {
    if !state.can_save_as_setup() {
        "Pause the script to save it as a setup".clone_into(&mut state.status);
        return;
    }
    let stem = state
        .selected()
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

fn record(world: &mut World, state: &mut GalleryState) -> Verdict {
    if let Err(error) = session::start(world, RECORDING_NAME) {
        state.status = format!("Cannot record: {error}");
        return Verdict::Refused;
    }
    give_to_user(world, state);
    // After `start`: a refused recording leaves the script holding what it holds.
    if state.selected().is_some() {
        release_held(world);
    }
    let key = world
        .get_resource::<SessionConfig>()
        .map_or(DEFAULT_CHECKPOINT_KEY, |config| config.hooks.checkpoint());
    state.status =
        format!("Recording: use the app ({key:?} takes a checkpoint), then press Stop recording");
    Verdict::Accepted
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
    state.run = Run::None;
    state.tick = 0;
    state.setup = Ok(());
}

/// Accepted once the world is emptied, whether or not the recording starts.
fn new_empty(world: &mut World, state: &mut GalleryState) -> Verdict {
    clear(world, state);
    record(world, state);
    Verdict::Accepted
}

fn stop_recording(world: &mut World, state: &mut GalleryState) -> Verdict {
    match session::stop(world) {
        Ok(saved) => show_saved(state, saved),
        Err(error @ SessionError::Unsaved { .. }) => state.status = cannot_save(&error),
        Err(error) => {
            state.status = format!("Cannot save the recording: {error}");
            return Verdict::Refused;
        }
    }
    state.tab = GalleryTab::Scenario;
    Verdict::Accepted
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
        Err(error @ SessionError::Edited { .. }) => by_hand(suggestions, checkpoint, index, &error),
        Err(error) => format!("Cannot save the checks: {error}"),
    };
}

fn by_hand(
    suggestions: &Suggestions,
    checkpoint: Option<usize>,
    index: usize,
    error: &SessionError,
) -> String {
    let entry = checkpoint.map_or_else(
        || suggestions.entries().nth(index),
        |checkpoint| suggestions.checkpoint_entries(checkpoint).nth(index),
    );
    let Some((check, ticked)) = entry else {
        return error.to_string();
    };
    let check = spelled(check);
    let (line, list) = match checkpoint {
        Some(_) => (format!("Check({check})"), "steps"),
        None => (check, "expect"),
    };
    if ticked {
        format!("Check not added: {error}. Paste into `{list}`: {line}")
    } else {
        format!("Check not removed: {error}. Delete from `{list}`: {line}")
    }
}

/// Needs a selected scenario without a recording; pauses it so a picked check
/// is about the state on screen.
fn toggle_pick(world: &mut World, state: &mut GalleryState, recording: bool) {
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

fn apply_pick(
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
    let (forgets, while_recording) = rule(&action);
    if recording && while_recording == WhileRecording::Refused {
        "Stop recording first".clone_into(&mut state.status);
        return;
    }
    if perform(world, state, action, recording) == Verdict::Accepted {
        forget(state, forgets);
    }
}

fn perform(
    world: &mut World,
    state: &mut GalleryState,
    action: GalleryAction,
    recording: bool,
) -> Verdict {
    match action {
        GalleryAction::Select(index) => return select(world, state, index),
        GalleryAction::SelectVariant(variant) => return select_variant(world, state, variant),
        GalleryAction::Restart => return restart(world, state),
        GalleryAction::JumpTo(step) => return jump_to(world, state, step),
        GalleryAction::TogglePlay => return toggle_play(world, state),
        GalleryAction::StepFrame => return step(world, state, false),
        GalleryAction::StepStep => return step(world, state, true),
        GalleryAction::TakeOver => return take_over(world, state),
        GalleryAction::Resume => return resume(world, state),
        GalleryAction::Record | GalleryAction::NewFromCurrent => return record(world, state),
        GalleryAction::NewEmpty => return new_empty(world, state),
        GalleryAction::StopRecording => return stop_recording(world, state),
        GalleryAction::TogglePick => toggle_pick(world, state, recording),
        GalleryAction::PickTarget(_)
        | GalleryAction::StepFormField { .. }
        | GalleryAction::AddPickedCheck(_)
        | GalleryAction::AddFormCheck(_) => apply_pick(world, state, &action, recording),
        GalleryAction::ToggleSuggestion(index) => toggle_suggestion(state, None, index),
        GalleryAction::ToggleCheckpointSuggestion { checkpoint, index } => {
            toggle_suggestion(state, Some(checkpoint), index);
        }
        GalleryAction::RetrySave => retry_save(world, state, recording),
        GalleryAction::ShowTab(tab) => show_tab(state, tab),
        GalleryAction::ToggleTraceFollow => toggle_trace_follow(world, state),
        GalleryAction::InspectStep(step) => state.trace_step = Some(step),
        GalleryAction::ShowTraceWorld(shown) => state.trace_world = shown,
        GalleryAction::ToggleType(index) => state.toggle_noise_type(index),
        GalleryAction::UseNoise(preset) => state.use_noise(preset),
        GalleryAction::ToggleHiddenChanges => state.toggle_hidden_list(),
        GalleryAction::SelectTag(tag) => state.tag = tag,
        GalleryAction::FocusFilter => state.filter_focus = FilterFocus::Field,
        GalleryAction::SetSpeed(speed) => state.speed = speed,
        GalleryAction::ToggleLoop => state.looping = !state.looping,
        GalleryAction::Export => export(world, state),
        GalleryAction::SaveAsSetup => save_as_setup(world, state),
    }
    Verdict::Accepted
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
    if state.is_taken_over() {
        return;
    }
    let Run::Active { entry, phase, .. } = state.run else {
        if state.is_running_all() {
            run_next(world, state);
        }
        return;
    };
    match phase {
        RunPhase::Settling(left) => {
            if left > 1 {
                set_phase(state, RunPhase::Settling(left - 1));
                return;
            }
            start(world, state);
            set_phase(state, RunPhase::Running);
        }
        RunPhase::Running => run_frames(world, state, entry),
        RunPhase::Finished(wait) => {
            if !state.is_playing() {
                return;
            }
            if wait == 0 {
                select(world, state, entry);
            } else {
                set_phase(state, RunPhase::Finished(wait - 1));
            }
        }
    }
}

fn start(world: &mut World, state: &mut GalleryState) {
    let variant = chosen_variant(world, state);
    let scenario = state
        .selected()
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
        player.pause_before(state.jumping_to());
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

fn run_frames(world: &mut World, state: &mut GalleryState, entry: usize) {
    state.tick = state.tick.wrapping_add(1);
    let player = world.get_resource::<ScenarioPlayer>();
    let frames = state.frames_due(state.tick, player);
    let halts = player.is_some_and(ScenarioPlayer::halts_next);
    let counted = |world: &World| world.get_resource::<ScenarioReport>().map(|r| r.frames);
    let before = counted(world);
    for index in 0..frames {
        // Only the first frame of an update sees fresh layout and picking.
        advance_world(world, index == 0);
    }
    let halted = world
        .get_resource::<ScenarioPlayer>()
        .is_some_and(ScenarioPlayer::halted);
    if frames > 0 {
        // Instant steps before the target ran in a frame the player has not counted.
        state.clock_ahead = halted && !halts && counted(world) == before;
    }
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
    match state.run.drive() {
        Some(Drive::Stepping(PendingStep::Frame)) if frames > 0 => {
            set_drive(world, state, Drive::Paused);
        }
        Some(Drive::Stepping(PendingStep::Step {
            from_started,
            from_boundary,
        })) if !active || (boundary && (started != from_started || !from_boundary)) => {
            set_drive(world, state, Drive::Paused);
        }
        _ => {}
    }
    if !active {
        finish(world, state, entry);
    }
}

fn finish(world: &mut World, state: &mut GalleryState, entry: usize) {
    let should_fail = world
        .get_resource::<Gallery>()
        .and_then(|gallery| gallery.get(entry))
        .is_some_and(|entry| entry.scenario.should_fail_reason().is_some());
    let passed = world
        .get_resource::<ScenarioReport>()
        .is_some_and(|report| report.status(should_fail).is_success());
    let result = if passed {
        ScenarioResult::Passed
    } else {
        ScenarioResult::Failed
    };
    state.results.insert((entry, state.variant), result);
    match state.run.drive() {
        Some(Drive::Stepping(_)) => set_drive(world, state, Drive::Paused),
        Some(Drive::Jumping(_)) => set_drive(world, state, Drive::Playing),
        _ => {}
    }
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
    set_phase(state, RunPhase::Finished(state.loop_pause));
}

fn arrive(world: &mut World, state: &mut GalleryState) {
    let Some(step) = state.jumping_to() else {
        return;
    };
    set_drive(world, state, Drive::Paused);
    state.trace_step = Some(step);
    state.trace_world = TraceWorld::Before;
    state.status = format!("Paused before step {}", step + 1);
}

fn record_outcome(world: &World, state: &mut GalleryState) {
    let Some(report) = world.get_resource::<ScenarioReport>() else {
        return;
    };
    let should_fail = state
        .selected()
        .and_then(|index| world.get_resource::<Gallery>()?.get(index))
        .and_then(|entry| entry.scenario.should_fail_reason());
    let failures = report.failure_lines(should_fail);
    if let Some(run) = state.run_all.as_mut() {
        run.report.outcomes.push(ScenarioOutcome {
            name: report.name.clone(),
            failures,
            skipped: false,
        });
    }
}

/// An exit that gets this far ends the app: report what a run-all leaves unplayed.
pub(super) fn cut_run_short(world: &mut World) {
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
    if let Some(run) = state.run_all.as_mut() {
        if let Some(report) = world.get_resource::<ScenarioReport>().filter(|_| playing) {
            run.report.outcomes.push(ScenarioOutcome {
                name: report.name.clone(),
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

fn run_next(world: &mut World, state: &mut GalleryState) {
    loop {
        let Some(next) = state.run_all.as_ref().map(|run| run.slot) else {
            return;
        };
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
        if let Some(error) = broken {
            let name = variant.label(scenario.name());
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
            let name = variant.label(scenario.name());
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
                name: variant.label(scenario.name()),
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
    state.exiting = true;
    if world.write_message(exit).is_none() {
        warn!("could not end the app after running every scenario");
    }
}
