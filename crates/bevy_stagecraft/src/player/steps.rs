//! Plays the steps of a run: expands each into frames of input, waits on targets and checks,
//! and ends with the expectations.

use bevy::{
    ecs::{entity::Entity, world::World},
    input::{
        ButtonState,
        keyboard::KeyCode,
        mouse::{MouseButton, MouseScrollUnit},
        touch::TouchPhase,
    },
    math::Vec2,
    text::{EditableText, EditableTextFilter, TextEdit, TextReadWriteMode},
    ui_widgets::TextInput,
};

use super::{
    Aim, CheckKind, Op, Outcome, PictureFrame, Running, ScenarioReport, Typing, pressed::Pressed,
};
use crate::{
    check::{
        Check, Measure, has_focus,
        screenshot::{self, Pictures, Readiness},
    },
    input::{SyntheticEvent, SyntheticInput, character_events},
    report::{fail_step, record_check, record_expects},
    scenario::Step,
    targets::{
        Action, Detail, NotActionable, ResolvedTarget, Target, actionable, pressable, resolve,
    },
    trace::{ScenarioTrace, TargetTrace, TraceCaptured, TraceCheck},
    window_change::WindowChange,
    wording::target_words,
};

impl Running {
    /// Returns whether the frame is over, which it is while the check waits for its picture or a `Within`.
    pub(super) fn play_check(
        &mut self,
        world: &mut World,
        report: &mut ScenarioReport,
        trace: &mut Option<ScenarioTrace>,
        step: usize,
        check: Check,
        waited: u32,
    ) -> bool {
        let name = check.words(&self.descriptions);
        let polled = self.poll_checks(world, report, &[&check], waited);
        let result = match polled.map(|outcomes| outcomes.into_iter().flatten().next()) {
            None => {
                // A picture on its way is not waiting for the check to hold.
                self.ops.push_front(Op::Check {
                    step,
                    check,
                    waited,
                });
                return true;
            }
            Some(None) => {
                self.ops.push_front(Op::Check {
                    step,
                    check,
                    waited: waited + 1,
                });
                return true;
            }
            Some(Some(result)) => result,
        };
        record_step_check(trace, report, step, &name, result);
        false
    }
}

fn record_step_check(
    trace: &mut Option<ScenarioTrace>,
    report: &mut ScenarioReport,
    step: usize,
    name: &str,
    outcome: Outcome,
) {
    if let Some(trace) = trace.as_mut() {
        trace.add_check(
            step,
            TraceCheck {
                name: name.to_owned(),
                outcome: outcome.clone(),
            },
        );
    }
    record_check(report, name, CheckKind::Step, outcome.clone());
    if let Outcome::Fail(message) = outcome {
        fail_step(report, step, message);
    }
}

pub(super) fn move_targets(trace: &mut Option<ScenarioTrace>, run: &mut Running) {
    let Some(trace) = trace.as_mut() else {
        return;
    };
    for (step, found) in run.resolved.drain(..) {
        trace.add_target(step, found);
    }
    for (step, captured) in run.captured.drain(..) {
        trace.add_captured(step, captured);
    }
}

impl Running {
    fn reach_traced(
        &mut self,
        world: &World,
        step: usize,
        target: &Target,
        action: Action,
        forced: bool,
    ) -> Result<ResolvedTarget, NotActionable> {
        let result = reach(world, target, action, forced, self.detail);
        if self.tracing {
            self.trace_target(step, target, result.as_ref().copied());
        }
        result
    }

    pub(super) fn trace_target(
        &mut self,
        step: usize,
        target: &Target,
        result: Result<ResolvedTarget, &NotActionable>,
    ) {
        let found = match result {
            Ok(to) => Ok(format!(
                "at ({:.0}, {:.0}){}",
                to.position.x,
                to.position.y,
                if to.widget.is_some() {
                    ", a widget"
                } else {
                    ""
                }
            )),
            Err(NotActionable::Yet(message) | NotActionable::Never(message)) => {
                Err(message.clone())
            }
        };
        self.resolved.push((
            step,
            TargetTrace {
                target: target.clone(),
                found,
            },
        ));
    }

