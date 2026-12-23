//! Checks as data, spelled out in the script. Anything not built in is one of
//! the app's own checks, written inside `App(..)` (see [`AppCheck`]).

mod app;
mod capture;
mod constructors;
mod evaluate;
pub mod pick;
mod reading;
mod reflect;
pub mod screenshot;
mod spelling;
pub mod suggest;
mod tree;
mod value;
mod widget;

use alloc::collections::BTreeMap;
use core::fmt;

use bevy::{
    ecs::{component::ComponentId, entity::Entity, world::World},
    reflect::TypeRegistry,
};

pub use self::screenshot::{ScreenshotRecord, ScreenshotResult, ScreenshotSettings, Tolerance};
pub use self::{
    app::{AppCheck, ReflectAppCheck},
    capture::Measure,
    constructors::{CountOf, FieldOf},
    value::{Comparison, TextMatch, Unit, Value},
};
use self::{
    constructors::join_path,
    evaluate::{Verdict, root_of},
    reading::Reading,
    reflect::{Role, find_type},
    suggest::widget_parts,
};
use crate::{
    extension::AppCheckValue,
    problem::Problem,
    targets::{Detail, Lookup, Target, require_ui_node},
};

/// What a check asks of the world.
///
/// In a script every check is spelled out, the app's own inside `App(..)`:
///
/// ```ron
/// Check(App(StationNamed("Alpha"))),
/// Check(Shows("Score: 3")),
/// Check(Hovered(Text("OK"))),
/// Check(Count(with: ["Ghost"], is: Eq(1))),
/// Check(Resource(path: "Editor.tool", is: Eq(Lay))),
/// Check(Component(target: Text("Speed"), path: "SliderValue.0", is: Gt(0.5))),
/// Check(InState(state: "Mode", value: Editing)),
/// Check(Disabled(Text("Save"))),
/// Check(TextOf(Text("Score"), StartsWith("Score: "))),
/// Check(Tree(of: Name("Toolbar"), matches: r#"
///     - panel:
///       - button "Pause"
///       - slider "Speed" [value=0.5]
/// "#)),
/// Check(All([Shows("Saved"), Not(Shows("Error"))])),
/// Check(Within(30, Shows("Saved"))),
/// ```
///
/// In Rust the same checks are typed; `!check` wraps one in [`Check::Not`].
///
/// ```
/// use bevy_stagecraft::{Check, Target};
///
/// let check = !Check::hovered(Target::text("OK"));
/// assert_eq!(check.to_string(), "not: Text(\"OK\") is under the pointer");
/// #[derive(bevy::prelude::Component, bevy::prelude::Reflect)]
/// struct Ghost;
/// assert_eq!(Check::count::<Ghost>().eq(1).to_string(), "count of `Ghost` is 1");
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Check {
    App(AppCheckValue),
    Shows(String),
    /// A target that is only a position names no widget, so this fails.
    Hovered(Target),
    /// Disabled entities are not counted.
    Count {
        with: Vec<String>,
        is: Comparison,
    },
    /// `path` may be the type alone, for the whole resource.
    Resource {
        path: String,
        unit: Unit,
        is: Comparison,
    },
    /// Falls back to the nearest node above that has it, so a label finds its
    /// slider.
    Component {
        target: Target,
        path: String,
        unit: Unit,
        is: Comparison,
    },
    /// Needs `register_type_state`.
    InState {
        state: String,
        value: Value,
    },
    Disabled(Target),
    Checked(Target),
    /// A tab is selected when its list's `SelectedTab` names it.
    Selected(Target),
    Pressed(Target),
    Focused(Target),
    Visible(Target),
    /// Ignores `Pickable`. Only nodes that paint cover, so an empty full-window
    /// container does not.
    OnTop(Target),
    Exists(Target),
    /// Reads a `TextInput`'s value, not its label.
    TextOf(Target, TextMatch),
    /// Partial: siblings may be left out, their order must hold.
    Tree {
        of: Target,
        matches: String,
    },
    Screenshot {
        name: String,
        of: Option<Target>,
        tolerance: Tolerance,
    },
    /// A check that cannot run at all still fails.
    Not(Box<Self>),
    /// An empty list holds.
    All(Vec<Self>),
    /// An empty list fails.
    Any(Vec<Self>),
    Within(u16, Box<Self>),
}

