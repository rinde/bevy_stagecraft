use alloc::collections::BTreeMap;

use bevy::{
    input::{ButtonState, keyboard::KeyCode, mouse::MouseButton, touch::TouchPhase},
    math::Vec2,
};

use crate::input::SyntheticEvent;

/// The buttons, keys and fingers the player's events left down.
#[derive(Debug, Default)]
pub(super) struct Pressed {
    buttons: Vec<MouseButton>,
    /// In the order pressed.
    keys: Vec<KeyCode>,
    fingers: BTreeMap<u64, Vec2>,
}

impl Pressed {
    pub(super) fn record(&mut self, event: &SyntheticEvent) {
        match *event {
            SyntheticEvent::Button(button, state) => set_down(&mut self.buttons, button, state),
            SyntheticEvent::Key(key, state) | SyntheticEvent::Character { key, state, .. } => {
                set_down(&mut self.keys, key, state);
            }
            SyntheticEvent::Touch {
                finger,
                phase: TouchPhase::Started | TouchPhase::Moved,
                position,
            } => {
                self.fingers.insert(finger, position);
            }
            SyntheticEvent::Touch { finger, .. } => {
                self.fingers.remove(&finger);
            }
            SyntheticEvent::MoveCursor(_) | SyntheticEvent::Wheel { .. } => {}
        }
    }

    /// Fingers are canceled, not lifted, so that they click nothing.
    pub(super) fn releases(self) -> impl Iterator<Item = SyntheticEvent> {
        let fingers = self
            .fingers
            .into_iter()
            .map(|(finger, position)| SyntheticEvent::Touch {
                finger,
                phase: TouchPhase::Canceled,
                position,
            });
        let buttons = self
            .buttons
            .into_iter()
            .map(|button| SyntheticEvent::Button(button, ButtonState::Released));
        let keys = self
            .keys
            .into_iter()
            .rev()
            .map(|key| SyntheticEvent::Key(key, ButtonState::Released));
        fingers.chain(buttons).chain(keys)
    }
}

fn set_down<T: PartialEq>(down: &mut Vec<T>, input: T, state: ButtonState) {
    down.retain(|held| *held != input);
    if state.is_pressed() {
        down.push(input);
    }
}