    pub(super) fn abort(&mut self, report: &mut ScenarioReport, step: usize, message: String) {
        fail_step(report, step, message);
        self.ops.clear();
        self.next_step = self.plan.len();
        self.aborted = true;
        // A failure ends the run, so it is not held.
        self.hold_before = None;
        self.picture_frame = PictureFrame::NotPlaying;
    }

    pub(super) fn abort_on_error(
        &mut self,
        report: &mut ScenarioReport,
        step: usize,
        result: Result<(), String>,
    ) {
        if let Err(message) = result {
            self.abort(report, step, message);
        }
    }

    pub(super) fn apply(
        &mut self,
        world: &mut World,
        report: &mut ScenarioReport,
        pressed: &mut Pressed,
        step: usize,
        events: Vec<SyntheticEvent>,
    ) {
        let Some(mut input) = world.get_resource_mut::<SyntheticInput>() else {
            self.abort(
                report,
                step,
                "there is no SyntheticInput; add SyntheticInputPlugin".into(),
            );
            return;
        };
        for event in events {
            match event {
                SyntheticEvent::MoveCursor(position) => self.cursor = position,
                SyntheticEvent::Touch {
                    finger,
                    phase: TouchPhase::Started | TouchPhase::Moved,
                    position,
                } => {
                    if let Ok(finger) = u8::try_from(finger) {
                        self.touches.insert(finger, position);
                    }
                }
                SyntheticEvent::Touch { finger, .. } => {
                    if let Ok(finger) = u8::try_from(finger) {
                        self.touches.remove(&finger);
                    }
                }
                _ => {}
            }
            pressed.record(&event);
            input.push(event);
        }
    }

    pub(super) fn play_character(
        &mut self,
        world: &mut World,
        report: &mut ScenarioReport,
        pressed: &mut Pressed,
        step: usize,
        character: char,
    ) {
        let shift_held = world
            .get_resource::<SyntheticInput>()
            .is_some_and(SyntheticInput::holds_shift_left);
        let events = character_events(character, shift_held);
        self.apply(world, report, pressed, step, events);
    }

    pub(super) fn expand(&mut self, world: &mut World, report: &mut ScenarioReport, index: usize) {
        let Some(step) = self.plan.get(index).cloned() else {
            return;
        };
        if let Some(record) = report.steps.get_mut(index) {
            record.outcome = Outcome::Pass;
            record.frame = report.frames;
        }
        self.chords.forget_released(world);
        if let Some(frames) = self.chords.frames(&step) {
            for events in frames {
                self.frame(index, events);
            }
            return;
        }
        let (step, timeout, forced) = unwrapped(step, self.scenario.action_timeout_frames());
        match step {
            Step::ScrollIntoView(_) => {
                self.expand_scroll(world, report, index, step, timeout, forced);
            }
            Step::MoveTo(_)
            | Step::Glide { .. }
            | Step::Drag { .. }
            | Step::TouchDown { .. }
            | Step::TouchMove { .. }
            | Step::TouchTap(_)
            | Step::LongPress { .. }
            | Step::TouchDrag { .. }
            | Step::Click(_)
            | Step::DoubleClick(_)
            | Step::Press(_)
            | Step::Type { into: Some(_), .. }
            | Step::Fill { .. } => {
                self.expand_pointer(world, report, index, step, timeout, forced);
            }
            Step::TouchUp { finger } => self.lift(report, index, finger, TouchPhase::Ended),
            Step::TouchCancel { finger } => self.lift(report, index, finger, TouchPhase::Canceled),
            Step::Release(button) => self.frame(
                index,
                vec![SyntheticEvent::Button(button, ButtonState::Released)],
            ),
            Step::Wheel { x, y } => self.frame(
                index,
                vec![SyntheticEvent::Wheel {
                    unit: MouseScrollUnit::Pixel,
                    x,
                    y,
                }],
            ),
            Step::MoveBurst(positions) => {
                // Positions name no widget, so a press right after checks none.
                self.aim = None;
                let events = positions
                    .iter()
                    .map(|position| SyntheticEvent::MoveCursor(*position))
                    .collect();
                self.frame(index, events);
            }
            Step::Type { text, into: None } => self.type_frames(index, &text),
            Step::Wait(frames) => {
                for _ in 0..frames {
                    self.frame(index, Vec::new());
                }
            }
            Step::Key { .. }
            | Step::KeyUp { .. }
            | Step::Tap { .. }
            | Step::Timeout(..)
            | Step::Force(_)
            | Step::Group { .. } => {
                self.abort(report, index, format!("{step:?} cannot be played wrapped"));
            }
            Step::Check(check) => self.ops.push_back(Op::Check {
                step: index,
                check,
                waited: 0,
            }),
            Step::Capture { name, value } => self.capture(world, report, index, name, &value),
            Step::Caption(text) => self.ops.push_back(Op::Caption(text)),
            Step::App(action) => self.ops.push_back(Op::App {
                step: index,
                action,
            }),
            Step::Resize { width, height } => self.ops.push_back(Op::Window {
                step: index,
                change: WindowChange::Resize { width, height },
            }),
            Step::Rescale(scale_factor) => self.ops.push_back(Op::Window {
                step: index,
                change: WindowChange::Rescale(scale_factor),
            }),
        }
    }

