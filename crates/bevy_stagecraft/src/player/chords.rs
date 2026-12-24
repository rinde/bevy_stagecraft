//! Turns key steps into frames, leaving down the modifiers that an earlier `Key` step holds.

use bevy::input::{ButtonState, keyboard::KeyCode};

use crate::{
    input::SyntheticEvent,
    scenario::{Modifiers, Step},
};

/// The keys that `Key` steps hold, each with the key of the step that holds it.
#[derive(Debug, Default)]
pub(super) struct Chords {
    held: Vec<(KeyCode, KeyCode)>,
}

impl Chords {
    /// `None` for a step that is not a key step.
    pub(super) fn frames(&mut self, step: &Step) -> Option<Vec<Vec<SyntheticEvent>>> {
        match *step {
            Step::Key { key, modifiers } => Some(vec![self.press(key, modifiers, true)]),
            Step::KeyUp { key, modifiers } => Some(vec![self.release(key, modifiers)]),
            Step::Tap { key, modifiers } => Some(vec![
                self.press(key, modifiers, false),
                self.tap_release(key, modifiers),
            ]),
            _ => None,
        }
    }

    fn press(&mut self, key: KeyCode, modifiers: Modifiers, hold: bool) -> Vec<SyntheticEvent> {
        let mut keys = modifiers.keys();
        keys.retain(|modifier| !self.holds(*modifier));
        keys.push(key);
        if hold {
            let chord = modifiers.keys().into_iter().chain([key]);
            self.held.extend(chord.map(|down| (down, key)));
        }
        events(keys, ButtonState::Pressed)
    }

    fn tap_release(&mut self, key: KeyCode, modifiers: Modifiers) -> Vec<SyntheticEvent> {
        let mut keys = vec![key];
        keys.extend(
            modifiers
                .keys()
                .into_iter()
                .rev()
                .filter(|modifier| !self.holds(*modifier)),
        );
        self.held.retain(|(down, _)| *down != key);
        events(keys, ButtonState::Released)
    }

    fn release(&mut self, key: KeyCode, modifiers: Modifiers) -> Vec<SyntheticEvent> {
        let named = modifiers.keys();
        let mut keys = vec![key];
        keys.extend(named.iter().rev().copied().filter(|modifier| {
            !self
                .held
                .iter()
                .any(|(down, holder)| down == modifier && *holder != key)
        }));
        self.held.retain(|(down, holder)| {
            !(keys.contains(down) || *holder == key && named.contains(down))
        });
        events(keys, ButtonState::Released)
    }

    fn holds(&self, key: KeyCode) -> bool {
        self.held.iter().any(|(down, _)| *down == key)
    }
}

fn events(keys: Vec<KeyCode>, state: ButtonState) -> Vec<SyntheticEvent> {
    keys.into_iter()
        .map(|key| SyntheticEvent::Key(key, state))
        .collect()
}