pub(crate) const NO_STATE_PROBE: &str = "the state probe is gone: publish the state as a \
    reflected resource (`#[derive(Resource, Reflect)]` with `#[reflect(Resource)]`) and check \
    it with `Resource(path: \"Type.field\", is: Eq(..))`";

impl Check {
    const fn children(&self) -> &[Self] {
        match self {
            Self::Not(inner) | Self::Within(_, inner) => core::slice::from_ref(&**inner),
            Self::All(checks) | Self::Any(checks) => checks.as_slice(),
            Self::App(_)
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
            | Self::Tree { .. }
            | Self::Screenshot { .. } => &[],
        }
    }

    const fn children_mut(&mut self) -> &mut [Self] {
        match self {
            Self::Not(inner) | Self::Within(_, inner) => core::slice::from_mut(&mut **inner),
            Self::All(checks) | Self::Any(checks) => checks.as_mut_slice(),
            Self::App(_)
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
            | Self::Tree { .. }
            | Self::Screenshot { .. } => &mut [],
        }
    }

    pub(crate) fn parts(&self) -> Vec<&Self> {
        let mut parts = Vec::new();
        let mut stack = vec![self];
        while let Some(check) = stack.pop() {
            parts.push(check);
            stack.extend(check.children().iter().rev());
        }
        parts
    }

    pub(crate) fn captured_names(&self) -> Vec<&str> {
        self.parts()
            .into_iter()
            .flat_map(|part| match part {
                Self::Count { is, .. } | Self::Resource { is, .. } | Self::Component { is, .. } => {
                    is.captured_names()
                }
                Self::InState { value, .. } => value.captured_name().into_iter().collect(),
                Self::App(_)
                | Self::Shows(_)
                | Self::Hovered(_)
                | Self::Disabled(_)
                | Self::Checked(_)
                | Self::Selected(_)
                | Self::Pressed(_)
                | Self::Focused(_)
                | Self::Visible(_)
                | Self::OnTop(_)
                | Self::Exists(_)
                | Self::TextOf(..)
                | Self::Tree { .. }
                | Self::Screenshot { .. }
                | Self::Not(_)
                | Self::All(_)
                | Self::Any(_)
                | Self::Within(..) => Vec::new(),
            })
            .collect()
    }

    const fn target_mut(&mut self) -> Option<&mut Target> {
        match self {
            Self::Hovered(target)
            | Self::Component { target, .. }
            | Self::Disabled(target)
            | Self::Checked(target)
            | Self::Selected(target)
            | Self::Pressed(target)
            | Self::Focused(target)
            | Self::Visible(target)
            | Self::OnTop(target)
            | Self::Exists(target)
            | Self::TextOf(target, _)
            | Self::Tree { of: target, .. } => Some(target),
            Self::Screenshot { of, .. } => of.as_mut(),
            Self::App(_)
            | Self::Shows(_)
            | Self::Count { .. }
            | Self::Resource { .. }
            | Self::InState { .. }
            | Self::Not(_)
            | Self::All(_)
            | Self::Any(_)
            | Self::Within(..) => None,
        }
    }

    pub(crate) fn type_app_values(&mut self, types: &TypeRegistry) -> Result<(), Problem> {
        if let Self::App(value) = self {
            return value.type_against(types);
        }
        if let Some(target) = self.target_mut() {
            return target.type_against(types);
        }
        self.children_mut()
            .iter_mut()
            .try_for_each(|check| check.type_app_values(types))
    }

