//! Takes the checkpoint key, and the name typed after it, out of the keyboard before the app
//! reads it.

use core::time::Duration;

use bevy::{
    ecs::{
        message::{Message, MessageCursor, Messages},
        system::Local,
        world::World,
    },
    input::{
        ButtonState,
        keyboard::{KeyCode, KeyboardInput},
    },
    time::{Real, Time},
    window::WindowEvent,
};

use super::{
    SessionConfig, primary_window,
    recorder::{Active, SessionRecorder},
};
use crate::headless::FRAME_STEP;

/// More is not taken, so a stuck key cannot fill the caption.
const MAX_NAME_CHARS: usize = 60;

/// Only unread messages go back after emptying the buffer; the older ones would be read twice.
fn take_out<M: Message + Clone>(
    world: &mut World,
    cursor: &mut MessageCursor<M>,
    is_key: impl Fn(&M) -> bool,
) -> Vec<M> {
    let Some(mut messages) = world.get_resource_mut::<Messages<M>>() else {
        return Vec::new();
    };
    let unread = cursor.len(&messages);
    let found = cursor.read(&messages).any(&is_key);
    if !found {
        return Vec::new();
    }
    let all: Vec<M> = messages.drain().collect();
    let older = all.len().saturating_sub(unread);
    let mut taken = Vec::new();
    for message in all.into_iter().skip(older) {
        if is_key(&message) {
            taken.push(message);
        } else {
            messages.write(message);
        }
    }
    *cursor = messages.get_cursor_current();
    taken
}

/// The prompt for a name, typed into the keys it takes.
#[derive(Debug, Default)]
pub(super) struct NameEntry {
    pub(super) typed: Option<String>,
    /// Keys whose press the name took, so the app sees neither press nor release.
    swallowed: Vec<KeyCode>,
}

enum Typed {
    Passed,
    Taken,
    Closed(Option<String>),
}

impl NameEntry {
    pub(super) fn open(&mut self) {
        self.typed = Some(String::new());
    }

    pub(super) const fn takes_keys(&self) -> bool {
        self.typed.is_some() || !self.swallowed.is_empty()
    }

    /// A name of only blanks is none.
    pub(super) fn close(&mut self) -> Option<String> {
        let typed = self.typed.take()?;
        let typed = typed.trim();
        (!typed.is_empty()).then(|| typed.to_owned())
    }

    /// Only a key of the app's window has a release to keep from the app.
    fn take_key(&mut self, input: &KeyboardInput, in_app: bool) -> Typed {
        let key = input.key_code;
        let swallowed = self.swallowed.iter().position(|taken| *taken == key);
        if input.state == ButtonState::Released {
            return match swallowed {
                Some(index) => {
                    self.swallowed.remove(index);
                    Typed::Taken
                }
                None if !in_app && self.typed.is_some() => Typed::Taken,
                None => Typed::Passed,
            };
        }
        if self.typed.is_none() {
            return if swallowed.is_some() {
                Typed::Taken
            } else {
                Typed::Passed
            };
        }
        if in_app && swallowed.is_none() {
            self.swallowed.push(key);
        }
        match key {
            KeyCode::Enter | KeyCode::NumpadEnter => return Typed::Closed(self.close()),
            KeyCode::Escape => self.typed = None,
            KeyCode::Backspace => {
                if let Some(typed) = self.typed.as_mut() {
                    typed.pop();
                }
            }
            _ => {
                if let (Some(typed), Some(text)) = (self.typed.as_mut(), input.text.as_ref()) {
                    for letter in text.chars().filter(|letter| !letter.is_control()) {
                        if typed.chars().count() < MAX_NAME_CHARS {
                            typed.push(letter);
                        }
                    }
                }
            }
        }
        Typed::Taken
    }
}

