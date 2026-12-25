//! Actionability, as Playwright's auto-waiting decides it: a target must exist, be visible,
//! be stable, be enabled (for a press) and receive the pointer.
//!
//! Positions name no widget, so none of this applies. Stability counts frames, never time.

use bevy::{
    camera::visibility::InheritedVisibility,
    color::Alpha,
    ecs::{entity::Entity, hierarchy::ChildOf, query::With, world::World},
    math::Vec2,
    picking::Pickable,
    ui::{
        BackgroundColor, BackgroundGradient, CalculatedClip, ComputedNode, ComputedUiTargetCamera,
        InteractionDisabled, UiGlobalTransform, UiStack,
        widget::{ImageNode, Text},
    },
    window::{PrimaryWindow, Window},
};

use super::{
    Action, Detail, Lookup, NotActionable, PointerSpace, ResolvedTarget, Sighting, Target,
    is_tooling, locate_with,
};
use crate::{
    probe::{describe_entity, is_within},
    wording::target_words,
};

/// One second at 60 frames per second.
pub const DEFAULT_ACTION_TIMEOUT: u16 = 60;

pub(super) fn actionable(
    world: &World,
    target: &Target,
    action: Action,
    detail: Detail,
) -> Result<ResolvedTarget, NotActionable> {
    let resolved = find(world, target, detail)?;
    let Some(widget) = resolved.widget else {
        return Ok(resolved);
    };
    let label = target_words(world, target);
    shown(world, widget, &label)?;
    in_view(world, widget, resolved.position).map_err(|why| {
        let hint = if why == CLIPPED {
            " (a `ScrollIntoView` step scrolls to it)"
        } else {
            ""
        };
        not_visible(&label, &format!("{why}{hint}"))
    })?;
    stable(world, widget, &label)?;
    if action == Action::Press {
        enabled(world, widget, &label)?;
    }
    receives_pointer(world, widget, resolved.position, &label)?;
    Ok(resolved)
}

pub(super) fn pressable(
    world: &World,
    widget: Entity,
    at: Vec2,
    label: &str,
) -> Result<(), NotActionable> {
    if world.get_entity(widget).is_err() {
        return Err(NotActionable::Never(format!(
            "{label} is gone: it was despawned after the pointer moved to it"
        )));
    }
    enabled(world, widget, label)?;
    receives_pointer(world, widget, at, label)
}

pub(super) fn find(
    world: &World,
    target: &Target,
    detail: Detail,
) -> Result<ResolvedTarget, NotActionable> {
    match target {
        Target::Screen(position) => Ok(ResolvedTarget::at(*position)),
        Target::World(position) => {
            super::resolve_world(world, *position).map_err(NotActionable::Never)
        }
        Target::App(value) => value
            .resolve(world)
            .map_err(NotActionable::Never)?
            .map_err(NotActionable::Yet),
        Target::Text(_)
        | Target::TextLike(_)
        | Target::Component(_)
        | Target::Name(_)
        | Target::Role { .. }
        | Target::Within(..)
        | Target::Nth(..) => match locate_with(world, target, detail) {
            Lookup::Found(node) => super::resolve_node(world, target, node),
            Lookup::Missing(message) => Err(NotActionable::Yet(message)),
            Lookup::Ambiguous(message) | Lookup::NotANode(message) => {
                Err(NotActionable::Never(message))
            }
        },
    }
}

const CLIPPED: &str = "its middle is clipped away";

fn not_visible(label: &str, why: &str) -> NotActionable {
    NotActionable::Yet(format!("{label} is not visible: {why}"))
}

/// A `forced` sighting asks only that the target names a widget.
pub(super) fn sight(
    world: &World,
    target: &Target,
    detail: Detail,
    forced: bool,
) -> Result<Sighting, NotActionable> {
    let found = find(world, target, detail)?;
    let label = target_words(world, target);
    let Some(widget) = found.widget else {
        return Err(NotActionable::Never(format!(
            "{label} names no widget to scroll to"
        )));
    };
    let out_of_view = if forced {
        None
    } else {
        shown(world, widget, &label)?;
        in_view(world, widget, found.position)
            .err()
            .map(|why| format!("{label} is not visible: {why}"))
    };
    Ok(Sighting {
        found,
        widget,
        out_of_view,
    })
}