    fn expand_pointer(
        &mut self,
        world: &World,
        report: &mut ScenarioReport,
        index: usize,
        step: Step,
        timeout: u16,
        forced: bool,
    ) {
        if !forced {
            self.ops.push_back(Op::Act {
                step: index,
                action: step,
                timeout,
                waited: 0,
            });
        } else if let Err(NotActionable::Yet(message) | NotActionable::Never(message)) =
            self.act(world, index, &step, true)
        {
            self.abort(report, index, message);
        }
    }

    fn capture(
        &mut self,
        world: &World,
        report: &mut ScenarioReport,
        index: usize,
        name: String,
        value: &Measure,
    ) {
        match value.read(world) {
            Ok(read) => {
                if self.tracing {
                    self.captured.push((
                        index,
                        TraceCaptured {
                            name: name.clone(),
                            measured: value.words(&self.descriptions),
                            value: read.ron().to_owned(),
                            type_name: read.type_name().to_owned(),
                        },
                    ));
                }
                self.captures.insert(name, read);
            }
            Err(message) => self.abort(
                report,
                index,
                format!(
                    "cannot capture {name:?} ({}): {message}",
                    value.words(&self.descriptions)
                ),
            ),
        }
    }

    /// A trace keeps every miss; otherwise only the one that ends the wait is shown.
    pub(super) fn attempt(
        &mut self,
        world: &mut World,
        index: usize,
        step: &Step,
        may_wait: bool,
    ) -> Result<(), NotActionable> {
        if may_wait && !self.tracing {
            self.detail = Detail::Omitted;
        }
        let result = if let Step::ScrollIntoView(target) = step {
            self.scroll_into_view(world, index, target, false)
        } else {
            self.act(world, index, step, false)
        };
        self.detail = Detail::Full;
        result
    }

