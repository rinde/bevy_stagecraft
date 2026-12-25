//! How steps and targets read in the overlay, the trace page and the gallery.

use alloc::{borrow::Cow, boxed::Box, sync::Arc};
use core::{
    fmt,
    sync::atomic::{AtomicBool, Ordering},
};

use bevy::{
    ecs::{resource::Resource, world::World},
    input::{keyboard::KeyCode, mouse::MouseButton},
    log::warn,
};

use crate::{
    check::{TextMatch, counted, frame_count},
    extension::call_app,
    outcome::Outcome,
    report::ScenarioReport,
    scenario::{Modifiers, Step, flatten, with_group_path},
    targets::Target,
};

type DescribeFn = dyn Fn(&Target) -> Option<String> + Send + Sync;

struct Describer {
    describe: Box<DescribeFn>,
    warned: AtomicBool,
}

impl Describer {
    fn answer(&self, target: &Target) -> Option<String> {
        call_app(format_args!("a target describer"), || {
            (self.describe)(target)
        })
        .unwrap_or_else(|why| {
            // The overlay words its caption on every frame.
            if !self.warned.swap(true, Ordering::Relaxed) {
                warn!("{why}; it is passed over");
            }
            None
        })
    }
}

#[derive(Resource, Default, Clone)]
pub struct TargetDescriptions {
    /// The first to answer wins.
    describers: Vec<Arc<Describer>>,
}

impl fmt::Debug for TargetDescriptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TargetDescriptions")
            .field("describers", &self.describers.len())
            .finish()
    }
}

impl TargetDescriptions {
    pub(crate) fn of(world: &World) -> Self {
        world.get_resource::<Self>().cloned().unwrap_or_default()
    }

    pub fn add(
        &mut self,
        describer: impl Fn(&Target) -> Option<String> + Send + Sync + 'static,
    ) -> &mut Self {
        self.describers.push(Arc::new(Describer {
            describe: Box::new(describer),
            warned: AtomicBool::new(false),
        }));
        self
    }

    #[must_use]
    pub fn describe(&self, target: &Target) -> String {
        self.describers
            .iter()
            .find_map(|describer| describer.answer(target))
            .unwrap_or_else(|| self.plain(target))
    }

    fn plain(&self, target: &Target) -> String {
        match target {
            Target::Screen(position) => format!("({}, {})", position.x, position.y),
            Target::Text(text) | Target::TextLike(TextMatch::Exact(text)) => text.clone(),
            Target::TextLike(TextMatch::Contains(text)) => format!("text containing {text:?}"),
            Target::TextLike(TextMatch::StartsWith(text)) => {
                format!("text starting with {text:?}")
            }
            Target::World(position) => format!("({}, {}, {})", position.x, position.y, position.z),
            Target::App(value) => value.to_string(),
            Target::Component(name) | Target::Name(name) => name.clone(),
            Target::Role {
                label: Some(label), ..
            } => label.clone(),
            Target::Role { role, label: None } => format!("{role:?}"),
            Target::Within(outer, inner) => {
                format!("{} in {}", self.describe(inner), self.describe(outer))
            }
            // The parentheses tell it from an `Nth` container: `Save in Row #1`.
            Target::Nth(index, inner) if matches!(**inner, Target::Within(..)) => {
                format!("({}) #{index}", self.describe(inner))
            }
            Target::Nth(index, inner) => format!("{} #{index}", self.describe(inner)),
        }
    }
}

pub(crate) fn target_words(world: &World, target: &Target) -> String {
    TargetDescriptions::of(world).describe(target)
}

#[must_use]
pub fn describe_target(target: &Target) -> String {
    TargetDescriptions::default().describe(target)
}

fn key_label(key: KeyCode) -> String {
    match key {
        KeyCode::Equal => "=".into(),
        KeyCode::Minus => "-".into(),
        KeyCode::Space => "Space".into(),
        KeyCode::Comma => ",".into(),
        KeyCode::Period => ".".into(),
        KeyCode::Slash => "/".into(),
        other => {
            let name = format!("{other:?}");
            name.strip_prefix("Key")
                .or_else(|| name.strip_prefix("Digit"))
                .unwrap_or(&name)
                .to_owned()
        }
    }
}

fn chord(key: KeyCode, modifiers: Modifiers) -> String {
    let mut text = String::new();
    for held in modifiers.keys() {
        let name = format!("{held:?}");
        let name = name
            .strip_suffix("Left")
            .or_else(|| name.strip_suffix("Right"))
            .unwrap_or(&name);
        text.push_str(name);
        text.push('+');
    }
    text.push_str(&key_label(key));
    text
}