/// What no scrolling would change.
fn shown(world: &World, widget: Entity, label: &str) -> Result<(), NotActionable> {
    if world
        .get::<InheritedVisibility>(widget)
        .is_some_and(|visibility| !visibility.get())
    {
        return Err(not_visible(label, "it is hidden"));
    }
    let Some(node) = world.get::<ComputedNode>(widget) else {
        return Err(not_visible(label, "it has not been laid out yet"));
    };
    if node.size().cmple(Vec2::ZERO).any() {
        return Err(not_visible(label, "it takes up no room on screen"));
    }
    Ok(())
}

/// Why the middle of the widget, `at`, cannot be seen.
fn in_view(world: &World, widget: Entity, at: Vec2) -> Result<(), &'static str> {
    let Some(node) = world.get::<ComputedNode>(widget) else {
        return Ok(());
    };
    let space = PointerSpace::of(world, widget, node);
    if world
        .get::<CalculatedClip>(widget)
        .is_some_and(|clip| !clip.contains_point(space.to_layout(at)))
    {
        return Err(CLIPPED);
    }
    let window = world
        .try_query_filtered::<&Window, With<PrimaryWindow>>()
        .and_then(|query| query.iter_manual(world).next().map(Window::size));
    if let Some(size) = window
        && (at.cmplt(Vec2::ZERO).any() || at.cmpge(size).any())
    {
        return Err("its middle lies outside the window");
    }
    if !space.in_viewport(at) {
        return Err("its middle lies outside its camera's viewport");
    }
    Ok(())
}

/// Change detection says whether the widget moved. The last frame is everything since the
/// player's own system last ran.
pub(super) fn stable(world: &World, widget: Entity, label: &str) -> Result<(), NotActionable> {
    let Ok(entity) = world.get_entity(widget) else {
        return Err(NotActionable::Yet(format!("{label} is gone")));
    };
    let (last_run, this_run) = (world.last_change_tick(), world.read_change_tick());
    let moved = entity
        .get_change_ticks::<ComputedNode>()
        .is_some_and(|ticks| ticks.is_changed(last_run, this_run))
        || entity
            .get_change_ticks::<UiGlobalTransform>()
            .is_some_and(|ticks| ticks.is_changed(last_run, this_run));
    if moved {
        Err(NotActionable::Yet(format!(
            "{label} is not stable: it moved or changed size during the last frame"
        )))
    } else {
        Ok(())
    }
}

fn enabled(world: &World, widget: Entity, label: &str) -> Result<(), NotActionable> {
    let Some(by) = disabled_by(world, widget) else {
        return Ok(());
    };
    let message = disabled_above(world, widget, by).map_or_else(
        || format!("{label} is disabled"),
        |why| format!("{label} is disabled: {why}"),
    );
    Err(NotActionable::Yet(message))
}

/// Ancestors count: an app that disables a whole panel means everything in it.
pub(super) fn disabled_by(world: &World, widget: Entity) -> Option<Entity> {
    let mut current = widget;
    loop {
        if world.get::<InteractionDisabled>(current).is_some() {
            return Some(current);
        }
        current = world.get::<ChildOf>(current)?.parent();
    }
}

pub(super) fn disabled_above(world: &World, widget: Entity, by: Entity) -> Option<String> {
    (by != widget).then(|| format!("{} above it is", describe_entity(world, by)))
}

/// Walks the UI stack front to back as Bevy's UI picking does, honoring
/// `Pickable::should_block_lower`.
fn receives_pointer(
    world: &World,
    widget: Entity,
    at: Vec2,
    label: &str,
) -> Result<(), NotActionable> {
    let Some(stack) = world.get_resource::<UiStack>() else {
        return Ok(());
    };
    let widget = stacked(world, stack, widget);
    let camera = camera_of(world, widget);
    for node in stack.uinodes.iter().rev().copied() {
        if !is_hit(world, node, at) || camera_of(world, node) != camera {
            continue;
        }
        let pickable = world.get::<Pickable>(node).copied().unwrap_or_default();
        let ours = is_within(world, node, widget);
        if ours && pickable.is_hoverable {
            return Ok(());
        }
        if pickable.should_block_lower {
            return Err(NotActionable::Yet(if ours {
                format!(
                    "{label} does not receive the pointer: a part of it that ignores the pointer blocks it"
                )
            } else {
                format!(
                    "{label} does not receive the pointer: it is covered by {}",
                    describe_entity(world, node)
                )
            }));
        }
    }
    Err(NotActionable::Yet(format!(
        "{label} does not receive the pointer: nothing at its middle takes it"
    )))
}

