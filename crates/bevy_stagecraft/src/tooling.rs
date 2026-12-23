//! What marks the tooling's own entities, below both the lookups and the probe.

#![expect(
    clippy::redundant_pub_crate,
    reason = "`unreachable_pub` forbids `pub` here"
)]

use bevy::ecs::{component::Component, entity::Entity, hierarchy::ChildOf, world::World};

/// Marks UI and cameras that belong to the tooling, not the app under test; lookups skip it
/// and anything below it.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct NotUnderTest;

pub(crate) fn is_tooling(world: &World, entity: Entity) -> bool {
    let mut current = entity;
    loop {
        if world.get::<NotUnderTest>(current).is_some() {
            return true;
        }
        match world.get::<ChildOf>(current) {
            Some(parent) => current = parent.parent(),
            None => return false,
        }
    }
}
