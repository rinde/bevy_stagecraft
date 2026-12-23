//! Reads fingers: taps, touch drags and the gestures spelled out move by move.

use bevy::{input::touch::TouchPhase, math::Vec2};

use super::{Emitter, RecordedEvent, RecordedKind, SAME_PLACE, simplify::simplify};
use crate::{scenario::Step, targets::Target};

impl Emitter {
    /// Touch never moves the script's mouse pointer.
    pub(super) fn touch(&mut self, events: &[RecordedEvent], at: usize) -> usize {
        let Some(RecordedEvent {
            frame,
            kind:
                RecordedKind::Touch {
                    finger,
                    phase,
                    position,
                    target,
                },
        }) = events.get(at)
        else {
            return at + 1;
        };
        let (frame, finger) = (*frame, *finger);
        self.flush(None);
        match phase {
            TouchPhase::Started => return self.finger_down(events, at, finger, *position, target),
            TouchPhase::Moved => {
                self.wait_until(frame);
                self.emit(Step::touch_move_with(Target::screen(*position), finger));
            }
            TouchPhase::Ended => {
                self.wait_until(frame);
                self.emit(Step::touch_up_with(finger));
            }
            TouchPhase::Canceled => {
                self.wait_until(frame);
                self.emit(Step::touch_cancel_with(finger));
            }
        }
        at + 1
    }

    /// When nothing but its own moves happens before it ends, the whole gesture is read at once.
    fn finger_down(
        &mut self,
        events: &[RecordedEvent],
        at: usize,
        finger: u8,
        position: Vec2,
        target: &Target,
    ) -> usize {
        let Some(down) = events.get(at) else {
            return at + 1;
        };
        let frame = down.frame;
        let ends = events.iter().enumerate().skip(at + 1).find(|(_, event)| {
            matches!(
                &event.kind,
                RecordedKind::Touch {
                    finger: other,
                    phase: TouchPhase::Ended | TouchPhase::Canceled,
                    ..
                } if *other == finger
            )
        });
        let gesture = ends.and_then(|(end_at, end)| {
            let RecordedKind::Touch {
                phase,
                position: end_position,
                target: end_target,
                ..
            } = &end.kind
            else {
                return None;
            };
            let between = events.get(at + 1..end_at).unwrap_or_default();
            let moves: Option<Vec<(u32, Vec2)>> = between
                .iter()
                .map(|event| match &event.kind {
                    RecordedKind::Touch {
                        finger: other,
                        phase: TouchPhase::Moved,
                        position,
                        ..
                    } if *other == finger => Some((event.frame, *position)),
                    _ => None,
                })
                .collect();
            Some(Gesture {
                end_at,
                end_frame: end.frame,
                phase: *phase,
                end_position: *end_position,
                end_target,
                moves: moves?,
            })
        });
        let Some(gesture) = gesture else {
            self.wait_until(frame);
            self.emit(Step::touch_down_with(target.clone(), finger));
            return at + 1;
        };
        self.wait_until(frame);
        let held = gesture.end_frame.saturating_sub(frame);
        let mut path = vec![position];
        path.extend(gesture.moves.iter().map(|(_, moved)| *moved));
        path.push(gesture.end_position);
        let travelled = path
            .iter()
            .map(|point| point.distance(position))
            .fold(0.0, f32::max);
        let lifted = gesture.phase == TouchPhase::Ended;
        if finger == 0 && lifted && travelled <= self.options.drag_distance {
            if held <= self.options.hold_frames {
                self.emit(Step::touch_tap(target.clone()));
            } else {
                self.emit(Step::touch_down(target.clone()));
                self.wait_until(gesture.end_frame);
                self.emit(Step::touch_up());
            }
        } else if finger == 0
            && lifted
            && simplify(&path, self.options.path_tolerance).len() <= 2
            // `held` excludes the `Started` frame, so it is one less than the overhead over the moves.
            && let Ok(frames) = u16::try_from(held.saturating_sub(Step::TOUCH_DRAG_OVERHEAD - 1))
            // A `TouchDrag` moves for at least a frame, so a shorter gesture is spelled out.
            && frames > 0
        {
            self.emit(Step::touch_drag(
                target.clone(),
                gesture.end_target.clone(),
                frames,
            ));
        } else {
            self.emit(Step::touch_down_with(target.clone(), finger));
            self.touch_path(finger, &gesture, &path, frame);
        }
        gesture.end_at + 1
    }

    fn touch_path(&mut self, finger: u8, gesture: &Gesture<'_>, path: &[Vec2], start: u32) {
        let mut frames = vec![start];
        frames.extend(gesture.moves.iter().map(|(frame, _)| *frame));
        frames.push(gesture.end_frame);
        let kept = simplify(path, self.options.path_tolerance);
        let mut there = path.first().copied();
        for index in kept.into_iter().skip(1) {
            let (Some(&frame), Some(&position)) = (frames.get(index), path.get(index)) else {
                continue;
            };
            if there.is_some_and(|there| there.distance(position) < SAME_PLACE) {
                continue;
            }
            self.wait_until(frame);
            self.emit(Step::touch_move_with(Target::screen(position), finger));
            there = Some(position);
        }
        self.wait_until(gesture.end_frame);
        let end = if gesture.phase == TouchPhase::Ended {
            Step::touch_up_with(finger)
        } else {
            Step::touch_cancel_with(finger)
        };
        self.emit(end);
    }
}

struct Gesture<'a> {
    end_at: usize,
    end_frame: u32,
    phase: TouchPhase,
    end_position: Vec2,
    end_target: &'a Target,
    moves: Vec<(u32, Vec2)>,
}
