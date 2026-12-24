//! Reads the mouse: moves, presses, drags and the wheel.

use bevy::{
    input::{ButtonState, mouse::MouseButton},
    math::Vec2,
};

use super::{Emitter, RecordedEvent, RecordedKind, SAME_PLACE, frames_u16, simplify::simplify};
use crate::{scenario::Step, targets::Target};

impl Emitter {
    /// A `Drag` holds at most `u16::MAX` frames; a longer one is spelled out as a move, press, glides and release.
    fn emit_drag(
        &mut self,
        button: MouseButton,
        (from, start): (&Target, Vec2),
        (to, end): (&Target, Vec2),
        frames: u32,
    ) {
        if u16::try_from(frames).is_ok() {
            self.emit(Step::Drag {
                from: from.clone(),
                to: to.clone(),
                frames: frames_u16(frames),
            });
        } else {
            self.emit(Step::MoveTo(from.clone()));
            self.pointer = Some(start);
            self.emit(Step::Press(button));
            self.emit_glide(to.clone(), end, frames);
            self.emit(Step::Release(button));
        }
    }

    /// A `Glide` longer than `u16::MAX` frames is cut into legs on the straight line; without a
    /// known start all legs aim at `target`.
    fn emit_glide(&mut self, target: Target, to: Vec2, frames: u32) {
        let from = self.pointer;
        let mut done = 0_u32;
        while done < frames {
            let chunk = frames_u16(frames.saturating_sub(done));
            done = done.saturating_add(u32::from(chunk));
            let leg_target = if done >= frames {
                target.clone()
            } else if let Some(from) = from {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "frame counts far below 2^24 lose nothing that shows in a pixel"
                )]
                let fraction = done as f32 / frames as f32;
                Target::screen(from.lerp(to, fraction))
            } else {
                target.clone()
            };
            self.emit(Step::Glide {
                target: leg_target,
                frames: chunk,
            });
        }
    }

    pub(super) fn moved(&mut self, frame: u32, position: Vec2) {
        let paused = self
            .run
            .last()
            .is_some_and(|(last, _)| frame.saturating_sub(*last) > self.options.idle_frames);
        if paused {
            self.flush(None);
        }
        self.run.push((frame, position));
    }

    /// The last glide ends at `end` when given, so a path ending on a button ends on its label.
    pub(super) fn flush(&mut self, end: Option<Target>) {
        let run = core::mem::take(&mut self.run);
        let Some(&(first_frame, first_position)) = run.first() else {
            return;
        };
        // The path starts a frame before the first sample; with no pointer yet the first sample is a jump.
        let mut path: Vec<(u32, Vec2)> = Vec::with_capacity(run.len() + 1);
        let toward_widget = end.as_ref().is_some_and(names_widget);
        let rest = if let Some(pointer) = self.pointer {
            path.push((first_frame.saturating_sub(1), pointer));
            run.as_slice()
        } else {
            self.wait_before(first_frame.saturating_sub(1), toward_widget);
            let stays = run
                .last()
                .is_some_and(|(_, last)| last.distance(first_position) < SAME_PLACE);
            let target = match &end {
                Some(end) if stays => end.clone(),
                _ => Target::screen(first_position),
            };
            self.emit(Step::MoveTo(target));
            self.pointer = Some(first_position);
            path.push((first_frame, first_position));
            run.get(1..).unwrap_or_default()
        };
        path.extend_from_slice(rest);
        let positions: Vec<Vec2> = path.iter().map(|(_, position)| *position).collect();
        let kept = simplify(&positions, self.options.path_tolerance);
        let last = kept.last().copied();
        let mut previous = path.first().map_or(first_frame, |(frame, _)| *frame);
        for index in kept.into_iter().skip(1) {
            let Some(&(frame, position)) = path.get(index) else {
                continue;
            };
            let target = match (&end, Some(index) == last) {
                (Some(end), true) => end.clone(),
                _ => Target::screen(position),
            };
            let there = self
                .pointer
                .is_some_and(|pointer| pointer.distance(position) < SAME_PLACE);
            if !there {
                self.wait_before(previous, toward_widget);
                let frames = frame.saturating_sub(previous).max(1);
                self.emit_glide(target, position, frames);
                self.pointer = Some(position);
            }
            previous = frame;
        }
    }

    pub(super) fn ensure_pointer(&mut self, frame: u32, position: Vec2, target: &Target) {
        let there = self
            .pointer
            .is_some_and(|pointer| pointer.distance(position) < SAME_PLACE);
        if !there {
            self.wait_before(frame.saturating_sub(1), names_widget(target));
            self.emit(Step::MoveTo(target.clone()));
            self.pointer = Some(position);
        }
    }

    pub(super) fn press(
        &mut self,
        events: &[RecordedEvent],
        at: usize,
        button: MouseButton,
    ) -> usize {
        let Some(RecordedEvent {
            frame,
            kind: RecordedKind::Button {
                position, target, ..
            },
        }) = events.get(at)
        else {
            return at + 1;
        };
        let (frame, position) = (*frame, *position);
        let lands_here = self
            .run
            .last()
            .is_some_and(|(_, last)| last.distance(position) < SAME_PLACE);
        self.flush(lands_here.then(|| target.clone()));
        self.ensure_pointer(frame, position, target);

        let release = events.iter().enumerate().skip(at + 1).find(|(_, event)| {
            matches!(
                &event.kind,
                RecordedKind::Button { button: other, state: ButtonState::Released, .. }
                    if *other == button
            )
        });
        let Some((release_at, release)) = release else {
            self.wait_until(frame);
            self.emit(Step::Press(button));
            return at + 1;
        };
        let RecordedKind::Button {
            position: release_position,
            target: release_target,
            ..
        } = &release.kind
        else {
            return at + 1;
        };
        let between = events.get(at + 1..release_at).unwrap_or_default();
        let moves: Vec<(u32, Vec2)> = between
            .iter()
            .filter_map(|event| match event.kind {
                RecordedKind::Moved(position) => Some((event.frame, position)),
                _ => None,
            })
            .collect();
        if moves.len() != between.len() {
            // Something else happened while the button was down: keep the press and play the rest in order.
            self.wait_until(frame);
            self.emit(Step::Press(button));
            return at + 1;
        }
        let held = release.frame.saturating_sub(frame);
        let mut path = vec![position];
        path.extend(moves.iter().map(|(_, position)| *position));
        path.push(*release_position);
        let travelled = path
            .iter()
            .map(|point| point.distance(position))
            .fold(0.0, f32::max);
        if travelled <= self.options.drag_distance {
            self.wait_until(frame);
            if held <= self.options.hold_frames {
                self.emit(Step::Click(button));
            } else {
                self.emit(Step::Press(button));
                self.wait_until(release.frame);
                self.emit(Step::Release(button));
            }
        } else if button == MouseButton::Left
            && simplify(&path, self.options.path_tolerance).len() <= 2
        {
            self.wait_until(frame);
            // A shorter gesture would play longer as a `Drag` than recorded, so it is spelled out.
            if held < Step::DRAG_OVERHEAD {
                self.emit(Step::Press(button));
                self.emit_glide(release_target.clone(), *release_position, 1);
                self.emit(Step::Release(button));
            } else {
                // `held` starts at the press, one frame into the `Drag`, which moves there first.
                let frames = held - (Step::DRAG_OVERHEAD - 1);
                self.emit_drag(
                    button,
                    (target, position),
                    (release_target, *release_position),
                    frames,
                );
            }
            self.pointer = Some(*release_position);
        } else {
            self.wait_until(frame);
            self.emit(Step::Press(button));
            self.run.extend(moves);
            if self
                .run
                .last()
                .is_none_or(|(_, last)| last.distance(*release_position) >= SAME_PLACE)
            {
                self.run.push((release.frame, *release_position));
            }
            self.flush(Some(release_target.clone()));
            self.wait_until(release.frame);
            self.emit(Step::Release(button));
        }
        release_at + 1
    }

    pub(super) fn release(
        &mut self,
        frame: u32,
        button: MouseButton,
        position: Vec2,
        target: &Target,
    ) {
        let lands_here = self
            .run
            .last()
            .is_some_and(|(_, last)| last.distance(position) < SAME_PLACE);
        self.flush(lands_here.then(|| target.clone()));
        self.wait_until(frame);
        self.emit(Step::Release(button));
    }

    pub(super) fn wheel(&mut self, frame: u32, position: Vec2, x: f32, y: f32) {
        self.flush(None);
        self.ensure_pointer(frame, position, &Target::screen(position));
        self.wait_until(frame);
        self.emit(Step::Wheel { x, y });
    }
}

/// A locator, not a position nor one of the app's own targets.
const fn names_widget(target: &Target) -> bool {
    match target {
        Target::Text(_)
        | Target::TextLike(_)
        | Target::Component(_)
        | Target::Name(_)
        | Target::Role { .. }
        | Target::Within(..)
        | Target::Nth(..) => true,
        Target::Screen(_) | Target::World(_) | Target::App(_) => false,
    }
}
