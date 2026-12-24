//! Working out what a click landed on while recording.

use bevy::{
    ecs::{entity::Entity, hierarchy::ChildOf, world::World},
    math::Vec2,
    text::EditableText,
    ui::widget::Text,
};

use crate::{
    check::{
        pick::{node_at, target_alternatives},
        widget_of,
    },
    targets::{Target, WidgetRole},
};

/// Whether a gesture that starts at `position` has to keep its positions as they are.
pub(super) fn starts_pinned(world: &World, position: Vec2) -> bool {
    node_at(world, position).is_some_and(|hit| position_matters(world, hit))
}

/// `pinned` is for a position of a gesture that [`starts_pinned`].
pub(super) fn classify(world: &World, position: Vec2, pinned: bool) -> Target {
    let hit = node_at(world, position);
    // `target_alternatives` offers a position to `AppTarget::at`, which may move it.
    if pinned || hit.is_some_and(|hit| position_matters(world, hit)) {
        return Target::screen(position);
    }
    let subject = hit.and_then(|hit| named(world, hit));
    target_alternatives(world, subject, Some(position))
        .into_iter()
        .next()
        .unwrap_or_else(|| Target::screen(position))
}

fn position_matters(world: &World, hit: Entity) -> bool {
    let owner = widget_of(world, hit);
    role_of(world, owner).is_some_and(WidgetRole::is_positional)
        || is_in_filled_field(world, hit, owner)
}

fn named(world: &World, hit: Entity) -> Option<Entity> {
    let owner = widget_of(world, hit);
    match role_of(world, owner) {
        Some(_) => Some(owner),
        None => world.get::<Text>(hit).map(|_| hit),
    }
}

fn role_of(world: &World, entity: Entity) -> Option<WidgetRole> {
    world
        .get_entity(entity)
        .ok()
        .and_then(|entity| WidgetRole::of(&entity))
}

fn is_in_filled_field(world: &World, hit: Entity, owner: Entity) -> bool {
    core::iter::successors(Some(hit), |&node| {
        let parent = world.get::<ChildOf>(node).filter(|_| node != owner);
        parent.map(ChildOf::parent)
    })
    .any(|node| {
        world
            .get::<EditableText>(node)
            .is_some_and(|field| !field.value().to_string().is_empty())
    })
}
