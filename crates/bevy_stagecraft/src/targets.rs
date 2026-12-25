//! Targets: where a step acts, turned into pixels on the frame a step uses them.
//!
//! A locator is strict: several matches are `Lookup::Ambiguous`, none is `Lookup::Missing`.

mod actionable;
mod locate;
mod role;

use core::fmt;

use bevy::{
    camera::Camera,
    ecs::{component::Component, entity::Entity, hierarchy::ChildOf, world::World},
    math::{Rect, UVec2, Vec2, Vec3},
    reflect::{
        GetTypeRegistration, Reflect, ReflectDeserialize, ReflectSerialize, TypePath, TypeRegistry,
    },
    transform::components::GlobalTransform,
    ui::{ComputedNode, ComputedUiTargetCamera, Node, UiGlobalTransform},
    ui_widgets::Button,
};
use serde::{Deserialize, Serialize, de::Error as _};

pub use self::actionable::DEFAULT_ACTION_TIMEOUT;
pub use self::role::WidgetRole;
pub use crate::tooling::NotUnderTest;
pub(crate) use crate::tooling::is_tooling;
use crate::{
    check::TextMatch,
    extension::{AppTarget, AppTargetValue, AppValue, NO_CUSTOM_TARGET},
    probe::describe_entity,
    problem::Problem,
    type_lookup::check_component_type,
    wording::target_words,
};

/// Where a step acts: a position, or a widget named the way Playwright's locators do.
///
/// A target that matches several widgets fails and lists them, even inside `Not(..)` or
/// `Any(..)`, unless wrapped in [`Target::Nth`].
///
/// ```ron
/// MoveTo(Component("PauseButton")),
/// MoveTo(TextLike(StartsWith("Inbox"))),
/// MoveTo(Name("pause")),
/// MoveTo(Role(role: Button, label: "Pause")),
/// MoveTo(Within(Component("Dialog"), Text("OK"))),
/// MoveTo(Nth(1, Role(role: Button, label: "Delete"))),
/// ```
#[derive(Clone, PartialEq, Serialize, Reflect)]
#[reflect(opaque)]
#[reflect(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Target {
    Screen(Vec2),
    Text(String),
    TextLike(TextMatch),
    World(Vec3),
    App(AppTargetValue),
    /// By short type path, or the full one where the short one is shared. Checked when the
    /// script loads.
    Component(String),
    Name(String),
    /// `label` is every text node at or below the widget joined by spaces; `None` matches any.
    Role {
        role: WidgetRole,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Within(Box<Self>, Box<Self>),
    /// Counts from 0 in document order (depth first, roots by `Entity`), not layout or
    /// `UiStack` order. Inside [`Self::Within`], counts only the matches below the outer one.
    Nth(usize, Box<Self>),
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Screen(position) => f.debug_tuple("Screen").field(position).finish(),
            Self::Text(text) => f.debug_tuple("Text").field(text).finish(),
            Self::TextLike(matching) => f.debug_tuple("TextLike").field(matching).finish(),
            Self::World(position) => f.debug_tuple("World").field(position).finish(),
            Self::App(value) => f.debug_tuple("App").field(value).finish(),
            Self::Component(name) => f.debug_tuple("Component").field(name).finish(),
            Self::Name(name) => f.debug_tuple("Name").field(name).finish(),
            Self::Role { role, label: None } => write!(f, "Role(role: {role:?})"),
            Self::Role {
                role,
                label: Some(label),
            } => write!(f, "Role(role: {role:?}, label: {label:?})"),
            Self::Within(outer, inner) => {
                f.debug_tuple("Within").field(outer).field(inner).finish()
            }
            Self::Nth(index, inner) => f.debug_tuple("Nth").field(index).field(inner).finish(),
        }
    }
}

#[derive(Deserialize)]
#[serde(remote = "Target", rename = "Target", deny_unknown_fields)]
enum Written {
    Screen(Vec2),
    Text(String),
    TextLike(TextMatch),
    World(Vec3),
    App(AppTargetValue),
    Component(String),
    Name(String),
    Role {
        role: WidgetRole,
        #[serde(default)]
        label: Option<String>,
    },
    Within(Box<Target>, Box<Target>),
    Nth(usize, Box<Target>),
}

