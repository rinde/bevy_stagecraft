//! Starting and stopping a recording, and the checks it suggests.

use std::path::PathBuf;

use bevy::ecs::world::World;

use super::{
    RECORDING_NAME, Verdict,
    playback::{
        cancel_mouse_presses, drop_held_panics, give_to_user, hold_panics, release_held, reset_app,
        set_drive, stop_player,
    },
};
use crate::{
    gallery::{
        pick::spelled,
        run::{Drive, PendingRecording, RELEASE_UPDATES, RecordFrom, Run},
        state::{GalleryState, GalleryTab, Recording, Suggestions},
    },
    input::SyntheticInput,
    player::ScenarioReport,
    session::{
        self, DEFAULT_CHECKPOINT_KEY, SavedSession, SessionConfig, SessionError, SessionRecorder,
    },
};

pub(super) fn record(world: &mut World, state: &mut GalleryState) -> Verdict {
    // The setup still to come would reset the app in the middle of the recording.
    if state.run.is_releasing() {
        "Cannot record before the scenario is set up".clone_into(&mut state.status);
        return Verdict::Refused;
    }
    if let Err(error) = session::start(world, RECORDING_NAME) {
        state.status = format!("Cannot record: {error}");
        return Verdict::Refused;
    }
    give_to_user(world, state);
    // After `start`: a refused recording leaves the script holding what it holds.
    if state.selected().is_some() && let_go(world) {
        wait_for_release(state, RELEASE_UPDATES, RecordFrom::CurrentState);
    } else {
        say_recording(world, state);
    }
    Verdict::Accepted
}

fn say_recording(world: &World, state: &mut GalleryState) {
    let key = world
        .get_resource::<SessionConfig>()
        .map_or(DEFAULT_CHECKPOINT_KEY, |config| config.hooks.checkpoint());
    state.status =
        format!("Recording: use the app ({key:?} takes a checkpoint), then press Stop recording");
}

/// Returns whether the app has a release to act on.
fn let_go(world: &mut World) -> bool {
    cancel_mouse_presses(world);
    release_held(world)
}

fn wait_for_release(state: &mut GalleryState, left: u8, from: RecordFrom) {
    state.pending_recording = Some(PendingRecording { left, from });
    "Releasing what the script holds before the recording starts".clone_into(&mut state.status);
}

/// Returns whether a recording was waiting, in which case this update is its own.
pub(super) fn start_pending(world: &mut World, state: &mut GalleryState) -> bool {
    let Some(PendingRecording { left, from }) = state.pending_recording.take() else {
        return false;
    };
    if left > 0 {
        state.pending_recording = Some(PendingRecording {
            left: left - 1,
            from,
        });
        return true;
    }
    match from {
        RecordFrom::EmptyWorld => record_emptied(world, state),
        RecordFrom::CurrentState => {
            // The app's own code may have stopped the session meanwhile.
            if world
                .get_resource::<SessionRecorder>()
                .is_some_and(SessionRecorder::is_recording)
            {
                match SessionRecorder::restart(world) {
                    Ok(()) => say_recording(world, state),
                    Err(error) => state.status = format!("Cannot record: {error}"),
                }
            }
        }
    }
    true
}

fn clear(world: &mut World, state: &mut GalleryState) -> Result<(), String> {
    drop_held_panics(world);
    let reset = reset_app(world);
    if let Some(mut input) = world.get_resource_mut::<SyntheticInput>() {
        input.forget_cursor();
    }
    world.insert_resource(ScenarioReport::default());
    state.setup = Ok(());
    reset
}

fn record_emptied(world: &mut World, state: &mut GalleryState) {
    match clear(world, state) {
        Ok(()) => {
            // This update's requests, which note whether a recording is on, are behind.
            if record(world, state) == Verdict::Accepted {
                state.recording = Recording::On;
            }
        }
        Err(error) => state.status = format!("Reset failed: {error}"),
    }
}

/// Accepted even where the reset or the recording fails: the old run is dropped by then.
pub(super) fn new_empty(world: &mut World, state: &mut GalleryState) -> Verdict {
    let releasing = state
        .run
        .releasing()
        .or_else(|| let_go(world).then_some(RELEASE_UPDATES));
    // `stop_player` forgets the held panics, so log them first.
    drop_held_panics(world);
    stop_player(world);
    state.run = Run::None;
    match releasing {
        Some(left) => {
            // Until `clear` logs them: else they go to the report it replaces.
            hold_panics(world);
            wait_for_release(state, left, RecordFrom::EmptyWorld);
        }
        None => record_emptied(world, state),
    }
    Verdict::Accepted
}

