//! Reads the keyboard: typing, taps and chords.

use bevy::input::{ButtonState, keyboard::KeyCode};

use super::{Emitter, RecordedEvent, RecordedKind, frames_u16};
use crate::scenario::{Modifiers, Step};

impl Emitter {
    pub(super) fn key(
        &mut self,
        events: &[RecordedEvent],
        at: usize,
        key: KeyCode,
        state: ButtonState,
    ) -> usize {
        let Some(event) = events.get(at) else {
            return at + 1;
        };
        self.flush(None);
        if let Some(typing) = self.typing_at(events, at) {
            self.wait_until(event.frame);
            self.emit(Step::type_text(typing.text));
            // Playback types a character a frame, however slowly the person did; the rest of the log is
            // measured from where they stopped.
            let wanted = typing.end_frame.saturating_sub(self.cut);
            self.cut = self.cut.saturating_add(wanted.saturating_sub(self.clock));
            self.typed_releases = typing.releases;
            return typing.next;
        }
        self.wait_until(event.frame);
        if modifier_of(key).is_some() {
            match state {
                ButtonState::Pressed => {
                    if !self.held.contains(&key) {
                        self.held.push(key);
                    }
                }
                ButtonState::Released => self.held.retain(|held| *held != key),
            }
        }
        if state == ButtonState::Released {
            self.emit(Step::KeyUp {
                key,
                modifiers: Modifiers::NONE,
            });
            return at + 1;
        }
        let release = events.iter().enumerate().skip(at + 1).find(|(_, other)| {
            matches!(
                &other.kind,
                RecordedKind::Key { key: other_key, state: ButtonState::Released, .. }
                    if *other_key == key
            )
        });
        if let Some((release_at, release)) = release
            && release_at == at + 1
            && release.frame.saturating_sub(event.frame) <= self.options.hold_frames
        {
            self.emit(Step::tap(key));
            // The tap swallows the release, so the key is up again.
            self.held.retain(|held| *held != key);
            return release_at + 1;
        }
        self.emit(Step::Key {
            key,
            modifiers: Modifiers::NONE,
        });
        at + 1
    }

    /// Removed rather than skipped, so an Enter released after them still reads as a `Tap`.
    pub(super) fn leave_out_typed(&mut self, events: &mut Vec<RecordedEvent>) {
        let releases = core::mem::take(&mut self.typed_releases);
        if releases.is_empty() {
            return;
        }
        let mut index = 0;
        events.retain(|_| {
            let keep = !releases.contains(&index);
            index += 1;
            keep
        });
    }

    /// Control characters and text typed with Control, Alt or Super held are not typing; those stay `Tap`s.
    fn typing_at(&self, events: &[RecordedEvent], at: usize) -> Option<Typing> {
        let held_back = self.held.iter().any(|key| {
            [Modifiers::CTRL, Modifiers::ALT, Modifiers::SUPER]
                .contains(&modifier_of(*key).unwrap_or(Modifiers::NONE))
        });
        let mut last_frame = events.get(at)?.frame;
        let mut text = String::new();
        let mut pending: Vec<KeyCode> = Vec::new();
        // Where each typed letter was pressed and released.
        let mut releases: Vec<(usize, usize)> = Vec::new();
        let mut shifts = 0_u32;
        // Kept as numbers so the text is copied once, not at every boundary (quadratic otherwise).
        let mut found: Option<(usize, usize, u32)> = None;
        for (index, event) in events.iter().enumerate().skip(at) {
            if event.frame.saturating_sub(last_frame) > self.options.idle_frames {
                break;
            }
            last_frame = event.frame;
            let RecordedKind::Key {
                key,
                state,
                text: produced,
            } = &event.kind
            else {
                break;
            };
            let is_shift = modifier_of(*key) == Some(Modifiers::SHIFT);
            match state {
                ButtonState::Pressed if is_shift => shifts = shifts.saturating_add(1),
                ButtonState::Pressed => {
                    let Some(produced) = produced.as_deref().filter(|produced| is_typed(produced))
                    else {
                        break;
                    };
                    if held_back || pending.contains(key) {
                        break;
                    }
                    let release = self.release_of(events, index, *key);
                    let up_at = release.map_or(self.end, |(_, frame)| frame);
                    if up_at.saturating_sub(event.frame) > self.options.hold_frames {
                        break;
                    }
                    releases.extend(release.map(|(release_at, _)| (index, release_at)));
                    pending.push(*key);
                    text.push_str(produced);
                }
                ButtonState::Released if is_shift => {
                    let Some(left) = shifts.checked_sub(1) else {
                        break;
                    };
                    shifts = left;
                }
                ButtonState::Released => {
                    let Some(position) = pending.iter().position(|pressed| pressed == key) else {
                        break;
                    };
                    pending.remove(position);
                }
            }
            if shifts == 0 && !text.is_empty() {
                found = Some((text.len(), index + 1, event.frame));
            }
        }
        let (length, next, end_frame) = found?;
        text.truncate(length);
        let releases = releases
            .into_iter()
            .filter(|(pressed, released)| *pressed < next && *released >= next)
            .map(|(_, released)| released)
            .collect();
        Some(Typing {
            text,
            next,
            end_frame,
            releases,
        })
    }

