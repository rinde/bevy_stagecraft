//! Judges a [`Check`] against the world, one frame at a time.

use bevy::{
    ecs::{entity::Entity, hierarchy::ChildOf, world::World},
    reflect::{Reflect, TypeRegistry},
};

use super::{
    CapturedValues, Check, Comparison, Unit, frame_count,
    reading::Read,
    reflect::{self, Reflected, Role, find_type},
    screenshot,
    suggest::widget_parts,
    tree,
    value::{Comparable, Counted},
    widget::{self, WidgetState},
};
use crate::{
    outcome::{CheckResult, Outcome},
    probe::{Probe, check_hover, text_of},
    targets::{Detail, Lookup, NotActionable, Target, find, require_ui_node},
    wording::{TargetDescriptions, target_words},
};

impl Check {
    /// `None` while a [`Check::Within`] inside still waits.
    pub(crate) fn poll(
        &self,
        world: &World,
        captures: &CapturedValues,
        waited: u32,
    ) -> Option<Outcome> {
        match self.verdict(world, captures, waited, Detail::Full, false) {
            Verdict::Holds => Some(Outcome::Pass),
            Verdict::Fails(message) | Verdict::Broken(message) => Some(Outcome::Fail(message)),
            Verdict::Pending(_) => None,
            Verdict::Unavailable(_) => Some(Outcome::Skipped),
        }
    }

    fn verdict(
        &self,
        world: &World,
        captures: &CapturedValues,
        waited: u32,
        detail: Detail,
        negated: bool,
    ) -> Verdict {
        match self {
            Self::Not(inner) => match inner.verdict(world, captures, waited, detail, true) {
                Verdict::Holds => {
                    let above = match inner.as_ref() {
                        Self::Disabled(target) => widget::disabled_from_above(world, target),
                        _ => None,
                    };
                    let why = above.map_or_default(|why| format!(": {why}"));
                    let inner = inner.words(&TargetDescriptions::of(world));
                    Verdict::Fails(format!("{inner} holds, but should not{why}"))
                }
                Verdict::Fails(_) => Verdict::Holds,
                other => other,
            },
            Self::All(checks) => {
                let verdicts: Vec<Verdict> = checks
                    .iter()
                    .map(|check| check.verdict(world, captures, waited, detail, negated))
                    .collect();
                first_broken(&verdicts)
                    .or_else(|| verdicts.iter().find(|v| matches!(v, Verdict::Fails(_))))
                    .or_else(|| verdicts.iter().find(|v| matches!(v, Verdict::Pending(_))))
                    .or_else(|| {
                        verdicts
                            .iter()
                            .find(|v| matches!(v, Verdict::Unavailable(_)))
                    })
                    .cloned()
                    .unwrap_or(Verdict::Holds)
            }
            Self::Any(checks) => {
                let verdicts: Vec<Verdict> = checks
                    .iter()
                    .map(|check| check.verdict(world, captures, waited, detail, negated))
                    .collect();
                if let Some(broken) = first_broken(&verdicts) {
                    return broken.clone();
                }
                if verdicts.iter().any(|v| matches!(v, Verdict::Holds)) {
                    return Verdict::Holds;
                }
                if let Some(pending) = verdicts.iter().find(|v| matches!(v, Verdict::Pending(_))) {
                    return pending.clone();
                }
                if let Some(skipped) = verdicts
                    .iter()
                    .find(|v| matches!(v, Verdict::Unavailable(_)))
                {
                    return skipped.clone();
                }
                let reasons: Vec<&str> = verdicts.iter().map(Verdict::message).collect();
                Verdict::Fails(if reasons.is_empty() {
                    "there is no check to hold".into()
                } else {
                    format!("none holds: {}", reasons.join("; "))
                })
            }
            Self::Within(frames, inner) => {
                let waits = waited < u32::from(*frames);
                // Nothing shows the message of a check that still waits.
                let detail = if waits { Detail::Omitted } else { detail };
                match inner.verdict(world, captures, waited, detail, negated) {
                    Verdict::Fails(message) if waits => Verdict::Pending(message),
                    Verdict::Fails(message) => {
                        let frames = frame_count(*frames);
                        Verdict::Fails(format!("{message} (still after {frames})"))
                    }
                    other => other,
                }
            }
            screen @ Self::Screenshot { .. } => screenshot::verdict(world, screen, negated),
            leaf @ (Self::App(_)
            | Self::Shows(_)
            | Self::Hovered(_)
            | Self::Count { .. }
            | Self::Resource { .. }
            | Self::Component { .. }
            | Self::InState { .. }
            | Self::Disabled(_)
            | Self::Checked(_)
            | Self::Selected(_)
            | Self::Pressed(_)
            | Self::Focused(_)
            | Self::Visible(_)
            | Self::OnTop(_)
            | Self::Exists(_)
            | Self::TextOf(..)
            | Self::Tree { .. }) => match leaf.evaluate(world, captures, detail) {
                Ok(Ok(())) => Verdict::Holds,
                Ok(Err(message)) => Verdict::Fails(message),
                Err(message) => Verdict::Broken(message),
            },
        }
    }