/// Asks what the person sees, not what the pointer reaches: a popup that lets the pointer
/// through still covers. Nodes that paint nothing cover nothing, or an empty full-window
/// container would cover the whole UI.
pub(super) fn painted_topmost(world: &World, widget: Entity) -> Result<(), String> {
    let (Some(computed), Some(transform)) = (
        world.get::<ComputedNode>(widget),
        world.get::<UiGlobalTransform>(widget),
    ) else {
        return Err("it has not been laid out yet".into());
    };
    let Some(stack) = world.get_resource::<UiStack>() else {
        return Err("the UI has not been stacked yet".into());
    };
    let at = PointerSpace::of(world, widget, computed).to_window(transform.affine().translation);
    let widget = stacked(world, stack, widget);
    let camera = camera_of(world, widget);
    for node in stack.uinodes.iter().rev().copied() {
        if !is_hit(world, node, at) || camera_of(world, node) != camera {
            continue;
        }
        if is_within(world, node, widget) {
            return Ok(());
        }
        if paints(world, node) {
            return Err(format!("it is covered by {}", describe_entity(world, node)));
        }
    }
    Err("nothing is drawn at its middle (it is hidden, clipped or outside the window)".into())
}

/// Without Bevy's `ghost_nodes` feature the UI stack holds nodes without a `Node` (a
/// `ScrollbarThumb`); with it, ask about the nearest entity above that the stack holds.
fn stacked(world: &World, stack: &UiStack, widget: Entity) -> Entity {
    let mut current = widget;
    loop {
        if stack.uinodes.contains(&current) {
            return current;
        }
        match world.get::<ChildOf>(current) {
            Some(parent) => current = parent.parent(),
            None => return widget,
        }
    }
}

/// A gradient counts however transparent: only its presence is looked at. Borders and
/// shadows are left out.
fn paints(world: &World, node: Entity) -> bool {
    world
        .get::<BackgroundColor>(node)
        .is_some_and(|background| background.0.alpha() > 0.0)
        || world
            .get::<BackgroundGradient>(node)
            .is_some_and(|gradient| !gradient.0.is_empty())
        || world.get::<ImageNode>(node).is_some()
        || world.get::<Text>(node).is_some()
}

fn camera_of(world: &World, node: Entity) -> Option<Entity> {
    world
        .get::<ComputedUiTargetCamera>(node)
        .and_then(ComputedUiTargetCamera::get)
}

fn is_hit(world: &World, node: Entity, at: Vec2) -> bool {
    let (Some(computed), Some(transform)) = (
        world.get::<ComputedNode>(node),
        world.get::<UiGlobalTransform>(node),
    ) else {
        return false;
    };
    if computed.size() == Vec2::ZERO
        || world
            .get::<InheritedVisibility>(node)
            .is_some_and(|visibility| !visibility.get())
    {
        return false;
    }
    let space = PointerSpace::of(world, node, computed);
    let point = space.to_layout(at);
    space.in_viewport(at)
        && computed.contains_point(*transform, point)
        && world
            .get::<CalculatedClip>(node)
            .is_none_or(|clip| clip.contains_point(point))
        && !is_tooling(world, node)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_missing_from_the_ui_stack_stands_in_as_its_nearest_stacked_ancestor() {
        // Bevy's `ghost_nodes` feature leaves a node without a `Node` out of
        // the stack; building that stack by hand reaches the same case.
        let mut world = World::new();
        let root = world.spawn_empty().id();
        let child = world.spawn(ChildOf(root)).id();
        let grandchild = world.spawn(ChildOf(child)).id();
        let orphan = world.spawn_empty().id();
        let mut stack = UiStack::default();
        stack.uinodes.push(root);
        assert_eq!(stacked(&world, &stack, root), root);
        assert_eq!(stacked(&world, &stack, grandchild), root);
        assert_eq!(stacked(&world, &stack, orphan), orphan);
    }
}