pub(super) fn take_checkpoints(
    world: &mut World,
    mut keys: Local<MessageCursor<KeyboardInput>>,
    mut window_events: Local<MessageCursor<WindowEvent>>,
) {
    let recording = world
        .get_resource::<SessionRecorder>()
        .is_some_and(SessionRecorder::is_recording);
    let prompting = !recording
        && world
            .get_resource::<SessionRecorder>()
            .is_some_and(SessionRecorder::takes_keys);
    let listening = recording || prompting;
    let config = listening
        .then(|| world.get_resource::<SessionConfig>().cloned())
        .flatten();
    let window = primary_window(world).map(|(window, _)| window);
    let (Some(config), Some(window), true) = (config, window, listening) else {
        // Keep the cursors current so a later session does not take old messages for new ones.
        drop(take_out(world, &mut keys, |_| false));
        drop(take_out(world, &mut window_events, |_| false));
        return;
    };
    let key = config.hooks.checkpoint();
    // Decide before reading, so keys written with the checkpoint key in one update still reach the app.
    let typing = world
        .get_resource::<SessionRecorder>()
        .is_some_and(SessionRecorder::takes_keys);
    let taken = take_out(world, &mut keys, |input| {
        // The prompt after a stop is typed into whichever window has the keyboard.
        if recording {
            input.window == window && (input.key_code == key || typing)
        } else {
            typing
        }
    });
    let mut consumed = Vec::new();
    if !taken.is_empty() {
        let delta = world
            .get_resource::<Time<Real>>()
            .map_or(FRAME_STEP, Time::delta);
        let Some(mut recorder) = world.remove_resource::<SessionRecorder>() else {
            return;
        };
        let mut passed = Vec::new();
        for input in taken {
            let in_app = input.window == window;
            if recorder.handle_key(world, &config, delta, &input, in_app) {
                consumed.push(input);
            } else {
                passed.push(input);
            }
        }
        world.insert_resource(recorder);
        if let Some(mut messages) = world.get_resource_mut::<Messages<KeyboardInput>>() {
            for input in passed {
                messages.write(input);
            }
            *keys = messages.get_cursor_current();
        }
    }
    // Apps can read the keyboard through the window events too.
    drop(take_out(world, &mut window_events, |event| {
        matches!(event, WindowEvent::KeyboardInput(input)
            if consumed.contains(input))
    }));
}

impl SessionRecorder {
    fn takes_keys(&self) -> bool {
        self.active.as_ref().map_or_else(
            || self.title.takes_keys(),
            |active| active.entry.takes_keys(),
        )
    }

    /// Returns whether the key stays taken; if not it goes back to the app.
    pub(super) fn handle_key(
        &mut self,
        world: &mut World,
        config: &SessionConfig,
        delta: Duration,
        input: &KeyboardInput,
        in_app: bool,
    ) -> bool {
        if self.active.is_none() {
            return match self.title.take_key(input, in_app) {
                Typed::Passed => false,
                Typed::Taken => true,
                Typed::Closed(name) => {
                    self.keep_title(name);
                    true
                }
            };
        }
        if input.key_code == config.hooks.checkpoint() {
            if input.state == ButtonState::Pressed && !input.repeat {
                match self.checkpoint(world, config, delta, None) {
                    Ok(_) if config.hooks.asks_names() => {
                        if let Some(active) = self.active.as_mut() {
                            active.entry.open();
                        }
                    }
                    Ok(_) => {}
                    Err(error) => bevy::log::warn!("cannot take a checkpoint: {error}"),
                }
            }
            return true;
        }
        self.active
            .as_mut()
            .is_some_and(|active| active.take_key(input))
    }
}

impl Active {
    /// Returns whether the app must not see the key.
    fn take_key(&mut self, input: &KeyboardInput) -> bool {
        match self.entry.take_key(input, true) {
            Typed::Passed => false,
            Typed::Taken => true,
            Typed::Closed(name) => {
                self.name_checkpoint(name);
                true
            }
        }
    }

    pub(super) fn close_naming(&mut self) {
        let name = self.entry.close();
        self.name_checkpoint(name);
    }

    fn name_checkpoint(&mut self, name: Option<String>) {
        if let Some(name) = name
            && let Some(slot) = self.names.last_mut()
        {
            *slot = Some(name);
        }
    }
}