    /// The outer error means the check could not run at all, which
    /// [`Check::Not`] passes on rather than inverting.
    fn evaluate(
        &self,
        world: &World,
        captures: &CapturedValues,
        detail: Detail,
    ) -> Result<CheckResult, String> {
        let probe = Probe::new(world);
        match self {
            Self::App(value) => value.run(probe),
            Self::Shows(text) => Ok(if probe.has_text(text) {
                Ok(())
            } else {
                Err(probe.text_unseen(text).map_or_else(
                    || format!("no UI node shows \"{text}\""),
                    |why| format!("\"{text}\" is there but {}", why.words()),
                ))
            }),
            Self::Hovered(target) => {
                let resolved = match find(world, target, detail) {
                    Ok(resolved) => resolved,
                    Err(NotActionable::Yet(message)) => return Ok(Err(message)),
                    Err(NotActionable::Never(message)) => return Err(message),
                };
                let widget = resolved.widget.ok_or_else(|| {
                    let label = target_words(world, target);
                    format!("{label} is a position, not a widget, so it cannot be hovered")
                })?;
                Ok(check_hover(world, widget, &target_words(world, target)))
            }
            Self::Count { .. }
            | Self::Resource { .. }
            | Self::Component { .. }
            | Self::InState { .. } => {
                let types = reflect::app_types(world)?;
                self.evaluate_reflected(world, &types.read(), captures, detail)
            }
            Self::Disabled(_)
            | Self::Checked(_)
            | Self::Selected(_)
            | Self::Pressed(_)
            | Self::Focused(_)
            | Self::Visible(_)
            | Self::OnTop(_)
            | Self::Exists(_) => widget_parts(self).map_or_else(
                || Err("this check is not about a widget's state".into()),
                |(state, target)| widget_state(world, target, state, detail),
            ),
            Self::TextOf(target, matching) => {
                let node = match widget::node(world, target, detail) {
                    Lookup::Found(node) => node,
                    Lookup::Missing(message) => return Ok(Err(message)),
                    Lookup::Ambiguous(message) | Lookup::NotANode(message) => return Err(message),
                };
                let widget = widget::widget(world, node);
                require_ui_node(world, target, widget)?;
                let text = text_of(world, widget);
                Ok(if matching.matches(&text) {
                    Ok(())
                } else {
                    Err(format!("{} shows \"{text}\"", target_words(world, target)))
                })
            }
            Self::Tree { of, matches } => {
                let node = match widget::node(world, of, detail) {
                    Lookup::Found(node) => node,
                    Lookup::Missing(message) => return Ok(Err(message)),
                    Lookup::Ambiguous(message) | Lookup::NotANode(message) => return Err(message),
                };
                require_ui_node(world, of, node)?;
                let expected = tree::parse(matches)?;
                Ok(expected.compare(world, node).map_err(|diff| {
                    let of = target_words(world, of);
                    format!("the tree of {of} differs (- expected, + actual):\n{diff}")
                }))
            }
            Self::Screenshot { .. } => {
                Err("a screenshot is judged from a picture, not read from the world".into())
            }
            Self::Not(_) | Self::All(_) | Self::Any(_) | Self::Within(..) => {
                Err("a check with checks inside it is not a leaf".into())
            }
        }
    }

    fn evaluate_reflected(
        &self,
        world: &World,
        types: &TypeRegistry,
        captures: &CapturedValues,
        detail: Detail,
    ) -> Result<CheckResult, String> {
        if let Self::InState { state, value } = self {
            let value = value
                .resolve(captures)
                .map_err(|message| format!("{}: {message}", self.subject(world)))?;
            let registration =
                find_type(types, state, Role::State).map_err(|problem| problem.message())?;
            let Some(current) = reflect::state(world, registration) else {
                return Ok(Err(format!("the app is in no `{state}` state")));
            };
            let measured = Reflected {
                value: current.as_partial_reflect(),
                registration,
                types,
            };
            return Ok(if measured.equals(&value)? {
                Ok(())
            } else {
                Err(format!(
                    "{} is {}, expected {value}",
                    self.subject(world),
                    measured.describe()
                ))
            });
        }
        let Some((reading, is)) = self.reading() else {
            return Err("this check does not read through reflection".into());
        };
        let is = self.resolve_is(world, is, captures)?;
        match reading.read(world, types, detail)? {
            Err(message) => Ok(Err(message)),
            Ok(Read::Count(count)) => compare(&is, &Counted(count), &count.to_string(), || {
                self.subject(world)
            }),
            Ok(Read::Field {
                root,
                path,
                field,
                unit,
            }) => compare_field(world, types, root, path, field, &is, unit, || {
                self.subject(world)
            }),
        }
    }