    /// The count or field this check compares, and with what.
    fn reading(&self) -> Option<(Reading<'_>, &Comparison)> {
        match self {
            Self::Count { with, is } => Some((Reading::Count { with }, is)),
            Self::Resource { path, unit, is } => {
                Some((Reading::Resource { path, unit: *unit }, is))
            }
            Self::Component {
                target,
                path,
                unit,
                is,
            } => Some((
                Reading::Component {
                    target,
                    path,
                    unit: *unit,
                },
                is,
            )),
            Self::App(_)
            | Self::Shows(_)
            | Self::Hovered(_)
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
            | Self::Tree { .. }
            | Self::Screenshot { .. }
            | Self::Not(_)
            | Self::All(_)
            | Self::Any(_)
            | Self::Within(..) => None,
        }
    }

    pub(crate) fn problem(&self, types: &TypeRegistry) -> Result<(), Problem> {
        match self {
            Self::Count { .. } | Self::Resource { .. } | Self::Component { .. } => {
                self.shape_problem()?;
                let Some((reading, is)) = self.reading() else {
                    return Ok(());
                };
                reading
                    .field_type(types)?
                    .map_or(Ok(()), |field| reflect::check_comparison(types, field, is))
            }
            Self::InState { state, value } => {
                let registration = find_type(types, state, Role::State)?;
                reflect::read_value(types, registration, value).map(|_| ())
            }
            Self::App(_)
            | Self::Shows(_)
            | Self::Hovered(_)
            | Self::Disabled(_)
            | Self::Checked(_)
            | Self::Selected(_)
            | Self::Pressed(_)
            | Self::Focused(_)
            | Self::Visible(_)
            | Self::OnTop(_)
            | Self::Exists(_)
            | Self::TextOf(..)
            | Self::Tree { .. }
            | Self::Screenshot { .. }
            | Self::Not(_)
            | Self::All(_)
            | Self::Any(_)
            | Self::Within(..) => self.shape_problem(),
        }
    }

    pub(crate) fn shape_problem(&self) -> Result<(), Problem> {
        match self {
            Self::Count { with, is } => {
                Reading::Count { with }.shape_problem()?;
                reflect::check_count(is)
            }
            Self::Tree { matches, .. } => tree::parse(matches).map(|_| ()).map_err(Problem::Other),
            Self::Screenshot {
                name, tolerance, ..
            } => screenshot::name_problem(name)
                .or_else(|| tolerance.problem())
                .map_or(Ok(()), |message| Err(Problem::Other(message))),
            Self::App(_)
            | Self::Shows(_)
            | Self::Hovered(_)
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
            | Self::Not(_)
            | Self::All(_)
            | Self::Any(_)
            | Self::Within(..) => Ok(()),
        }
    }

    /// A field's bounds compare only as its own type, so unlike [`Self::shape_problem`] this
    /// needs the registry.
    pub(crate) fn bounds_problem(&self, types: &TypeRegistry) -> Result<(), String> {
        let Some((reading, is)) = self.reading() else {
            return Ok(());
        };
        let Some((path, role)) = reading.field_path() else {
            return Ok(());
        };
        field_registration(types, path, role).map_or(Ok(()), |field| {
            reflect::check_bounds(types, field, is).map_err(|problem| problem.message())
        })
    }

    pub(crate) fn has_screenshot(&self) -> bool {
        self.parts()
            .into_iter()
            .any(|part| matches!(part, Self::Screenshot { .. }))
    }

    fn subject(&self) -> String {
        if let Some((reading, _)) = self.reading() {
            return reading.to_string();
        }
        if let Self::InState { state, .. } = self {
            return format!("state `{state}`");
        }
        self.to_string()
    }
}

/// `None` when the type is registered but no entity ever had it.
pub(crate) fn component_id(world: &World, name: &str) -> Result<Option<ComponentId>, String> {
    let registry = reflect::app_types(world)?;
    let id = find_type(&registry.read(), name, Role::Component)
        .map(bevy::reflect::TypeRegistration::type_id)
        .map_err(|problem| problem.message())?;
    Ok(world.components().get_id(id))
}