/// Refuses the old `Custom(..)` form with a hint to write `App(..)`.
impl<'de> Deserialize<'de> for Target {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Written::deserialize(deserializer).map_err(|error| {
            let message = error.to_string();
            if message.contains("variant named `Custom`") && !message.contains(NO_CUSTOM_TARGET) {
                D::Error::custom(format!("{message}: {NO_CUSTOM_TARGET}"))
            } else {
                error
            }
        })
    }
}

impl Target {
    #[must_use]
    pub const fn screen(position: Vec2) -> Self {
        Self::Screen(position)
    }

    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    #[must_use]
    pub const fn text_like(matching: TextMatch) -> Self {
        Self::TextLike(matching)
    }

    #[must_use]
    pub const fn world(position: Vec3) -> Self {
        Self::World(position)
    }

    #[must_use]
    pub fn app<T: AppTarget + Reflect + GetTypeRegistration + TypePath>(target: T) -> Self {
        Self::App(AppValue::of(target))
    }

    /// Writes the short type path; use `Target::Component` with the full one where it is shared.
    #[must_use]
    pub fn component<C: Component + TypePath>() -> Self {
        Self::Component(C::short_type_path().to_owned())
    }

    #[must_use]
    pub fn name(name: impl Into<String>) -> Self {
        Self::Name(name.into())
    }

    #[must_use]
    pub fn role(role: WidgetRole, label: impl Into<String>) -> Self {
        Self::Role {
            role,
            label: Some(label.into()),
        }
    }

    #[must_use]
    pub const fn of_role(role: WidgetRole) -> Self {
        Self::Role { role, label: None }
    }

    #[must_use]
    pub fn within(outer: Self, inner: Self) -> Self {
        Self::Within(Box::new(outer), Box::new(inner))
    }

    #[must_use]
    pub fn nth(index: usize, target: Self) -> Self {
        Self::Nth(index, Box::new(target))
    }

    /// A point, which names no widget.
    pub(crate) const fn is_position(&self) -> bool {
        match self {
            Self::Screen(_) | Self::World(_) => true,
            Self::Text(_)
            | Self::TextLike(_)
            | Self::App(_)
            | Self::Component(_)
            | Self::Name(_)
            | Self::Role { .. }
            | Self::Within(..)
            | Self::Nth(..) => false,
        }
    }

    /// Refuses a position inside `Within(..)` or `Nth(..)`: it names no widget to narrow down.
    pub(crate) fn type_against(&mut self, types: &TypeRegistry) -> Result<(), Problem> {
        match self {
            Self::App(value) => value.type_against(types),
            Self::Component(name) => check_component_type(types, name),
            Self::Within(outer, inner) => {
                outer.type_against_nested(types, "Within")?;
                inner.type_against_nested(types, "Within")
            }
            Self::Nth(_, inner) => inner.type_against_nested(types, "Nth"),
            Self::Screen(_)
            | Self::Text(_)
            | Self::TextLike(_)
            | Self::World(_)
            | Self::Name(_)
            | Self::Role { .. } => Ok(()),
        }
    }

