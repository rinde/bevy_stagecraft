//! What the gallery does with each request, and the frame loop of a run.

mod listed;
mod pick;
mod playback;
mod recording;
mod run_all;

use std::{
    fs,
    io::{self, ErrorKind, Write as _},
    path::{Path, PathBuf},
};

use bevy::{
    app::AppExit,
    ecs::{
        message::Messages,
        system::{Res, ResMut},
        world::World,
    },
    picking::input::PointerInputSettings,
};

pub(super) use self::run_all::cut_run_short;

use self::{
    pick::{apply_pick, toggle_pick},
    playback::{
        chosen_variant, jump_to, restart, resume, select, set_drive, set_up, step, take_over,
        toggle_play,
    },
    recording::{
        name_recording, new_empty, record, retry_save, start_pending, stop_recording,
        toggle_suggestion,
    },
    run_all::{record_outcome, run_next},
};
use super::{
    catalog::Gallery,
    run::{Drive, Run, RunPhase},
    state::{
        FilterFocus, GalleryAction, GalleryPhase, GalleryState, GalleryTab, ListedKind,
        PendingStep, Picking, Recording, ScenarioResult, SelectedFile, TraceWorld,
    },
    ui::followed_step,
};
use crate::{
    check::suggest::NoiseFilter,
    extension::Setup,
    input::SyntheticInput,
    overlay::EffectFrames,
    player::{
        Outcome, ScenarioPlayer, ScenarioReport, advance_world, sync_error_handler, with_panics,
    },
    save,
    session::{SessionConfig, SessionRecorder},
};

const RECORDING_NAME: &str = "Recording";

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
        | GalleryAction::RunAll
        | GalleryAction::RunFailed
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