pub(crate) fn check_component_type(types: &TypeRegistry, name: &str) -> Result<(), Problem> {
    find_type(types, name, Role::Component).map(|_| ())
}

pub(crate) fn close_matches<'a>(
    wanted: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    reflect::close_names(wanted, candidates)
}

pub(crate) fn label_of(world: &World, entity: Entity) -> String {
    widget::label_of(world, entity)
}

/// # Errors
///
/// Says why when `target` names no one node.
pub fn tree_snapshot(world: &World, target: &Target) -> Result<String, String> {
    match widget::node(world, target, Detail::Full) {
        Lookup::Found(node) => {
            require_ui_node(world, target, node)?;
            Ok(tree::snapshot(world, node))
        }
        Lookup::Missing(message) | Lookup::Ambiguous(message) | Lookup::NotANode(message) => {
            Err(message)
        }
    }
}

pub(crate) fn widget_of(world: &World, node: Entity) -> Entity {
    widget::widget(world, node)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CapturedValue {
    ron: String,
    type_name: String,
}

impl CapturedValue {
    pub(crate) fn ron(&self) -> &str {
        &self.ron
    }

    pub(crate) fn type_name(&self) -> &str {
        &self.type_name
    }

    pub(crate) const fn new(ron: String, type_name: String) -> Self {
        Self { ron, type_name }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CapturedValues {
    values: BTreeMap<String, CapturedValue>,
}

impl CapturedValues {
    pub(crate) fn get(&self, name: &str) -> Option<&CapturedValue> {
        self.values.get(name)
    }

    pub(crate) fn insert(&mut self, name: String, value: CapturedValue) {
        self.values.insert(name, value);
    }
}

fn field_registration<'r>(
    types: &'r TypeRegistry,
    path: &str,
    role: Role,
) -> Result<&'r bevy::reflect::TypeRegistration, Problem> {
    let (type_name, field) = reflect::split_path(path);
    let registration = find_type(types, type_name, role)?;
    reflect::field_type(types, registration, path, field)
}

fn list(checks: &[Check]) -> String {
    checks
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::App(value) => write!(f, "{value}"),
            Self::Shows(text) => write!(f, "\"{text}\" is shown"),
            Self::Hovered(target) => write!(f, "{target:?} is under the pointer"),
            Self::Count { is, .. } | Self::Resource { is, .. } | Self::Component { is, .. } => {
                write!(f, "{} {is}", self.subject())
            }
            Self::InState { value, .. } => write!(f, "{} is {value}", self.subject()),
            Self::Disabled(_)
            | Self::Checked(_)
            | Self::Selected(_)
            | Self::Pressed(_)
            | Self::Focused(_)
            | Self::Visible(_)
            | Self::OnTop(_)
            | Self::Exists(_) => widget_parts(self).map_or(Ok(()), |(state, target)| {
                write!(f, "{target:?} {}", state.words())
            }),
            Self::TextOf(target, matching) => write!(f, "text of {target:?} {matching}"),
            Self::Screenshot {
                name,
                of: None,
                tolerance,
            } => write!(f, "screenshot `{name}` matches ({tolerance})"),
            Self::Screenshot {
                name,
                of: Some(target),
                tolerance,
            } => write!(f, "screenshot `{name}` of {target:?} matches ({tolerance})"),
            Self::Tree { of, .. } => write!(f, "tree of {of:?} matches"),
            Self::Not(inner) => write!(f, "not: {inner}"),
            Self::All(checks) => write!(f, "all of [{}]", list(checks)),
            Self::Any(checks) => write!(f, "any of [{}]", list(checks)),
            Self::Within(frames, inner) => write!(f, "within {frames} frames: {inner}"),
        }
    }
}