    /// The index and frame of the release, looked for no further than a typed key is held.
    fn release_of(
        &self,
        events: &[RecordedEvent],
        pressed: usize,
        key: KeyCode,
    ) -> Option<(usize, u32)> {
        let since = events.get(pressed)?.frame;
        events
            .iter()
            .enumerate()
            .skip(pressed + 1)
            .take_while(|(_, event)| event.frame.saturating_sub(since) <= self.options.hold_frames)
            .find(|(_, event)| {
                matches!(
                    &event.kind,
                    RecordedKind::Key { key: other, state: ButtonState::Released, .. }
                        if *other == key
                )
            })
            .map(|(at, event)| (at, event.frame))
    }
}

struct Typing {
    text: String,
    next: usize,
    end_frame: u32,
    releases: Vec<usize>,
}

fn is_typed(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|character| !character.is_control())
}

const fn modifier_of(key: KeyCode) -> Option<Modifiers> {
    match key {
        KeyCode::ShiftLeft | KeyCode::ShiftRight => Some(Modifiers::SHIFT),
        KeyCode::ControlLeft | KeyCode::ControlRight => Some(Modifiers::CTRL),
        KeyCode::AltLeft | KeyCode::AltRight => Some(Modifiers::ALT),
        KeyCode::SuperLeft | KeyCode::SuperRight => Some(Modifiers::SUPER),
        _ => None,
    }
}

const CHORD_WAIT_FRAMES: u32 = 6;

/// A checkpoint that fell inside a chord moves to after it, past the `Wait` for the folded frames.
pub(super) fn fold_chords(steps: Vec<Step>, checkpoints: &[usize]) -> (Vec<Step>, Vec<usize>) {
    let mut out: Vec<Step> = Vec::with_capacity(steps.len());
    let mut folded_before = vec![0; steps.len() + 1];
    let mut at = 0;
    while let Some(step) = steps.get(at) {
        let used = if let Some((tap, used)) = chord_at(&steps, at) {
            let recorded = steps
                .iter()
                .skip(at)
                .take(used)
                .map(Step::frames)
                .sum::<u32>();
            let folded = recorded.saturating_sub(tap.frames());
            out.push(tap);
            out.push(Step::Wait(frames_u16(folded)));
            used
        } else {
            out.push(step.clone());
            1
        };
        for boundary in folded_before.iter_mut().skip(at + 1).take(used) {
            *boundary = out.len();
        }
        at += used;
    }
    let checkpoints = checkpoints
        .iter()
        .map(|before| folded_before.get(*before).copied().unwrap_or(out.len()))
        .collect();
    (out, checkpoints)
}

fn chord_at(steps: &[Step], at: usize) -> Option<(Step, usize)> {
    let Some(Step::Key {
        key,
        modifiers: Modifiers::NONE,
    }) = steps.get(at)
    else {
        return None;
    };
    let modifier = modifier_of(*key)?;
    let mut waited = 0;
    let mut tapped = None;
    for (offset, step) in steps.iter().enumerate().skip(at + 1) {
        match (step, tapped) {
            (Step::Wait(frames), _) => waited += u32::from(*frames),
            (
                Step::Tap {
                    key: pressed,
                    modifiers: Modifiers::NONE,
                },
                None,
            ) if modifier_of(*pressed).is_none() => tapped = Some(*pressed),
            (
                Step::KeyUp {
                    key: released,
                    modifiers: Modifiers::NONE,
                },
                Some(pressed),
            ) if released == key && waited <= CHORD_WAIT_FRAMES => {
                return Some((
                    Step::Tap {
                        key: pressed,
                        modifiers: modifier,
                    },
                    offset + 1 - at,
                ));
            }
            _ => return None,
        }
    }
    None
}