    /// A `forced` step skips the checks and the hover check after it.
    fn act(
        &mut self,
        world: &World,
        index: usize,
        step: &Step,
        forced: bool,
    ) -> Result<(), NotActionable> {
        match step {
            Step::MoveTo(target) => {
                let to = self.reach_traced(world, index, target, Action::Point, forced)?;
                let label = target_words(world, target);
                self.move_ops(index, core::iter::once(to.position), to, &label, !forced);
                self.aim_at(to, label, forced);
            }
            Step::Glide { target, frames } => {
                let to = self.reach_traced(world, index, target, Action::Point, forced)?;
                let label = target_words(world, target);
                self.glide_ops(index, to, *frames, &label, !forced);
                self.aim_at(to, label, forced);
            }
            Step::Drag { from, to, frames } => {
                // Check both ends on the same frame, before anything moves.
                let start = self.reach_traced(world, index, from, Action::Press, forced)?;
                let end = self.reach_traced(world, index, to, Action::Point, forced)?;
                self.move_ops(
                    index,
                    core::iter::once(start.position),
                    start,
                    &target_words(world, from),
                    !forced,
                );
                self.frame(
                    index,
                    vec![SyntheticEvent::Button(
                        MouseButton::Left,
                        ButtonState::Pressed,
                    )],
                );
                self.cursor = start.position;
                self.glide_ops(index, end, *frames, &target_words(world, to), !forced);
                self.frame(
                    index,
                    vec![SyntheticEvent::Button(
                        MouseButton::Left,
                        ButtonState::Released,
                    )],
                );
                self.aim = None;
            }
            Step::TouchDown { .. }
            | Step::TouchMove { .. }
            | Step::TouchTap(_)
            | Step::LongPress { .. }
            | Step::TouchDrag { .. } => self.act_touch(world, index, step, forced)?,
            Step::Click(button) | Step::DoubleClick(button) | Step::Press(button) => {
                if !forced && let Some(aim) = &self.aim {
                    pressable(world, aim.widget, self.cursor, &aim.label)?;
                }
                self.aim = None;
                let mut events = vec![SyntheticEvent::Button(*button, ButtonState::Pressed)];
                if !matches!(step, Step::Press(_)) {
                    events.push(SyntheticEvent::Button(*button, ButtonState::Released));
                }
                if matches!(step, Step::DoubleClick(_)) {
                    self.frame(index, events.clone());
                }
                self.frame(index, events);
            }
            Step::Type {
                text,
                into: Some(target),
            } => {
                let to = self.reach_traced(world, index, target, Action::Press, forced)?;
                // An app's own widget may read the keys itself, so only a text field is checked.
                let typing = match text_field(world, target) {
                    Ok(field) if !text.is_empty() => {
                        Some(typing(world, index, field, target, forced)?)
                    }
                    _ => None,
                };
                self.click_ops(index, to, &target_words(world, target), forced);
                if let Some(typing) = typing {
                    self.ops.push_back(Op::CheckTypable(typing));
                }
                self.type_frames(index, text);
            }
            Step::Fill { text, into } => {
                let to = self.reach_traced(world, index, into, Action::Press, forced)?;
                let field = text_field(world, into)?;
                let filling = Typing {
                    select_all: true,
                    ..typing(world, index, field, into, forced)?
                };
                self.click_ops(index, to, &target_words(world, into), forced);
                self.ops.push_back(Op::CheckTypable(filling.clone()));
                if text.is_empty() {
                    self.frame(index, backspace());
                } else {
                    self.type_frames(index, text);
                }
                self.ops.push_back(Op::CheckFilled(filling, text.clone()));
            }
            _ => {}
        }
        Ok(())
    }

    fn click_ops(&mut self, step: usize, to: ResolvedTarget, label: &str, forced: bool) {
        // Click on the frame after the move so a text field is focused before the first character.
        self.move_ops(step, core::iter::once(to.position), to, label, !forced);
        self.aim = None;
        self.frame(
            step,
            vec![
                SyntheticEvent::Button(MouseButton::Left, ButtonState::Pressed),
                SyntheticEvent::Button(MouseButton::Left, ButtonState::Released),
            ],
        );
    }

    /// Aborts unless the click left the field able to take what is typed. Selecting takes no
    /// frame: the edit is applied together with the input of the next one.
    pub(super) fn check_typable(
        &mut self,
        world: &mut World,
        report: &mut ScenarioReport,
        typing: &Typing,
    ) {
        let Typing {
            step,
            field,
            label,
            forced,
            select_all,
        } = typing;
        if world.get::<EditableText>(*field).is_none() {
            self.abort(
                report,
                *step,
                "the text field is gone: it was despawned after the click".into(),
            );
        } else if let Err(message) = has_focus(world, *field, label) {
            self.abort(report, *step, message);
        } else if !forced && read_write_mode(world, *field) != TextReadWriteMode::Editable {
            self.abort(report, *step, not_editable(label));
        } else if *select_all && let Some(mut text) = world.get_mut::<EditableText>(*field) {
            text.queue_edit(TextEdit::SelectAll);
        }
    }