const fn button_name(button: MouseButton) -> &'static str {
    match button {
        MouseButton::Left => "Click",
        MouseButton::Right => "Right-click",
        MouseButton::Middle => "Middle-click",
        MouseButton::Back | MouseButton::Forward | MouseButton::Other(_) => "Click button",
    }
}

const fn double_button_name(button: MouseButton) -> &'static str {
    match button {
        MouseButton::Left => "Double-click",
        MouseButton::Right => "Double right-click",
        MouseButton::Middle => "Double middle-click",
        MouseButton::Back | MouseButton::Forward | MouseButton::Other(_) => "Double-click button",
    }
}

fn finger_suffix(finger: u8) -> String {
    if finger == 0 {
        String::new()
    } else {
        format!(" (finger {finger})")
    }
}

/// Where the steps, oldest first, left the pointer.
#[must_use]
pub fn last_pointer_target<'a, I>(steps: I) -> Option<Cow<'a, Target>>
where
    I: IntoIterator<Item = &'a Step>,
    I::IntoIter: DoubleEndedIterator,
{
    steps.into_iter().rev().find_map(|step| match step.inner() {
        Step::MoveTo(target)
        | Step::Glide { target, .. }
        | Step::Type {
            into: Some(target), ..
        }
        | Step::Fill { into: target, .. }
        | Step::Drag { to: target, .. } => Some(Cow::Borrowed(target)),
        Step::MoveBurst(positions) => positions
            .last()
            .map(|position| Cow::Owned(Target::Screen(*position))),
        _ => None,
    })
}

/// `last` is the [`last_pointer_target`] of the earlier steps; it tells a click where it landed.
#[must_use]
pub fn describe_step(
    step: &Step,
    last: Option<&Target>,
    descriptions: &TargetDescriptions,
) -> String {
    let with_target = |verb: &str| {
        last.map_or_else(
            || verb.to_owned(),
            |target| format!("{verb}: {}", descriptions.describe(target)),
        )
    };
    match step {
        Step::MoveTo(target) => format!("Move to {}", descriptions.describe(target)),
        Step::Glide { target, .. } => format!("Glide to {}", descriptions.describe(target)),
        Step::Press(_) => with_target("Press"),
        Step::Release(_) => with_target("Release"),
        Step::Click(button) => with_target(button_name(*button)),
        Step::DoubleClick(button) => with_target(double_button_name(*button)),
        Step::Drag { from, to, .. } => format!(
            "Drag {} to {}",
            descriptions.describe(from),
            descriptions.describe(to)
        ),
        Step::TouchDown { at, finger } => format!(
            "Touch down on {}{}",
            descriptions.describe(at),
            finger_suffix(*finger)
        ),
        Step::TouchMove { to, finger } => format!(
            "Touch move to {}{}",
            descriptions.describe(to),
            finger_suffix(*finger)
        ),
        Step::TouchUp { finger } => format!("Touch up{}", finger_suffix(*finger)),
        Step::TouchCancel { finger } => format!("Touch cancel{}", finger_suffix(*finger)),
        Step::TouchTap(target) => format!("Tap {}", descriptions.describe(target)),
        Step::LongPress { target, frames } => format!(
            "Long press {} ({})",
            descriptions.describe(target),
            frame_count((*frames).max(1))
        ),
        Step::TouchDrag { from, to, .. } => format!(
            "Touch drag {} to {}",
            descriptions.describe(from),
            descriptions.describe(to)
        ),
        Step::Wheel { x, y } => format!("Scroll ({x}, {y})"),
        Step::ScrollIntoView(target) => {
            format!("Scroll {} into view", descriptions.describe(target))
        }
        Step::MoveBurst(positions) => {
            format!("Move burst of {}", counted(positions.len(), "position"))
        }
        Step::Key { key, modifiers } => format!("Hold {}", chord(*key, *modifiers)),
        Step::KeyUp { key, modifiers } => format!("Release {}", chord(*key, *modifiers)),
        Step::Tap { key, modifiers } => format!("Tap {}", chord(*key, *modifiers)),
        Step::Type { text, into: None } => format!("Type {text:?}"),
        Step::Type {
            text,
            into: Some(target),
        } => format!("Type {text:?} into {}", descriptions.describe(target)),
        Step::Fill { text, into } => {
            format!("Fill {} with {text:?}", descriptions.describe(into))
        }
        Step::Wait(frames) => format!("Wait {}", frame_count(*frames)),
        Step::Check(check) => format!("Check: {}", check.words(descriptions)),
        Step::Capture { name, value } => {
            format!("Capture {name:?}: {}", value.words(descriptions))
        }
        Step::Caption(text) => text.clone(),
        Step::App(action) => format!("App: {action}"),
        Step::Resize { width, height } => format!("Resize the window to {width} x {height}"),
        Step::Rescale(scale_factor) => format!("Rescale the window to {scale_factor}"),
        Step::Timeout(frames, inner) => format!(
            "{} (waits up to {})",
            describe_step(inner, last, descriptions),
            frame_count(*frames)
        ),
        Step::Force(inner) => format!("{} (forced)", describe_step(inner, last, descriptions)),
        Step::Group { name, steps } => {
            format!("{name} ({})", counted(flatten(steps).len(), "step"))
        }
    }
}