    fn type_against_nested(&mut self, types: &TypeRegistry, wrapper: &str) -> Result<(), Problem> {
        if self.is_position() {
            return Err(Problem::Other(format!(
                "`{wrapper}(..)` narrows down targets that name widgets, and {self:?} is a position"
            )));
        }
        self.type_against(types)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Lookup {
    Found(Entity),
    Missing(String),
    /// A check cannot hold or fail on it, not even inside `Not(..)` or `Any(..)`: the target
    /// is the mistake.
    Ambiguous(String),
    NotANode(String),
}

/// Whether the caller shows the message of a miss, which costs far more than the miss itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Detail {
    Full,
    /// A miss that is only waited on has an empty message.
    Omitted,
}

pub(crate) fn locate(world: &World, target: &Target) -> Lookup {
    locate_with(world, target, Detail::Full)
}

pub(crate) fn locate_with(world: &World, target: &Target, detail: Detail) -> Lookup {
    locate::locate(world, target, detail)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Point,
    Press,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NotActionable {
    Yet(String),
    /// The target itself is the mistake, so the step fails at once.
    Never(String),
}

pub(crate) fn actionable(
    world: &World,
    target: &Target,
    action: Action,
    detail: Detail,
) -> Result<ResolvedTarget, NotActionable> {
    actionable::actionable(world, target, action, detail)
}

/// A widget a scroll can be aimed at, and why its middle cannot be seen, if it cannot.
#[derive(Debug)]
pub(crate) struct Sighting {
    pub found: ResolvedTarget,
    pub widget: Entity,
    pub out_of_view: Option<String>,
}

pub(crate) fn sight(
    world: &World,
    target: &Target,
    detail: Detail,
    forced: bool,
) -> Result<Sighting, NotActionable> {
    actionable::sight(world, target, detail, forced)
}

pub(crate) fn stable(world: &World, widget: Entity, label: &str) -> Result<(), NotActionable> {
    actionable::stable(world, widget, label)
}

pub(crate) fn pressable(
    world: &World,
    widget: Entity,
    at: Vec2,
    label: &str,
) -> Result<(), NotActionable> {
    actionable::pressable(world, widget, at, label)
}

pub(crate) fn painted_topmost(world: &World, widget: Entity) -> Result<(), String> {
    actionable::painted_topmost(world, widget)
}

pub(crate) fn disabled_by(world: &World, widget: Entity) -> Option<Entity> {
    actionable::disabled_by(world, widget)
}

pub(crate) fn disabled_above(world: &World, widget: Entity, by: Entity) -> Option<String> {
    actionable::disabled_above(world, widget, by)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedTarget {
    pub position: Vec2,
    /// When set, the player checks after moving that the widget or a descendant is under the
    /// pointer.
    pub widget: Option<Entity>,
}

impl ResolvedTarget {
    #[must_use]
    pub const fn at(position: Vec2) -> Self {
        Self {
            position,
            widget: None,
        }
    }

    #[must_use]
    pub const fn on_widget(position: Vec2, widget: Entity) -> Self {
        Self {
            position,
            widget: Some(widget),
        }
    }
}

/// # Errors
///
/// Why the target cannot be found now: no match, several matches, or not a laid-out UI node.
pub fn resolve(world: &World, target: &Target) -> Result<ResolvedTarget, String> {
    find(world, target, Detail::Full)
        .map_err(|(NotActionable::Yet(message) | NotActionable::Never(message))| message)
}

pub(crate) fn find(
    world: &World,
    target: &Target,
    detail: Detail,
) -> Result<ResolvedTarget, NotActionable> {
    actionable::find(world, target, detail)
}

/// The entity `target` names, which need not be a UI node: a bare entity holding a component
/// or `Name` is found too.
///
/// Parentless roots are counted in `Entity` order, so `Nth(..)` over bare entities is
/// predictable only when they share a parent.
///
/// # Errors
///
/// Why the target is not found: no match, or several.
pub fn entity_of(world: &World, target: &Target) -> Result<Entity, String> {
    match locate(world, target) {
        Lookup::Found(entity) => Ok(entity),
        Lookup::Missing(message) | Lookup::Ambiguous(message) | Lookup::NotANode(message) => {
            Err(message)
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PointerSpace {
    scale: f32,
    viewport: Option<Rect>,
}

impl PointerSpace {
    pub(crate) fn new(camera: Option<&Camera>, node: &ComputedNode) -> Self {
        // `inverse_scale_factor` includes `UiScale`, which pointer positions do not.
        Self::with_fallback_scale(camera, node.inverse_scale_factor.recip())
    }

    pub(crate) fn with_fallback_scale(camera: Option<&Camera>, scale: f32) -> Self {
        Self {
            scale: camera
                .and_then(Camera::target_scaling_factor)
                .unwrap_or(scale),
            viewport: camera
                .and_then(Camera::physical_viewport_rect)
                .map(|rect| rect.as_rect()),
        }
    }

    pub(crate) fn of(world: &World, entity: Entity, node: &ComputedNode) -> Self {
        let camera = world
            .get::<ComputedUiTargetCamera>(entity)
            .and_then(ComputedUiTargetCamera::get)
            .and_then(|camera| world.get::<Camera>(camera));
        Self::new(camera, node)
    }

    fn origin(self) -> Vec2 {
        self.viewport.map_or(Vec2::ZERO, |viewport| viewport.min)
    }

    /// From physical pixels of the viewport, as `UiGlobalTransform` is, to the window's logical
    /// pixels.
    pub(crate) fn to_window(self, layout: Vec2) -> Vec2 {
        (layout + self.origin()) / self.scale
    }

    pub(crate) fn to_layout(self, window: Vec2) -> Vec2 {
        window * self.scale - self.origin()
    }

    /// The `Val::Px` of a root node that draws at `window`.
    pub(crate) fn to_val(self, window: Vec2, ui_scale: f32) -> Vec2 {
        self.to_layout(window) / (self.scale * ui_scale)
    }

    pub(crate) fn window_size(self, layout: Vec2) -> Vec2 {
        layout / self.scale
    }

    pub(crate) fn layout_size(self, window: Vec2) -> Vec2 {
        window * self.scale
    }

    /// From a rectangle in physical pixels of the viewport to the part of it the viewport
    /// shows, in physical pixels of the render target.
    pub(crate) fn to_target(self, left_top: UVec2, size: UVec2) -> (UVec2, UVec2) {
        let Some(viewport) = self.viewport.map(|viewport| viewport.as_urect()) else {
            return (left_top, size);
        };
        let low = viewport.min.saturating_add(left_top);
        let high = low.saturating_add(size).min(viewport.max);
        let low = low.min(viewport.max);
        (low, high - low)
    }

    /// Picking skips a pointer outside the camera's viewport.
    pub(crate) fn in_viewport(self, window: Vec2) -> bool {
        self.viewport
            .is_none_or(|viewport| viewport.contains(window * self.scale))
    }
}

fn resolve_node(
    world: &World,
    target: &Target,
    node: Entity,
) -> Result<ResolvedTarget, NotActionable> {
    // Hit the button around a label, not the label.
    let widget = enclosing_button(world, node).unwrap_or(node);
    // `Name`, `Component` and `Role` can match entities no layout places, such as a camera.
    require_ui_node(world, target, widget).map_err(NotActionable::Never)?;
    let (Some(computed), Some(transform)) = (
        world.get::<ComputedNode>(widget),
        world.get::<UiGlobalTransform>(widget),
    ) else {
        return Err(NotActionable::Yet(format!(
            "{} has not been laid out yet",
            target_words(world, target)
        )));
    };
    let position =
        PointerSpace::of(world, widget, computed).to_window(transform.affine().translation);
    Ok(ResolvedTarget::on_widget(position, widget))
}

pub(crate) fn require_ui_node(
    world: &World,
    target: &Target,
    entity: Entity,
) -> Result<(), String> {
    if is_ui_node(world, entity) {
        Ok(())
    } else {
        Err(format!(
            "{} names {} ({entity}), which is not a UI node",
            target_words(world, target),
            describe_entity(world, entity)
        ))
    }
}

/// A `ScrollbarThumb` has a `ComputedNode` and transform but no `Node`: adding one would make it
/// and its `Scrollbar` overwrite each other every frame.
pub(crate) fn is_ui_node(world: &World, entity: Entity) -> bool {
    world.get::<Node>(entity).is_some()
        || (world.get::<ComputedNode>(entity).is_some()
            && world.get::<UiGlobalTransform>(entity).is_some())
}

pub(crate) fn enclosing_button(world: &World, entity: Entity) -> Option<Entity> {
    let mut current = entity;
    loop {
        if world.get::<Button>(current).is_some() {
            return Some(current);
        }
        current = world.get::<ChildOf>(current)?.parent();
    }
}

fn resolve_world(world: &World, position: Vec3) -> Result<ResolvedTarget, String> {
    let mut cameras: Vec<_> = world
        .try_query::<(Entity, &Camera, &GlobalTransform)>()
        .map_or_default(|query| {
            query
                .iter_manual(world)
                .filter(|(entity, camera, _)| camera.is_active && !is_tooling(world, *entity))
                .map(|(entity, camera, transform)| (camera.order, entity, camera, *transform))
                .collect()
        });
    cameras.sort_by_key(|(order, entity, _, _)| (*order, *entity));
    let Some((_, _, camera, transform)) = cameras.first() else {
        return Err("there is no active camera to project a world target through".into());
    };
    camera
        .world_to_viewport(transform, position)
        .map(ResolvedTarget::at)
        .map_err(|error| format!("cannot project {position} to the screen: {error}"))
}