    /// Only for a field that can drop what is typed: an app may reformat any other's text.
    pub(super) fn check_filled(
        &mut self,
        world: &World,
        report: &mut ScenarioReport,
        filling: &Typing,
        text: &str,
    ) {
        let Typing {
            step, field, label, ..
        } = filling;
        let Some(editable) = world.get::<EditableText>(*field) else {
            return;
        };
        let may_drop = editable.max_characters.is_some()
            || world.get::<EditableTextFilter>(*field).is_some()
            || world.get::<TextInput>(*field).is_none();
        let held = editable.value().to_string();
        if may_drop && held != text {
            self.abort(
                report,
                *step,
                format!("{label} holds {held:?}, not {text:?}: it did not take what was typed"),
            );
        }
    }

    /// The finger is checked first so a script mistake fails at once.
    fn act_touch(
        &mut self,
        world: &World,
        index: usize,
        step: &Step,
        forced: bool,
    ) -> Result<(), NotActionable> {
        match step {
            Step::TouchDown { at, finger } => {
                self.finger_ready(*finger, false)?;
                let to = self.reach_traced(world, index, at, Action::Press, forced)?;
                self.frame(
                    index,
                    vec![touch_event(*finger, TouchPhase::Started, to.position)],
                );
            }
            Step::TouchMove { to, finger } => {
                self.finger_ready(*finger, true)?;
                let to = self.reach_traced(world, index, to, Action::Point, forced)?;
                self.frame(
                    index,
                    vec![touch_event(*finger, TouchPhase::Moved, to.position)],
                );
            }
            Step::TouchTap(target) => self.hold_touch(world, index, target, 1, forced)?,
            Step::LongPress { target, frames } => {
                self.hold_touch(world, index, target, *frames, forced)?;
            }
            Step::TouchDrag { from, to, frames } => {
                self.finger_ready(0, false)?;
                let start = self.reach_traced(world, index, from, Action::Press, forced)?;
                let end = self.reach_traced(world, index, to, Action::Point, forced)?;
                self.frame(
                    index,
                    vec![touch_event(0, TouchPhase::Started, start.position)],
                );
                let frames = (*frames).max(1);
                for frame in 1..=frames {
                    let position = start
                        .position
                        .lerp(end.position, ease(f32::from(frame) / f32::from(frames)));
                    self.frame(index, vec![touch_event(0, TouchPhase::Moved, position)]);
                }
                self.frame(index, vec![touch_event(0, TouchPhase::Ended, end.position)]);
            }
            _ => {}
        }
        Ok(())
    }

    /// Lifts at least a frame later: Bevy clicks only an entity the pointer hovered the frame before.
    fn hold_touch(
        &mut self,
        world: &World,
        index: usize,
        target: &Target,
        frames: u16,
        forced: bool,
    ) -> Result<(), NotActionable> {
        self.finger_ready(0, false)?;
        let at = self.reach_traced(world, index, target, Action::Press, forced)?;
        self.frame(
            index,
            vec![touch_event(0, TouchPhase::Started, at.position)],
        );
        for _ in 1..frames {
            self.frame(index, Vec::new());
        }
        self.frame(index, vec![touch_event(0, TouchPhase::Ended, at.position)]);
        Ok(())
    }

    fn finger_ready(&self, finger: u8, must_be_down: bool) -> Result<(), NotActionable> {
        match (self.touches.contains_key(&finger), must_be_down) {
            (true, false) => Err(NotActionable::Never(format!(
                "finger {finger} is already down"
            ))),
            (false, true) => Err(NotActionable::Never(finger_not_down(finger))),
            _ => Ok(()),
        }
    }