/// The step at `index` of a flattened script, worded after the steps before it.
pub(crate) fn step_words<'a, I>(steps: I, index: usize, descriptions: &TargetDescriptions) -> String
where
    I: Iterator<Item = &'a Step> + Clone,
{
    let earlier: Vec<&Step> = steps.clone().take(index).collect();
    let last = last_pointer_target(earlier);
    steps
        .into_iter()
        .nth(index)
        .map_or_default(|step| describe_step(step, last.as_deref(), descriptions))
}

pub(crate) fn step_line<'a, I>(
    step: &Step,
    earlier: I,
    group: &[String],
    number: Option<usize>,
    descriptions: &TargetDescriptions,
) -> String
where
    I: IntoIterator<Item = &'a Step>,
    I::IntoIter: DoubleEndedIterator,
{
    let last = last_pointer_target(earlier);
    let mut words = describe_step(step, last.as_deref(), descriptions);
    if let Some(number) = number {
        words = format!("{number}. {words}");
    }
    with_group_path(group, &words)
}

#[must_use]
pub fn current_step_text(
    report: &ScenarioReport,
    descriptions: &TargetDescriptions,
) -> Option<String> {
    let index = report
        .steps
        .iter()
        .rposition(|record| !matches!(record.outcome, Outcome::Skipped))?;
    let record = report.steps.get(index)?;
    let earlier = report
        .steps
        .get(..index)?
        .iter()
        .map(|earlier| &earlier.step);
    Some(step_line(
        &record.step,
        earlier,
        &record.group,
        None,
        descriptions,
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::panic, reason = "tests may panic")]

    use bevy::math::Vec2;

    use super::*;
    use crate::check::Check;

    fn words(step: &Step) -> String {
        describe_step(step, None, &TargetDescriptions::default())
    }

    #[test]
    fn a_frame_count_of_one_is_worded_in_the_singular() {
        let at = || Target::Screen(Vec2::ZERO);
        let described = TargetDescriptions::default().describe(&at());
        assert_eq!(words(&Step::Wait(0)), "Wait 0 frames");
        assert_eq!(words(&Step::Wait(1)), "Wait 1 frame");
        assert_eq!(words(&Step::Wait(2)), "Wait 2 frames");
        assert_eq!(
            words(&Step::long_press(at(), 1)),
            format!("Long press {described} (1 frame)")
        );
        assert_eq!(
            words(&Step::long_press(at(), 2)),
            format!("Long press {described} (2 frames)")
        );
        assert_eq!(
            words(&Step::Timeout(1, Box::new(Step::Wait(2)))),
            "Wait 2 frames (waits up to 1 frame)"
        );
        assert_eq!(
            words(&Step::Check(Check::within(
                1,
                Check::within(2, Check::shows("Saved"))
            ))),
            "Check: within 1 frame: within 2 frames: \"Saved\" is shown"
        );
    }

    #[test]
    fn a_step_or_position_count_of_one_is_worded_in_the_singular() {
        let burst = |count| words(&Step::MoveBurst(vec![Vec2::ZERO; count]));
        assert_eq!(burst(1), "Move burst of 1 position");
        assert_eq!(burst(2), "Move burst of 2 positions");
        let group = |count| {
            words(&Step::Group {
                name: "menu".into(),
                steps: vec![Step::Wait(1); count],
            })
        };
        assert_eq!(group(1), "menu (1 step)");
        assert_eq!(group(2), "menu (2 steps)");
    }

    #[test]
    fn a_panicking_describer_is_passed_over() {
        let mut words = TargetDescriptions::default();
        words.add(|_| panic!("the describer blew up"));
        let target = Target::Name("save".into());
        let nested = Target::Nth(1, Box::new(target.clone()));
        assert_eq!(words.describe(&target), "save");
        assert_eq!(words.describe(&nested), "save #1");
        words.add(|_| Some("the save button".into()));
        assert_eq!(words.describe(&target), "the save button");
    }

    #[test]
    fn a_long_press_of_no_frames_is_worded_as_the_one_frame_it_holds() {
        let step = Step::long_press(Target::Screen(Vec2::ZERO), 0);
        assert!(words(&step).ends_with("(1 frame)"));
    }
}
