//! The recorder: starts and stops a session and logs its input.

use core::{fmt, time::Duration};
use std::{fs, path::Path};

use bevy::{
    app::AppExit,
    ecs::{
        entity::Entity,
        message::{Message, MessageCursor, Messages},
        resource::Resource,
        world::World,
    },
    input::{
        ButtonState,
        keyboard::{KeyCode, KeyboardInput},
        mouse::{
            MouseButton, MouseButtonInput, MouseScrollPixelsPerLine, MouseScrollUnit, MouseWheel,
        },
        touch::{TouchInput, TouchPhase},
    },
    math::Vec2,
    time::{Real, Time},
    window::{CursorMoved, Window},
};

use super::{
    Checkpoint, CheckpointTaken, RecordedEvent, RecordedKind, SavedSession, SessionConfig,
    SessionError,
    checkpoint_keys::NameEntry,
    primary_window, read_log,
    saved::{LastWrites, with_checks},
    setup_files::SetupFiles,
    target,
};
use crate::{
    check::Check,
    check::suggest::{WorldSnapshot, suggest_checks},
    extension::{Setup, View, capture_setup, current_view},
    headless::FRAME_STEP,
    script::{FORMAT_VERSION, Script, check_window_size},
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Request {
    Start(String),
    Stop,
}

#[derive(Debug)]
pub(super) struct Active {
    name: String,
    stem: String,
    window_size: Option<(u32, u32)>,
    /// The window's size as last logged.
    size: Option<(u32, u32)>,
    setup: Option<Setup>,
    setup_files: SetupFiles,
    view: Option<View>,
    before: WorldSnapshot,
    checkpoints: Vec<Vec<Check>>,
    pub(super) names: Vec<Option<String>>,
    pub(super) entry: NameEntry,
    elapsed: Duration,
    events: Vec<RecordedEvent>,
    cursor: Option<Vec2>,
    /// With whether the press was one that [`target::starts_pinned`].
    held_buttons: Vec<(MouseButton, bool)>,
    held_keys: Vec<KeyCode>,
    /// The system's touch id, the finger number the log gives it, where it last was, and whether
    /// it came down where [`target::starts_pinned`].
    held_touches: Vec<(u64, u8, Vec2, bool)>,
}

#[derive(Resource, Default)]
pub struct SessionRecorder {
    pub(super) active: Option<Active>,
    request: Option<Request>,
    last: Option<Result<SavedSession, SessionError>>,
    unsaved: Vec<SavedSession>,
    /// Kept after [`Self::take_unsaved`]: a new session must not take a name a retry may write.
    unsaved_stems: Vec<String>,
    /// The prompt for the name of a finished recording.
    pub(super) title: NameEntry,
    entered_title: Option<String>,
    cursors: Cursors,
}

impl fmt::Debug for SessionRecorder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionRecorder")
            .field("recording", &self.active.is_some())
            .field("request", &self.request)
            .field("last", &self.last)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Cursors {
    moved: MessageCursor<CursorMoved>,
    buttons: MessageCursor<MouseButtonInput>,
    wheel: MessageCursor<MouseWheel>,
    keys: MessageCursor<KeyboardInput>,
    touches: MessageCursor<TouchInput>,
}

impl SessionRecorder {
    /// Starts the session that is on over from the world as it is now, under the same file name,
    /// dropping all of it so far; where that fails, no session is on.
    #[cfg(feature = "gallery")]
    pub(crate) fn restart(world: &mut World) -> Result<(), SessionError> {
        with_recorder(world, |world, recorder, config| {
            let Active {
                name,
                stem,
                setup_files,
                ..
            } = recorder
                .active
                .take()
                .ok_or_else(|| SessionError::new("no session is being recorded"))?;
            setup_files.remove();
            recorder.capture(world, config, &name, stem)
        })
    }

    #[must_use]
    pub const fn is_recording(&self) -> bool {
        self.active.is_some()
    }

    pub fn request_start(&mut self, name: impl Into<String>) {
        self.request = Some(Request::Start(name.into()));
    }

    pub fn request_stop(&mut self) {
        self.request = Some(Request::Stop);
    }

    #[must_use]
    pub fn naming(&self) -> Option<&str> {
        self.active.as_ref()?.entry.typed.as_deref()
    }

    /// What is typed so far as the name of a finished recording, while the prompt is open.
    #[must_use]
    pub fn naming_recording(&self) -> Option<&str> {
        self.title.typed.as_deref()
    }

    #[cfg(feature = "gallery")]
    pub(crate) fn ask_recording_name(&mut self) {
        self.title.open();
    }

    /// Closes the prompt, keeping what is typed.
    pub(super) fn close_title(&mut self) {
        let name = self.title.close();
        self.keep_title(name);
    }

    pub(super) fn keep_title(&mut self, name: Option<String>) {
        if name.is_some() {
            self.entered_title = name;
        }
    }

    /// The name a closed prompt was given, once; closes an open one first if `close`.
    #[cfg(feature = "gallery")]
    pub(crate) fn take_recording_name(&mut self, close: bool) -> Option<String> {
        if close {
            self.close_title();
        }
        self.entered_title.take()
    }

    #[must_use]
    pub fn checkpoints_taken(&self) -> usize {
        self.active
            .as_ref()
            .map_or(0, |active| active.checkpoints.len())
    }

    /// The last stop or failed start.
    #[must_use]
    pub const fn last(&self) -> Option<&Result<SavedSession, SessionError>> {
        self.last.as_ref()
    }

    /// Sessions whose file could not be written, oldest first.
    #[must_use]
    pub fn unsaved(&self) -> &[SavedSession] {
        &self.unsaved
    }

    /// Hands over [`Self::unsaved`], for a caller that writes them itself.
    pub fn take_unsaved(&mut self) -> Vec<SavedSession> {
        core::mem::take(&mut self.unsaved)
    }

    /// Writes each of [`Self::unsaved`] and returns those written, which leave the list. A file
    /// created at a session's `path` meanwhile is not replaced: its `path` changes.
    /// # Errors
    ///
    /// The last failure, when any session stays unwritten; the others are still written.
    pub fn save_unsaved(&mut self) -> (Vec<SavedSession>, Result<(), SessionError>) {
        let mut written = Vec::new();
        let mut result = Ok(());
        // The recording that is on has not written its file yet.
        let mut held = self.unsaved_stems.clone();
        held.extend(self.active.as_ref().map(|active| active.stem.clone()));
        for mut session in self.take_unsaved() {
            match session.save_new(&held) {
                Ok(()) => written.push(session),
                Err(error) => {
                    result = Err(error);
                    self.keep_unsaved(session);
                }
            }
        }
        (written, result)
    }
}

/// # Errors
///
/// [`SessionError`] when a session is on, the plugin is not added, or the setup capture, view
/// or directory fails; nothing is recorded then.
pub fn start(world: &mut World, name: &str) -> Result<(), SessionError> {
    with_recorder(world, |world, recorder, config| {
        recorder.begin(world, config, name)
    })
}

/// Takes a checkpoint now, as the checkpoint key does.
/// # Errors
///
/// [`SessionError`] when no session is on or the plugin is not added.
pub fn checkpoint(world: &mut World) -> Result<CheckpointTaken, SessionError> {
    with_recorder(world, |world, recorder, config| {
        recorder.checkpoint(world, config, FRAME_STEP, None)
    })
}

/// A blank name is the same as none, and no prompt opens.
/// # Errors
///
/// [`SessionError`] when no session is on or the plugin is not added.
pub fn checkpoint_named(
    world: &mut World,
    name: impl Into<String>,
) -> Result<CheckpointTaken, SessionError> {
    let name = name.into();
    with_recorder(world, |world, recorder, config| {
        recorder.checkpoint(world, config, FRAME_STEP, Some(name))
    })
}

/// It stays in the file whatever is ticked in the checklists.
/// # Errors
///
/// [`SessionError`] when no session is on or the plugin is not added.
pub fn add_check(world: &mut World, check: Check) -> Result<(), SessionError> {
    with_recorder(world, |_, recorder, _| {
        let active = recorder
            .active
            .as_mut()
            .ok_or_else(|| SessionError::new("no session is being recorded"))?;
        active.events.push(RecordedEvent {
            frame: frame_of(active.elapsed + FRAME_STEP),
            kind: RecordedKind::Check(check),
        });
        Ok(())
    })
}

/// # Errors
///
/// [`SessionError`] when no session is on, the plugin is not added, or, as
/// [`SessionError::Unsaved`], the file cannot be written; the session then also joins
/// [`SessionRecorder::unsaved`].
pub fn stop(world: &mut World) -> Result<SavedSession, SessionError> {
    with_recorder(world, |world, recorder, config| {
        recorder.finish(world, config)
    })
}

fn with_recorder<T>(
    world: &mut World,
    body: impl FnOnce(&mut World, &mut SessionRecorder, &SessionConfig) -> Result<T, SessionError>,
) -> Result<T, SessionError> {
    let config = world
        .get_resource::<SessionConfig>()
        .cloned()
        .ok_or_else(|| SessionError::new("the session plugin is not added"))?;
    let mut recorder = world
        .remove_resource::<SessionRecorder>()
        .ok_or_else(|| SessionError::new("the session plugin is not added"))?;
    let result = body(world, &mut recorder, &config);
    world.insert_resource(recorder);
    result
}

fn frame_of(elapsed: Duration) -> u32 {
    let step = FRAME_STEP.as_nanos().max(1);
    u32::try_from((elapsed.as_nanos() + step / 2) / step).unwrap_or(u32::MAX)
}

pub(super) fn record_session(world: &mut World) {
    let Some(config) = world.get_resource::<SessionConfig>().cloned() else {
        return;
    };
    let Some(mut recorder) = world.remove_resource::<SessionRecorder>() else {
        return;
    };
    recorder.log(world);
    match recorder.request.take() {
        Some(Request::Start(name)) => {
            let result = recorder.begin(world, &config, &name);
            if let Err(error) = result {
                bevy::log::warn!("cannot start recording a session: {error}");
                recorder.last = Some(Err(error));
            }
        }
        Some(Request::Stop) => {
            let result = recorder.finish(world, &config);
            if let Err(error) = &result {
                bevy::log::warn!("cannot save the session: {error}");
            }
            recorder.last = Some(result);
        }
        None => {}
    }
    world.insert_resource(recorder);
}

pub(super) fn save_on_exit(world: &mut World) {
    let closing = world
        .get_resource::<Messages<AppExit>>()
        .is_some_and(|messages| !messages.is_empty());
    let recording = world
        .get_resource::<SessionRecorder>()
        .is_some_and(SessionRecorder::is_recording);
    if closing && recording {
        match stop(world) {
            Ok(saved) => bevy::log::info!("{}", saved.describe()),
            Err(error) => bevy::log::error!("cannot save the session: {error}"),
        }
    }
}

/// Rounds to a tenth of a pixel so a file does not fill with digits.
fn tidy(position: Vec2) -> Vec2 {
    (position * 10.0).round() / 10.0
}

fn unread<M: Message + Clone>(world: &World, cursor: &mut MessageCursor<M>) -> Vec<M> {
    world
        .get_resource::<Messages<M>>()
        .map_or_default(|messages| cursor.read(messages).cloned().collect())
}

/// In whole logical pixels, as a script has it. A minimized window can be 0 x 0, which no script
/// can ask for.
fn logical_size(world: &World, window: Entity) -> Option<(u32, u32)> {
    let size = world
        .get::<Window>(window)?
        .resolution
        .size()
        .round()
        .as_uvec2();
    check_window_size((size.x, size.y))
        .is_ok()
        .then_some((size.x, size.y))
}

impl Active {
    /// The display's scale factor is not the scenario's to fix, so a change of it that keeps the
    /// logical size logs nothing.
    fn log_size(&mut self, world: &World, window: Entity, frame: u32) {
        let Some(size) = logical_size(world, window) else {
            return;
        };
        if self.size.replace(size) != Some(size) {
            let (width, height) = size;
            self.events.push(RecordedEvent {
                frame,
                kind: RecordedKind::Resized { width, height },
            });
        }
    }

    fn log_button(&mut self, world: &World, frame: u32, press: &MouseButtonInput) {
        if press.state == ButtonState::Pressed {
            self.close_naming();
        }
        let pressless = press.state == ButtonState::Released
            && !self
                .held_buttons
                .iter()
                .any(|(held, _)| *held == press.button);
        let Some(position) = self.cursor.filter(|_| !pressless) else {
            return;
        };
        // Any button held: another one's step would move the pointer in the middle of the gesture.
        let pinned = self.held_buttons.iter().any(|(_, pinned)| *pinned);
        match press.state {
            ButtonState::Pressed => self
                .held_buttons
                .push((press.button, target::starts_pinned(world, position))),
            ButtonState::Released => self.held_buttons.retain(|(held, _)| *held != press.button),
        }
        self.events.push(RecordedEvent {
            frame,
            kind: RecordedKind::Button {
                button: press.button,
                state: press.state,
                position,
                target: target::classify(world, position, pinned),
            },
        });
    }

    /// A finger that came down before the session began, or that touches down twice, is ignored.
    fn log_touch(&mut self, world: &World, frame: u32, touch: &TouchInput) {
        let position = tidy(touch.position);
        let held = self
            .held_touches
            .iter()
            .position(|(id, ..)| *id == touch.id);
        let (finger, pinned) = match (touch.phase, held) {
            (TouchPhase::Started, None) => {
                self.close_naming();
                let Some(finger) = (0..=u8::MAX).find(|candidate| {
                    self.held_touches
                        .iter()
                        .all(|(_, used, ..)| used != candidate)
                }) else {
                    return;
                };
                let pinned = target::starts_pinned(world, position);
                self.held_touches.push((touch.id, finger, position, pinned));
                (finger, pinned)
            }
            (TouchPhase::Moved, Some(at)) => {
                let Some((_, finger, last, pinned)) = self.held_touches.get_mut(at) else {
                    return;
                };
                *last = position;
                let (finger, pinned) = (*finger, *pinned);
                // Several moves in one frame are one move, to where it ended.
                if let Some(RecordedEvent {
                    frame: last_frame,
                    kind:
                        RecordedKind::Touch {
                            finger: last_finger,
                            phase: TouchPhase::Moved,
                            position: last_position,
                            target,
                        },
                }) = self.events.last_mut()
                    && *last_frame == frame
                    && *last_finger == finger
                {
                    *last_position = position;
                    *target = target::classify(world, position, pinned);
                    return;
                }
                (finger, pinned)
            }
            (TouchPhase::Ended | TouchPhase::Canceled, Some(at)) => {
                let (_, finger, _, pinned) = self.held_touches.remove(at);
                (finger, pinned)
            }
            _ => return,
        };
        self.events.push(RecordedEvent {
            frame,
            kind: RecordedKind::Touch {
                finger,
                phase: touch.phase,
                position,
                target: target::classify(world, position, pinned),
            },
        });
    }
}

impl SessionRecorder {
    fn keep_unsaved(&mut self, session: SavedSession) {
        self.unsaved_stems.extend(
            session
                .path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned()),
        );
        self.unsaved.push(session);
    }

    fn close_title_on_press(&mut self, buttons: &[MouseButtonInput], touches: &[TouchInput]) {
        let pressed = buttons
            .iter()
            .any(|press| press.state == ButtonState::Pressed)
            || touches
                .iter()
                .any(|touch| touch.phase == TouchPhase::Started);
        if pressed {
            self.close_title();
        }
    }

    fn log(&mut self, world: &mut World) {
        let moves = unread(world, &mut self.cursors.moved);
        let buttons = unread(world, &mut self.cursors.buttons);
        let wheel = unread(world, &mut self.cursors.wheel);
        let keys = unread(world, &mut self.cursors.keys);
        let touches = unread(world, &mut self.cursors.touches);
        let delta = world
            .get_resource::<Time<Real>>()
            .map_or(FRAME_STEP, Time::delta);
        let line_pixels = world
            .get_resource::<MouseScrollPixelsPerLine>()
            .copied()
            .unwrap_or_default();
        let Some((window, _)) = primary_window(world) else {
            return;
        };
        self.close_title_on_press(&buttons, &touches);
        let Some(active) = self.active.as_mut() else {
            return;
        };
        active.elapsed += delta;
        let frame = frame_of(active.elapsed);
        let world: &World = world;
        // Before the input, whose positions are in the new window.
        active.log_size(world, window, frame);

        // Kinds are not ordered against each other, so the cursor moves before anything is pressed.
        if let Some(position) = moves
            .iter()
            .filter(|moved| moved.window == window)
            .map(|moved| tidy(moved.position))
            .next_back()
        {
            active.cursor = Some(position);
            active.events.push(RecordedEvent {
                frame,
                kind: RecordedKind::Moved(position),
            });
        }
        for press in buttons.iter().filter(|press| press.window == window) {
            active.log_button(world, frame, press);
        }
        for turn in wheel.iter().filter(|turn| turn.window == window) {
            let Some(position) = active.cursor else {
                continue;
            };
            let turned = Vec2::new(turn.x, turn.y);
            let pixels = match turn.unit {
                MouseScrollUnit::Line => turned * line_pixels,
                MouseScrollUnit::Pixel => turned,
            };
            active.events.push(RecordedEvent {
                frame,
                kind: RecordedKind::Wheel {
                    x: pixels.x,
                    y: pixels.y,
                    position,
                },
            });
        }
        for touch in touches.iter().filter(|touch| touch.window == window) {
            active.log_touch(world, frame, touch);
        }
        // The operating system repeats a held key; a script holds it once.
        for key in keys
            .iter()
            .filter(|key| key.window == window && !key.repeat)
        {
            if key.state == ButtonState::Released && !active.held_keys.contains(&key.key_code) {
                continue;
            }
            match key.state {
                ButtonState::Pressed => active.held_keys.push(key.key_code),
                ButtonState::Released => active.held_keys.retain(|held| *held != key.key_code),
            }
            active.events.push(RecordedEvent {
                frame,
                kind: RecordedKind::Key {
                    key: key.key_code,
                    state: key.state,
                    text: key.text.as_ref().map(ToString::to_string),
                },
            });
        }
    }

    fn begin(
        &mut self,
        world: &mut World,
        config: &SessionConfig,
        name: &str,
    ) -> Result<(), SessionError> {
        if self.active.is_some() {
            return Err(SessionError::new("a session is already being recorded"));
        }
        fs::create_dir_all(&config.dir).map_err(|error| {
            SessionError::new(format!("cannot create {}: {error}", config.dir.display()))
        })?;
        let stem = free_stem(&config.dir, name, &self.unsaved_stems)
            .map_err(|error| SessionError::new(format!("no file name could be chosen: {error}")))?;
        self.capture(world, config, name, stem)
    }

    fn capture(
        &mut self,
        world: &mut World,
        config: &SessionConfig,
        name: &str,
        stem: String,
    ) -> Result<(), SessionError> {
        let setup = capture_setup(world, &config.dir, &stem).map_err(|error| {
            SessionError::new(format!("the app's setup could not be captured: {error}"))
        })?;
        let setup_files = if setup.is_some() {
            SetupFiles::read(&config.dir, &stem).map_err(|error| {
                SessionError::new(format!("the setup's files could not be read: {error}"))
            })?
        } else {
            SetupFiles::default()
        };
        let view = current_view(world)
            .map_err(|error| SessionError::new(format!("the app's view is unknown: {error}")))?;
        let before = config.hooks.snapshot(world);
        let (window, cursor) = primary_window(world).unzip();
        let window_size = window.and_then(|window| logical_size(world, window));
        // Whatever arrived before now is not part of the session.
        drop(unread(world, &mut self.cursors.moved));
        drop(unread(world, &mut self.cursors.buttons));
        drop(unread(world, &mut self.cursors.wheel));
        drop(unread(world, &mut self.cursors.keys));
        drop(unread(world, &mut self.cursors.touches));
        self.close_title();
        self.active = Some(Active {
            name: name.to_owned(),
            stem,
            window_size,
            size: window_size,
            setup,
            setup_files,
            view,
            before,
            checkpoints: Vec::new(),
            names: Vec::new(),
            entry: NameEntry::default(),
            elapsed: Duration::ZERO,
            events: Vec::new(),
            cursor: cursor.flatten(),
            held_buttons: Vec::new(),
            held_keys: Vec::new(),
            held_touches: Vec::new(),
        });
        Ok(())
    }

    /// Logged `ahead` frames after the last one, before whatever input comes in that frame.
    pub(super) fn checkpoint(
        &mut self,
        world: &mut World,
        config: &SessionConfig,
        ahead: Duration,
        name: Option<String>,
    ) -> Result<CheckpointTaken, SessionError> {
        let active = self
            .active
            .as_mut()
            .ok_or_else(|| SessionError::new("no session is being recorded"))?;
        active.close_naming();
        let now = config.hooks.snapshot(world);
        let candidates = suggest_checks(&active.before, &now, world);
        active.before = now;
        active.events.push(RecordedEvent {
            frame: frame_of(active.elapsed + ahead),
            kind: RecordedKind::Checkpoint,
        });
        let taken = CheckpointTaken {
            number: active.checkpoints.len() + 1,
            candidates: candidates.len(),
        };
        active.checkpoints.push(candidates);
        active
            .names
            .push(name.filter(|name| !name.trim().is_empty()));
        if world.write_message(taken).is_none() {
            bevy::log::warn!("checkpoint {} taken, but nothing can show it", taken.number);
        }
        Ok(taken)
    }

    fn finish(
        &mut self,
        world: &World,
        config: &SessionConfig,
    ) -> Result<SavedSession, SessionError> {
        let mut active = self
            .active
            .take()
            .ok_or_else(|| SessionError::new("no session is being recorded"))?;
        let end = frame_of(active.elapsed);
        // Let go of what is still down so the script never ends with one stuck.
        let position = active.cursor.unwrap_or(Vec2::ZERO);
        for (button, _) in core::mem::take(&mut active.held_buttons) {
            active.events.push(RecordedEvent {
                frame: end,
                kind: RecordedKind::Button {
                    button,
                    state: ButtonState::Released,
                    position,
                    target: crate::targets::Target::screen(position),
                },
            });
        }
        for key in core::mem::take(&mut active.held_keys) {
            active.events.push(RecordedEvent {
                frame: end,
                kind: RecordedKind::Key {
                    key,
                    state: ButtonState::Released,
                    text: None,
                },
            });
        }
        for (_, finger, position, _) in core::mem::take(&mut active.held_touches) {
            active.events.push(RecordedEvent {
                frame: end,
                kind: RecordedKind::Touch {
                    finger,
                    phase: TouchPhase::Ended,
                    position,
                    target: crate::targets::Target::screen(position),
                },
            });
        }
        active.close_naming();
        let logged = read_log(&active.events, end, &config.options);
        let after = config.hooks.snapshot(world);
        let candidates = suggest_checks(&active.before, &after, world);
        let checkpoints: Vec<Checkpoint> = logged
            .checkpoints
            .iter()
            .zip(active.checkpoints)
            .zip(active.names)
            .map(|((at, candidates), name)| Checkpoint {
                at: *at,
                name,
                candidates,
            })
            .collect();
        let kept: Vec<Vec<Check>> = checkpoints
            .iter()
            .map(|checkpoint| checkpoint.candidates.clone())
            .collect();
        let script = Script {
            format_version: FORMAT_VERSION,
            name: active.name,
            window_size: active.window_size,
            action_timeout: None,
            // The display's own scale factor is not the scenario's to fix.
            scale_factor: None,
            setup: active.setup,
            view: active.view,
            // A freshly recorded script runs in every variant.
            variants: Vec::new(),
            tags: Vec::new(),
            skip: None,
            fixme: None,
            should_fail: None,
            steps: with_checks(&logged.steps, &checkpoints, &kept),
            expect: candidates.clone(),
        };
        let path = config.dir.join(format!("{}.ron", active.stem));
        let mut saved = SavedSession {
            path,
            written: LastWrites::default(),
            script,
            candidates,
            checkpoints,
            recorded: logged.steps,
            setup_files: active.setup_files,
        };
        let result = match saved.save_new(&self.unsaved_stems) {
            Ok(()) => Ok(saved),
            Err(error) => {
                // Its setup's files keep the first name, whatever `path` became.
                self.unsaved_stems.push(active.stem);
                self.keep_unsaved(saved.clone());
                Err(SessionError::Unsaved {
                    reason: error.to_string(),
                    session: Box::new(saved),
                })
            }
        };
        self.last = Some(result.clone());
        result
    }
}

/// No file in `dir` starts with `"{stem}."`, so an orphaned saved world or capture file is safe too.
fn free_stem(dir: &Path, name: &str, held: &[String]) -> Result<String, crate::save::SaveError> {
    crate::save::free_session_stem(dir, &stem_of(name), held)
}

pub(super) fn stem_of(name: &str) -> String {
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
        "session".to_owned()
    } else {
        stem
    }
}