    fn resolve_is(
        &self,
        world: &World,
        is: &Comparison,
        captures: &CapturedValues,
    ) -> Result<Comparison, String> {
        is.resolve(captures)
            .map_err(|message| format!("{}: {message}", self.subject(world)))
    }
}

/// The outer error says the path cannot be used at all; the inner one that the
/// world does not have it now, which may change.
pub(super) fn root_of<'w, 'p>(
    world: &'w World,
    types: &TypeRegistry,
    target: Option<&Target>,
    path: &'p str,
    detail: Detail,
) -> Result<Result<(&'w dyn Reflect, &'p str), String>, String> {
    let (type_name, field) = reflect::split_path(path);
    let Some(target) = target else {
        let registration =
            find_type(types, type_name, Role::Resource).map_err(|problem| problem.message())?;
        reflect::field_type(types, registration, path, field)
            .map_err(|problem| problem.message())?;
        return Ok(reflect::resource(world, registration)
            .map(|resource| (resource, field))
            .ok_or_else(|| format!("there is no `{type_name}` resource")));
    };
    let registration =
        find_type(types, type_name, Role::Component).map_err(|problem| problem.message())?;
    reflect::field_type(types, registration, path, field).map_err(|problem| problem.message())?;
    let node = match widget::node(world, target, detail) {
        Lookup::Found(node) => node,
        Lookup::Missing(message) => return Ok(Err(message)),
        Lookup::Ambiguous(message) | Lookup::NotANode(message) => return Err(message),
    };
    Ok(self_and_ancestors(world, node)
        .into_iter()
        .find_map(|entity| reflect::component(world, registration, entity))
        .map(|component| (component, field))
        .ok_or_else(|| {
            let target = target_words(world, target);
            format!("neither {target} nor anything above it has a `{type_name}`")
        }))
}

fn compare_field(
    world: &World,
    types: &TypeRegistry,
    root: &dyn Reflect,
    path: &str,
    field: &str,
    is: &Comparison,
    unit: Unit,
    subject: impl Fn() -> String,
) -> Result<CheckResult, String> {
    let value = match reflect::field_value(root, path, field) {
        Ok(value) => value,
        Err(message) => return Ok(Err(message)),
    };
    let registration = value
        .get_represented_type_info()
        .and_then(|info| types.get(info.type_id()))
        .ok_or_else(|| format!("the type of `{path}` is not registered"))?;
    let scaled = unit
        .is_logical()
        .then(|| reflect::to_logical(world, value))
        .transpose()?;
    let measured = Reflected {
        value: scaled.as_deref().unwrap_or(value),
        registration,
        types,
    };
    compare(is, &measured, &measured.describe(), subject)
}

fn compare(
    is: &Comparison,
    measured: &dyn Comparable,
    actual: &str,
    subject: impl Fn() -> String,
) -> Result<CheckResult, String> {
    let holds = is.test(measured).map_err(|message| {
        if is.is_captured() {
            format!("{}: {message}", subject())
        } else {
            message
        }
    })?;
    Ok(if holds {
        Ok(())
    } else {
        Err(format!(
            "{} is {actual}, expected {}",
            subject(),
            is.expected()
        ))
    })
}

/// `Visible` and `OnTop` are about the named node itself; the other states
/// climb to the widget.
fn widget_state(
    world: &World,
    target: &Target,
    state: WidgetState,
    detail: Detail,
) -> Result<CheckResult, String> {
    let node = match widget::node(world, target, detail) {
        Lookup::Found(node) => node,
        Lookup::Missing(message) => return Ok(Err(message)),
        Lookup::Ambiguous(message) | Lookup::NotANode(message) => return Err(message),
    };
    let subject = if state.is_about_the_node() {
        node
    } else if state == WidgetState::OnTop {
        widget::painted_subject(world, node)
    } else {
        widget::widget(world, node)
    };
    if state != WidgetState::Exists {
        require_ui_node(world, target, subject)?;
    }
    Ok(widget::in_state(
        world,
        subject,
        state,
        &target_words(world, target),
    ))
}

fn self_and_ancestors(world: &World, entity: Entity) -> Vec<Entity> {
    let mut chain = vec![entity];
    let mut current = entity;
    while let Some(parent) = world.get::<ChildOf>(current) {
        current = parent.parent();
        chain.push(current);
    }
    chain
}

fn first_broken(verdicts: &[Verdict]) -> Option<&Verdict> {
    verdicts.iter().find(|v| matches!(v, Verdict::Broken(_)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict {
    Holds,
    Fails(String),
    Pending(String),
    Broken(String),
    Unavailable(String),
}

impl Verdict {
    fn message(&self) -> &str {
        match self {
            Self::Holds => "",
            Self::Fails(message)
            | Self::Pending(message)
            | Self::Broken(message)
            | Self::Unavailable(message) => message,
        }
    }
}
