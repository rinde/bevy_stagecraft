//! Turning a log of real input into readable steps.

mod keys;
mod pointer;
mod simplify;
mod touch;

use bevy::{
    input::{ButtonState, keyboard::KeyCode, mouse::MouseButton, touch::TouchPhase},
    math::Vec2,
};

use self::keys::fold_chords;
use crate::{check::Check, scenario::Step, targets::Target};

#[derive(Debug, Clone, PartialEq)]
pub enum RecordedKind {
    Moved(Vec2),
    Button {
        button: MouseButton,
        state: ButtonState,
        position: Vec2,
        target: Target,
    },
    Wheel {
        x: f32,
        y: f32,
        position: Vec2,
    },
    Key {
        key: KeyCode,
        state: ButtonState,
        /// Lets keys typed one after another read as one `Type` step whatever the keyboard layout.
        text: Option<String>,
    },
    Touch {
        /// Numbered from 0 by the lowest free number, not the system's touch id.
        finger: u8,
        phase: TouchPhase,
        position: Vec2,
        target: Target,
    },
    /// The primary window's new size, in logical pixels.
    Resized {
        width: u32,
        height: u32,
    },
    /// The checks it suggests go here, before anything else in the same frame.
    Checkpoint,
    Check(Check),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordedEvent {
    pub frame: u32,
    pub kind: RecordedKind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepOptions {
    /// Ramer-Douglas-Peucker tolerance, in logical pixels.
    pub path_tolerance: f32,
    pub drag_distance: f32,
    pub hold_frames: u32,
    pub idle_frames: u32,
    pub idle_wait: u16,
    /// Playback waits for a widget to be actionable by itself, so idle time before one is cut more.
    pub widget_idle_frames: u32,
    pub widget_idle_wait: u16,
    /// Left at the end so the last input has taken effect before the checks look.
    pub settle_frames: u32,
}

impl Default for StepOptions {
    fn default() -> Self {
        Self {
            path_tolerance: 3.0,
            drag_distance: 4.0,
            hold_frames: 20,
            idle_frames: 90,
            idle_wait: 30,
            widget_idle_frames: 60,
            widget_idle_wait: 10,
            settle_frames: 10,
        }
    }
}

const SAME_PLACE: f32 = 0.5;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LoggedSteps {
    pub steps: Vec<Step>,
    /// How many of `steps` come before each checkpoint: its checks go between `steps[at - 1]` and `steps[at]`.
    pub checkpoints: Vec<usize>,
}

/// `end` is the frame the session stopped in. Checkpoints are left out; [`read_log`] says where they fall.
#[must_use]
pub fn steps_from_events(events: &[RecordedEvent], end: u32, options: &StepOptions) -> Vec<Step> {
    read_log(events, end, options).steps
}

/// A checkpoint ends the run of moves and brings the script's clock up to its frame, so its
/// checks see what the person saw.
#[must_use]
pub fn read_log(events: &[RecordedEvent], end: u32, options: &StepOptions) -> LoggedSteps {
    let last = events.last().map_or(0, |event| event.frame);
    let mut out = Emitter::new(*options, end.max(last));
    let mut events = events.to_vec();
    let mut next = 0;
    while let Some(event) = events.get(next) {
        next += 1;
        match &event.kind {
            RecordedKind::Moved(position) => out.moved(event.frame, *position),
            RecordedKind::Button {
                button,
                state: ButtonState::Pressed,
                ..
            } => next = out.press(&events, next - 1, *button),
            RecordedKind::Button {
                button,
                state: ButtonState::Released,
                position,
                target,
            } => out.release(event.frame, *button, *position, target),
            RecordedKind::Wheel { x, y, position } => {
                // One turn of the wheel often arrives as several messages.
                let (mut x, mut y) = (*x, *y);
                while let Some(RecordedEvent {
                    frame,
                    kind:
                        RecordedKind::Wheel {
                            x: more_x,
                            y: more_y,
                            ..
                        },
                }) = events.get(next)
                {
                    if *frame != event.frame {
                        break;
                    }
                    x += more_x;
                    y += more_y;
                    next += 1;
                }
                out.wheel(event.frame, *position, x, y);
            }
            RecordedKind::Key { key, state, .. } => {
                next = out.key(&events, next - 1, *key, *state);
                out.leave_out_typed(&mut events);
            }
            RecordedKind::Touch { .. } => next = out.touch(&events, next - 1),
            RecordedKind::Resized { .. } => next = out.resize(&events, next - 1),
            RecordedKind::Checkpoint => out.checkpoint(event.frame),
            RecordedKind::Check(check) => out.check(event.frame, check),
        }
    }
    out.flush(None);
    out.wait_until(end.max(last.saturating_add(options.settle_frames)));
    let (steps, checkpoints) = fold_chords(out.steps, &out.checkpoints);
    LoggedSteps { steps, checkpoints }
}

struct Emitter {
    options: StepOptions,
    steps: Vec<Step>,
    clock: u32,
    /// Frames of idle time cut, so recorded frames map to the script's.
    cut: u32,
    pointer: Option<Vec2>,
    run: Vec<(u32, Vec2)>,
    checkpoints: Vec<usize>,
    /// Each physical key is kept, so releasing one Control while the other is down leaves Control held.
    held: Vec<KeyCode>,
    /// The frame the log ends in: a key that never comes up is down until then.
    end: u32,
    /// Releases of typed letters that come after their `Type` step.
    typed_releases: Vec<usize>,
}

impl Emitter {
    const fn new(options: StepOptions, end: u32) -> Self {
        Self {
            options,
            steps: Vec::new(),
            clock: 0,
            cut: 0,
            pointer: None,
            run: Vec::new(),
            checkpoints: Vec::new(),
            held: Vec::new(),
            end,
            typed_releases: Vec::new(),
        }
    }

    fn checkpoint(&mut self, frame: u32) {
        self.flush(None);
        self.wait_until(frame);
        self.checkpoints.push(self.steps.len());
    }

    fn check(&mut self, frame: u32, check: &Check) {
        self.flush(None);
        self.wait_until(frame);
        self.emit(Step::Check(check.clone()));
    }

    /// Sizes that follow each other with nothing but moves between are one drag of the window's
    /// edge: one `Resize` to where it ended, then the last of those moves.
    fn resize(&mut self, events: &[RecordedEvent], at: usize) -> usize {
        let Some(&RecordedEvent {
            mut frame,
            kind:
                RecordedKind::Resized {
                    mut width,
                    mut height,
                },
        }) = events.get(at)
        else {
            return at + 1;
        };
        let mut end = at;
        let mut latest = None;
        let mut moved = None;
        for (index, event) in events.iter().enumerate().skip(at + 1) {
            match event.kind {
                RecordedKind::Moved(position) => latest = Some(position),
                RecordedKind::Resized {
                    width: next_width,
                    height: next_height,
                } if event.frame.saturating_sub(frame) <= self.options.idle_frames => {
                    (frame, width, height) = (event.frame, next_width, next_height);
                    end = index;
                    moved = latest;
                }
                _ => break,
            }
        }
        self.flush(None);
        self.wait_until(frame);
        self.emit(Step::resize(width, height));
        if let Some(position) = moved {
            self.moved(frame, position);
        }
        end + 1
    }

    fn emit(&mut self, step: Step) {
        self.clock = self.clock.saturating_add(step.frames());
        self.steps.push(step);
    }

    fn wait_until(&mut self, recorded: u32) {
        self.wait_before(recorded, false);
    }

    /// Cuts more when `toward_widget`, since playback waits for the widget to be actionable.
    fn wait_before(&mut self, recorded: u32, toward_widget: bool) {
        let wanted = recorded.saturating_sub(self.cut);
        let gap = wanted.saturating_sub(self.clock);
        if gap == 0 {
            return;
        }
        let (idle_frames, idle_wait) = if toward_widget {
            (
                self.options
                    .widget_idle_frames
                    .min(self.options.idle_frames),
                self.options.widget_idle_wait.min(self.options.idle_wait),
            )
        } else {
            (self.options.idle_frames, self.options.idle_wait)
        };
        let gap = if gap > idle_frames {
            let kept = u32::from(idle_wait);
            self.cut = self.cut.saturating_add(gap.saturating_sub(kept));
            kept
        } else {
            gap
        };
        self.emit_wait(gap);
    }

    /// A `Wait` holds at most `u16::MAX` frames, so a longer pause is several.
    fn emit_wait(&mut self, frames: u32) {
        let mut left = frames;
        while left > 0 {
            let chunk = frames_u16(left);
            self.emit(Step::Wait(chunk));
            left = left.saturating_sub(u32::from(chunk));
        }
    }
}

/// Callers split longer durations into several steps rather than lose frames.
fn frames_u16(frames: u32) -> u16 {
    u16::try_from(frames).unwrap_or(u16::MAX)
}