pub(super) fn stop_recording(world: &mut World, state: &mut GalleryState) -> Verdict {
    match session::stop(world) {
        Ok(saved) => show_saved(world, state, saved, Vec::new()),
        Err(error @ SessionError::Unsaved { .. }) => state.status = cannot_save(&error),
        Err(error) => {
            state.status = format!("Cannot save the recording: {error}");
            return Verdict::Refused;
        }
    }
    state.tab = GalleryTab::Scenario;
    Verdict::Accepted
}

fn show_saved(
    world: &mut World,
    state: &mut GalleryState,
    saved: SavedSession,
    also_saved: Vec<PathBuf>,
) {
    state.note_written(&saved.path);
    let asks = world
        .get_resource::<SessionConfig>()
        .is_some_and(|config| config.hooks.asks_names());
    if asks {
        // A playing script would type into the prompt.
        if state.input_is_scripted() {
            set_drive(world, state, Drive::Paused);
        }
        if let Some(mut recorder) = world.get_resource_mut::<SessionRecorder>() {
            recorder.ask_recording_name();
        }
    }
    let suggestions = Suggestions::new(saved, also_saved);
    let (ticked, all) = suggestions.tally();
    state.status = format!(
        "{}, {}",
        suggestions.session().describe(),
        suggested(ticked, all)
    );
    state.suggestions = Some(suggestions);
}

/// Gives the listed recording the name its prompt got; `close` ends an open prompt.
pub(super) fn name_recording(
    state: &mut GalleryState,
    recorder: &mut SessionRecorder,
    close: bool,
) {
    let Some(name) = recorder.take_recording_name(close) else {
        return;
    };
    let Some(suggestions) = state.suggestions.as_mut() else {
        return;
    };
    match suggestions.name(name.clone()) {
        Ok(()) => {
            let path = suggestions.session().path.clone();
            state.note_written(&path);
        }
        Err(error) => {
            // The action that ended the prompt, or an exit, can hide the status.
            bevy::log::warn!("the recording's name {name:?} was not saved: {error}");
            state.status = format!("Name not saved: {error}. Paste into `name`: {name:?}");
        }
    }
}

fn cannot_save(error: &SessionError) -> String {
    format!("Cannot save the recording: {error}. Press Retry save to try again")
}

pub(super) fn retry_save(world: &mut World, state: &mut GalleryState, recording: bool) {
    let Some(mut recorder) = world.get_resource_mut::<SessionRecorder>() else {
        return;
    };
    let (mut written, result) = recorder.save_unsaved();
    for saved in &written {
        state.note_written(&saved.path);
        bevy::log::info!("{}", saved.describe());
    }
    let paths: Vec<String> = written
        .iter()
        .map(|saved| saved.path.display().to_string())
        .collect();
    // A checklist would cover the panel of the recording that is on.
    if let Some(saved) = written.pop() {
        if recording {
            state.status = saved.describe();
        } else {
            state.tab = GalleryTab::Scenario;
            let older = written.into_iter().map(|saved| saved.path).collect();
            show_saved(world, state, saved, older);
        }
    }
    // Any of them may have taken another name than the one an earlier message gave.
    match result {
        Ok(()) => {
            if let Some((_, older @ [_, ..])) = paths.split_last() {
                state.status = format!("{}. Also saved {}", state.status, older.join(", "));
            }
        }
        Err(error) => {
            state.status = cannot_save(&error);
            if !paths.is_empty() {
                state.status = format!("{}. Saved {}", state.status, paths.join(", "));
            }
        }
    }
}

fn suggested(ticked: usize, all: usize) -> String {
    match all {
        0 => "no checks suggested".to_owned(),
        1 => format!("{ticked} of 1 suggested check kept"),
        _ => format!("{ticked} of {all} suggested checks kept"),
    }
}

pub(super) fn toggle_suggestion(state: &mut GalleryState, checkpoint: Option<usize>, index: usize) {
    let Some(suggestions) = state.suggestions.as_mut() else {
        return;
    };
    let saved = match checkpoint {
        Some(checkpoint) => suggestions.toggle_at_checkpoint(checkpoint, index),
        None => suggestions.toggle(index),
    };
    let mut written = None;
    let status = match saved {
        Ok(()) => {
            let (ticked, all) = suggestions.tally();
            let path = &suggestions.session().path;
            written = Some(path.clone());
            format!("Saved {}, {}", path.display(), suggested(ticked, all))
        }
        Err(error @ SessionError::Edited { .. }) => by_hand(suggestions, checkpoint, index, &error),
        Err(error) => format!("Cannot save the checks: {error}"),
    };
    state.status = status;
    if let Some(path) = written {
        state.note_written(&path);
    }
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
