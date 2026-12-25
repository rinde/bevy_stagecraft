//! Turns key steps into frames, leaving down the modifiers that an earlier `Key` step holds.

use bevy::{
    ecs::world::World,
    input::{ButtonInput, ButtonState, keyboard::KeyCode},
};

use crate::{
    input::{SyntheticEvent, SyntheticInput},
    scenario::{Modifiers, Step},
};

/// The keys that `Key` steps hold, each with the key of the step that holds it.
#[derive(Debug, Default)]
pub(super) struct Chords {
    held: Vec<(KeyCode, KeyCode)>,
}

impl Chords {
    /// Bevy releases keys on its own, for example when the window loses focus.
    pub(super) fn forget_released(&mut self, world: &World) {
        let Some(down) = world.get_resource::<ButtonInput<KeyCode>>() else {
            return;
        };
        let input = world.get_resource::<SyntheticInput>();
        self.held.retain(|(key, _)| {
            down.pressed(*key) || input.is_some_and(|input| input.queues_key(*key))
        });
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_modifier_whose_press_is_still_queued_is_not_forgotten() {
        let shift = KeyCode::ShiftLeft;
        let mut chords = Chords::default();
        chords.press(KeyCode::KeyQ, Modifiers::SHIFT, true);
        let mut world = World::new();
        world.init_resource::<ButtonInput<KeyCode>>();
        let mut input = SyntheticInput::default();
        input.press_key(shift);
        world.insert_resource(input);

        chords.forget_released(&world);
        assert!(chords.holds(shift));

        world.insert_resource(SyntheticInput::default());
        chords.forget_released(&world);
        assert!(!chords.holds(shift));
    }
}
