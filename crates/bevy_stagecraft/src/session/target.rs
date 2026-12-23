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

pub(super) fn classify(world: &World, position: Vec2) -> Target {
    let subject = node_at(world, position).and_then(|hit| clicked(world, hit));
    target_alternatives(world, subject, Some(position))
        .into_iter()
        .next()
        .unwrap_or_else(|| Target::screen(position))
}

/// `None` keeps the click's position: a slider, a field that holds text, or a non-text node.
fn clicked(world: &World, hit: Entity) -> Option<Entity> {
    let owner = widget_of(world, hit);
    if is_in_filled_field(world, hit, owner) {
        return None;
    }
    let role = world
        .get_entity(owner)
        .ok()
        .and_then(|entity| WidgetRole::of(&entity));
    match role {
        Some(role) if !role.is_positional() => Some(owner),
        _ => world.get::<Text>(hit).map(|_| hit),
    }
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