const fn interrupts_listed_run(action: &GalleryAction) -> bool {
    matches!(
        action,
        GalleryAction::Select(_)
            | GalleryAction::SelectVariant(_)
            | GalleryAction::Restart
            | GalleryAction::JumpTo(_)
            | GalleryAction::TogglePlay
            | GalleryAction::StepFrame
            | GalleryAction::StepStep
            | GalleryAction::TakeOver
            | GalleryAction::TogglePick
            | GalleryAction::Record
            | GalleryAction::NewEmpty
            | GalleryAction::NewFromCurrent
    )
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

const fn set_phase(state: &mut GalleryState, to: RunPhase) {
    if let Run::Active { phase, .. } = &mut state.run {
        *phase = to;
    }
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
        && entry.error().is_none()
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
        Ok(Exported::Written(path)) => {
            state.note_written(&path);
            format!("Exported {}", path.display())
        }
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

/// Writes nothing if `{stem}.ron`, `{stem}-2.ron`, ... holds `ron`, else takes the first free one.
fn write_without_replacing(dir: &Path, stem: &str, ron: &str) -> io::Result<Exported> {
    fs::create_dir_all(dir)?;
    if let Some(path) = holding(dir, stem, ron)? {
        return Ok(Exported::AlreadyThere(path));
    }
    for number in 1..=u32::MAX {
        let path = dir.join(export_file_name(stem, number));
        match fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(ron.as_bytes())?;
                return Ok(Exported::Written(path));
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("every file name is taken"))
}

fn export_file_name(stem: &str, number: u32) -> String {
    format!("{}.ron", save::numbered_stem(stem, number))
}

fn export_number(file_name: &str, stem: &str) -> Option<u32> {
    let rest = file_name.strip_suffix(".ron")?.strip_prefix(stem)?;
    let number = if rest.is_empty() {
        1
    } else {
        rest.strip_prefix('-')?.parse().ok()?
    };
    (file_name == export_file_name(stem, number)).then_some(number)
}

/// Looks past gaps in the numbering, which a deleted file leaves.
fn holding(dir: &Path, stem: &str, ron: &str) -> io::Result<Option<PathBuf>> {
    let mut exports = Vec::new();
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        if let Some(number) = name.to_str().and_then(|name| export_number(name, stem)) {
            exports.push((number, dir.join(name)));
        }
    }
    exports.sort();
    Ok(exports
        .into_iter()
        .map(|(_, path)| path)
        .find(|path| fs::read(path).is_ok_and(|held| held == ron.as_bytes())))
}

/// Does nothing but say so while a script plays: the world differs every frame.
fn save_as_setup(world: &mut World, state: &mut GalleryState) {
    if !state.can_save_as_setup() {
        state.set_playback_status("Pause the script to save it as a setup");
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

fn show_tab(state: &mut GalleryState, tab: GalleryTab) {
    state.tab = tab;
    if state.is_picking() {
        state.set_playback_status("Stop picking to see the panel");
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
    if state.pending_recording.is_some()
        && (while_recording == WhileRecording::Refused
            || matches!(action, GalleryAction::StopRecording))
    {
        "Wait for the recording to start".clone_into(&mut state.status);
        return;
    }
    if recording && while_recording == WhileRecording::Refused {
        "Stop recording first".clone_into(&mut state.status);
        return;
    }
    finish_naming(world, state);
    let interrupts = interrupts_listed_run(&action);
    let chooses_entry = matches!(action, GalleryAction::Select(_));
    if perform(world, state, action, recording) == Verdict::Accepted {
        forget(state, forgets);
        if interrupts {
            state.interrupt_listed_run();
        }
    } else if chooses_entry && state.is_running_listed() {
        // A file that does not load still stops the run, or the run overwrites the reason.
        state.interrupt_listed_run();
    }
}

fn restart_reloaded(world: &mut World, state: &mut GalleryState) {
    let listed = state.listed.take();
    apply(world, state, GalleryAction::Restart);
    state.listed = listed;
}

fn perform(
    world: &mut World,
    state: &mut GalleryState,
    action: GalleryAction,
    recording: bool,
) -> Verdict {
    match action {
        GalleryAction::Select(index) => return listed::choose(world, state, index),
        GalleryAction::SelectVariant(variant) => {
            return listed::choose_variant(world, state, variant);
        }
        GalleryAction::Restart => return restart(world, state),
        GalleryAction::RunAll => return listed::start(world, state, ListedKind::All),
        GalleryAction::RunFailed => return listed::start(world, state, ListedKind::Failed),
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

/// Whatever else is asked of the gallery ends the prompt, keeping what is typed.
fn finish_naming(world: &mut World, state: &mut GalleryState) {
    if let Some(mut recorder) = world.get_resource_mut::<SessionRecorder>() {
        name_recording(state, &mut recorder, true);
    }
}

pub(super) fn name_typed_recording(
    mut state: ResMut<GalleryState>,
    recorder: Option<ResMut<SessionRecorder>>,
) {
    if let Some(mut recorder) = recorder {
        name_recording(&mut state, &mut recorder, false);
    }
}

/// An exit keeps what is typed, as the end of a session does for a checkpoint.
pub(super) fn name_recording_on_exit(
    exits: Res<Messages<AppExit>>,
    mut state: ResMut<GalleryState>,
    recorder: Option<ResMut<SessionRecorder>>,
) {
    if !exits.is_empty()
        && let Some(mut recorder) = recorder
    {
        name_recording(&mut state, &mut recorder, true);
    }
}

pub(super) fn apply_requests(world: &mut World) {
    let Some(mut state) = world.remove_resource::<GalleryState>() else {
        return;
    };
    for action in core::mem::take(&mut state.pending) {
        apply(world, &mut state, action);
    }
    if core::mem::take(&mut state.selected_file) == SelectedFile::Reloaded {
        restart_reloaded(world, &mut state);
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
    if start_pending(world, state) {
        return;
    }
    // Taking over does not stop the setup of what was selected.
    if let Run::Active {
        entry,
        phase: RunPhase::Releasing(left),
        drive,
    } = state.run
    {
        if left > 0 {
            set_phase(state, RunPhase::Releasing(left - 1));
            return;
        }
        set_up(world, state, entry, drive);
    }
    if state.is_taken_over() {
        // No script starts to report what is held.
        if let Some(mut player) = world.get_resource_mut::<ScenarioPlayer>() {
            player.log_held_panics();
        }
        return;
    }
    let Run::Active { entry, phase, .. } = state.run else {
        if state.is_running_all() {
            run_next(world, state);
        }
        return;
    };
    match phase {
        RunPhase::Releasing(_) => {}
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
                let passed = state.real_pace.due().into();
                set_phase(state, RunPhase::Finished(wait.saturating_sub(passed)));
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
        if !state.is_running_all() && !state.is_running_listed() {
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
    let player = world.get_resource::<ScenarioPlayer>();
    let frames = state.frames_due(player);
    let halts = player.is_some_and(ScenarioPlayer::halts_next);
    let counted = |world: &World| world.get_resource::<ScenarioReport>().map(|r| r.frames);
    let before = counted(world);
    // **Step** ends on a final outcome: the step's last checks run before it pauses.
    let checking = matches!(
        state.run.drive(),
        Some(Drive::Stepping(PendingStep::Step { .. }))
    ) && world
        .get_resource_mut::<ScenarioPlayer>()
        .is_some_and(|mut player| player.hold_after_checks());
    for index in 0..frames {
        // Only the first frame of an update sees fresh layout and picking.
        advance_world(world, index == 0);
        if index + 1 < frames {
            note_pointer_between(world);
        }
    }
    let halted = world
        .get_resource::<ScenarioPlayer>()
        .is_some_and(ScenarioPlayer::halted);
    // The clock gave the check-only advance no time, so there is none to take back.
    if frames > 0 && !checking {
        // Instant steps before the target ran in a frame the player has not counted.
        state.clock_ahead = halted && !halts && counted(world) == before;
    }
    if halted {
        arrive(world, state);
    }
    let checked = checking && halted;
    if checked && let Some(mut player) = world.get_resource_mut::<ScenarioPlayer>() {
        player.pause_before(None);
    }
    let (active, boundary, started) =
        world
            .get_resource::<ScenarioPlayer>()
            .map_or((false, true, 0), |player| {
                (
                    player.is_active(),
                    player.at_step_boundary() && !player.awaits_checks(),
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
        })) if !active || checked || (boundary && (started != from_started || !from_boundary)) => {
            set_drive(world, state, Drive::Paused);
        }
        _ => {}
    }
    if !active {
        finish(world, state, entry);
    }
}

fn note_pointer_between(world: &mut World) {
    let between = world
        .get_resource::<SyntheticInput>()
        .and_then(SyntheticInput::queued_cursor);
    if let Some(mut effects) = world.get_resource_mut::<EffectFrames>() {
        effects.between = between;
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
    state.record_result((entry, state.variant), result);
    match state.run.drive() {
        Some(Drive::Stepping(_)) => set_drive(world, state, Drive::Paused),
        Some(Drive::Jumping(_)) => set_drive(world, state, Drive::Playing),
        _ => {}
    }
    if state.is_running_all() {
        record_outcome(world, state);
        run_next(world, state);
        return;
    }
    let listed = state.is_running_listed();
    if listed && listed::advance(world, state, result) {
        return;
    }
    set_phase(state, RunPhase::Finished(state.loop_pause));
    if listed {
        listed::leave_paused(world, state);
    }
}

/// Only after the run's last update is traced: taking it sooner loses the world after the last step.
pub(super) fn keep_trace(mut state: ResMut<GalleryState>, mut player: ResMut<ScenarioPlayer>) {
    if !matches!(state.phase(), GalleryPhase::Finished(_))
        || player.is_active()
        || player.trace().is_none()
    {
        return;
    }
    state.trace = player.take_trace();
    state.trace_revision = state.trace_revision.wrapping_add(1);
}

fn arrive(world: &mut World, state: &mut GalleryState) {
    let Some(step) = state.jumping_to() else {
        return;
    };
    set_drive(world, state, Drive::Paused);
    let aborted = world
        .get_resource::<ScenarioPlayer>()
        .is_some_and(ScenarioPlayer::aborted);
    let (inspected, status) = arrival(world.get_resource::<ScenarioReport>(), step, aborted);
    state.trace_step = Some(inspected);
    state.trace_world = TraceWorld::Before;
    state.set_playback_status(status);
}

/// The step to inspect and the status line. An aborted run halts without playing `step`.
fn arrival(report: Option<&ScenarioReport>, step: usize, aborted: bool) -> (usize, String) {
    let before = report.map_or(&[][..], |report| {
        report.steps.get(..step).unwrap_or(&report.steps)
    });
    let Some(failed) = before
        .iter()
        .rposition(|record| matches!(record.outcome, Outcome::Fail(_)))
    else {
        return (step, format!("Paused before step {}", step + 1));
    };
    if aborted {
        let status = format!(
            "Step {} failed, so step {} was not reached",
            failed + 1,
            step + 1
        );
        (failed, status)
    } else {
        let status = format!(
            "Paused before step {}, step {} failed",
            step + 1,
            failed + 1
        );
        (step, status)
    }
}