    fn lift(&mut self, report: &mut ScenarioReport, index: usize, finger: u8, phase: TouchPhase) {
        match self.touches.get(&finger).copied() {
            Some(position) => self.frame(index, vec![touch_event(finger, phase, position)]),
            None => self.abort(report, index, finger_not_down(finger)),
        }
    }

    fn type_frames(&mut self, step: usize, text: &str) {
        self.ops
            .extend(text.chars().map(|character| Op::Character(step, character)));
    }

    fn aim_at(&mut self, to: ResolvedTarget, label: String, forced: bool) {
        self.aim = to
            .widget
            .filter(|_| !forced)
            .map(|widget| Aim { widget, label });
    }

    pub(super) fn frame(&mut self, step: usize, events: Vec<SyntheticEvent>) {
        self.ops.push_back(Op::Frame(step, events));
    }

    fn move_ops(
        &mut self,
        step: usize,
        positions: impl IntoIterator<Item = Vec2>,
        to: ResolvedTarget,
        label: &str,
        confirm: bool,
    ) {
        for position in positions {
            self.frame(step, vec![SyntheticEvent::MoveCursor(position)]);
        }
        if let Some(widget) = to.widget.filter(|_| confirm) {
            self.ops.push_back(Op::CheckHover {
                step,
                widget,
                label: label.to_owned(),
            });
        }
    }

    fn glide_ops(
        &mut self,
        step: usize,
        to: ResolvedTarget,
        frames: u16,
        label: &str,
        confirm: bool,
    ) {
        let frames = frames.max(1);
        let from = self.cursor;
        let positions: Vec<Vec2> = (1..=frames)
            .map(|frame| from.lerp(to.position, ease(f32::from(frame) / f32::from(frames))))
            .collect();
        self.move_ops(step, positions, to, label, confirm);
    }

    /// Returns whether it finished; otherwise a frame passes and it runs again.
    pub(super) fn finish(&mut self, world: &mut World, report: &mut ScenarioReport) -> bool {
        let expects = self.scenario.expects();
        let waited = self.expect_waited;
        let mut outcomes = self
            .expected
            .take()
            .unwrap_or_else(|| vec![None; expects.len()]);
        let mut pictured = Vec::new();
        for (expect, outcome) in expects.iter().zip(outcomes.iter_mut()) {
            if outcome.is_some() {
                continue;
            }
            if self.aborted {
                *outcome = Some(Outcome::Skipped);
            } else if expect.has_screenshot() {
                pictured.push((expect, outcome));
            } else {
                *outcome = expect.poll(world, &self.captures, waited);
            }
        }
        let checks: Vec<&Check> = pictured.iter().map(|(expect, _)| *expect).collect();
        let Some(polled) = self.poll_checks(world, report, &checks, waited) else {
            // A picture is on its way: the other expectations keep their place.
            self.expected = Some(outcomes);
            return false;
        };
        for ((_, outcome), result) in pictured.into_iter().zip(polled) {
            *outcome = result;
        }
        if outcomes.iter().any(Option::is_none) {
            self.expect_waited += 1;
            self.expected = Some(outcomes);
            return false;
        }
        self.expected = Some(outcomes);
        self.record_expects(report);
        report.finished = true;
        true
    }
}

impl Running {
    pub(super) fn record_expects(&self, report: &mut ScenarioReport) {
        let outcomes = self.expected.as_deref().unwrap_or_default();
        record_expects(report, &self.scenario, outcomes, &self.descriptions);
    }

    /// `None` while the picture is on its way: poll again after a frame, without
    /// counting it as waiting for a check to hold.
    fn poll_checks(
        &mut self,
        world: &mut World,
        report: &mut ScenarioReport,
        checks: &[&Check],
        waited: u32,
    ) -> Option<Vec<Option<Outcome>>> {
        // The recorder's wait for a picture ends in a frame of its own, so every runner plays one.
        // Later polls get theirs from `request_next`.
        if waited == 0
            && world.get_resource::<Pictures>().is_none()
            && checks.iter().any(|check| check.has_screenshot())
        {
            if self.picture_frame == PictureFrame::NotPlaying {
                self.picture_frame = PictureFrame::Playing;
                return None;
            }
            self.picture_frame = PictureFrame::NotPlaying;
        }
        let readiness = screenshot::prepare(
            world,
            checks,
            waited,
            self.scenario.base_dir(),
            self.scenario.name(),
            &mut report.screenshots,
        );
        let Readiness::Ready(held) = readiness else {
            return None;
        };
        let mut outcomes = checks
            .iter()
            .zip(held)
            .map(|(check, held)| {
                if held {
                    None
                } else {
                    check.poll(world, &self.captures, waited)
                }
            })
            .collect::<Vec<_>>();
        screenshot::conclude(world, &mut outcomes, &mut report.screenshots);
        if outcomes.iter().any(Option::is_none) && checks.iter().any(|check| check.has_screenshot())
        {
            screenshot::request_next(world);
        }
        Some(outcomes)
    }
}

/// The frames `expand` queues for the step without reading the world, all of which may share an
/// update; `None` if that is not known.
pub(super) fn shareable_frames(step: &Step) -> Option<u32> {
    match step {
        Step::Wait(frames) => Some(u32::from(*frames)),
        Step::MoveBurst(_) => Some(1),
        Step::Caption(_) => Some(0),
        _ => None,
    }
}

/// Returns the frames it may wait and whether it is forced.
fn unwrapped(step: Step, timeout: u16) -> (Step, u16, bool) {
    match step {
        Step::Timeout(frames, inner) => (*inner, frames, false),
        Step::Force(inner) => (*inner, timeout, true),
        other => (other, timeout, false),
    }
}

fn text_field(world: &World, target: &Target) -> Result<Entity, NotActionable> {
    resolve(world, target)
        .map_err(NotActionable::Never)?
        .widget
        .filter(|widget| world.get::<EditableText>(*widget).is_some())
        .ok_or_else(|| {
            let label = target_words(world, target);
            NotActionable::Never(format!("{label} is not a text field"))
        })
}

fn typing(
    world: &World,
    step: usize,
    field: Entity,
    target: &Target,
    forced: bool,
) -> Result<Typing, NotActionable> {
    let label = target_words(world, target);
    // A click may make a `Static` field editable, as on Feathers' number input.
    if !forced && read_write_mode(world, field) == TextReadWriteMode::ReadOnly {
        return Err(NotActionable::Yet(not_editable(&label)));
    }
    Ok(Typing {
        step,
        field,
        label,
        forced,
        select_all: false,
    })
}

fn read_write_mode(world: &World, field: Entity) -> TextReadWriteMode {
    world
        .get::<TextReadWriteMode>(field)
        .copied()
        .unwrap_or_default()
}

fn not_editable(label: &str) -> String {
    format!("{label} is not editable")
}

fn backspace() -> Vec<SyntheticEvent> {
    [ButtonState::Pressed, ButtonState::Released]
        .into_iter()
        .map(|state| SyntheticEvent::Key(KeyCode::Backspace, state))
        .collect()
}

fn finger_not_down(finger: u8) -> String {
    format!("finger {finger} is not down")
}

fn touch_event(finger: u8, phase: TouchPhase, position: Vec2) -> SyntheticEvent {
    SyntheticEvent::Touch {
        finger: u64::from(finger),
        phase,
        position,
    }
}

fn reach(
    world: &World,
    target: &Target,
    action: Action,
    forced: bool,
    detail: Detail,
) -> Result<ResolvedTarget, NotActionable> {
    if forced {
        resolve(world, target)
            .map(|resolved| ResolvedTarget::at(resolved.position))
            .map_err(NotActionable::Never)
    } else {
        actionable(world, target, action, detail)
    }
}

fn ease(t: f32) -> f32 {
    t * t * 2.0f32.mul_add(-t, 3.0)
}
