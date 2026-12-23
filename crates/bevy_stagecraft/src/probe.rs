//! Reading state out of the world, for checks.

use alloc::borrow::Cow;

use bevy::{
    camera::visibility::InheritedVisibility,
    ecs::{
        component::Component,
        entity::Entity,
        hierarchy::{ChildOf, Children},
        name::Name,
        resource::Resource,
        world::World,
    },
    math::Vec2,
    picking::{hover::HoverMap, pointer::PointerId},
    text::{EditableText, InlineBox, TextSpan},
    ui::{ComputedNode, widget::Text},
};

use crate::tooling::is_tooling;

/// A read-only view of the world handed to checks.
#[derive(Debug, Clone, Copy)]
pub struct Probe<'w> {
    world: &'w World,
}

impl<'w> Probe<'w> {
    #[must_use]
    pub const fn new(world: &'w World) -> Self {
        Self { world }
    }

    #[must_use]
    pub const fn world(&self) -> &'w World {
        self.world
    }

    /// Entities with `C`, not counting what is under [`NotUnderTest`](crate::NotUnderTest).
    #[must_use]
    pub fn count<C: Component>(&self) -> usize {
        // A component nobody has registered cannot be on any entity.
        self.world.try_query::<(Entity, &C)>().map_or(0, |query| {
            query
                .iter_manual(self.world)
                .filter(|(entity, _)| !is_tooling(self.world, *entity))
                .count()
        })
    }

    #[must_use]
    pub fn resource<R: Resource>(&self) -> Option<&'w R> {
        self.world.get_resource::<R>()
    }

    #[must_use]
    pub fn hovered(&self) -> Vec<Entity> {
        hovered_entities(self.world)
    }

    /// Whether some UI node shows exactly `text`: a text node, with its spans or
    /// its first part alone, or a text input holding it, that is not hidden and
    /// takes up room. Scrolled or clipped away text counts.
    #[must_use]
    pub fn has_text(&self, text: &str) -> bool {
        self.holding(text)
            .into_iter()
            .any(|entity| unseen(self.world, entity).is_none())
    }

    pub(crate) fn text_unseen(self, text: &str) -> Option<Unseen> {
        self.holding(text)
            .into_iter()
            .filter_map(|entity| unseen(self.world, entity))
            .min()
    }

    fn holding(self, text: &str) -> Vec<Entity> {
        let mut holding: Vec<Entity> = Vec::new();
        if let Some(query) = self.world.try_query::<(Entity, &Text)>() {
            holding.extend(
                query
                    .iter_manual(self.world)
                    .filter(|(entity, first)| {
                        first.0 == text
                            || node_text(self.world, *entity).is_some_and(|whole| whole == text)
                    })
                    .map(|(entity, _)| entity),
            );
        }
        if let Some(query) = self.world.try_query::<(Entity, &EditableText)>() {
            holding.extend(
                query
                    .iter_manual(self.world)
                    .filter(|(_, field)| field.value() == text)
                    .map(|(entity, _)| entity),
            );
        }
        holding.retain(|entity| !is_tooling(self.world, *entity));
        holding
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Unseen {
    Hidden,
    NoRoom,
}

impl Unseen {
    pub(crate) const fn words(self) -> &'static str {
        match self {
            Self::Hidden => "is hidden",
            Self::NoRoom => "takes up no room on screen",
        }
    }
}

/// The one rule of `Visible` and `Shows`.
pub(crate) fn unseen(world: &World, entity: Entity) -> Option<Unseen> {
    if world
        .get::<InheritedVisibility>(entity)
        .is_some_and(|visibility| !visibility.get())
    {
        return Some(Unseen::Hidden);
    }
    world
        .get::<ComputedNode>(entity)
        .is_some_and(|node| node.size().cmple(Vec2::ZERO).any())
        .then_some(Unseen::NoRoom)
}

/// A text node's `Text` joined with its spans, in the order Bevy lays them out.
pub(crate) fn node_text(world: &World, entity: Entity) -> Option<Cow<'_, str>> {
    let mut text = Cow::Borrowed(world.get::<Text>(entity)?.0.as_str());
    push_spans(world, entity, &mut text);
    Some(text)
}

fn push_spans(world: &World, entity: Entity, text: &mut Cow<'_, str>) {
    for child in world.get::<Children>(entity).into_iter().flatten() {
        // Bevy lays out nothing below an inline box.
        if world.get::<InlineBox>(*child).is_none()
            && let Some(span) = world.get::<TextSpan>(*child)
        {
            text.to_mut().push_str(&span.0);
            push_spans(world, *child, text);
        }
    }
}

/// A text input's text is the value typed; its label is [`label_of`].
pub(crate) fn text_of(world: &World, widget: Entity) -> String {
    if let Some(field) = world.get::<EditableText>(widget) {
        return field.value().to_string();
    }
    let mut blocks: Vec<String> = Vec::new();
    collect_text(world, widget, &mut blocks);
    blocks.join(" ")
}

/// Leaves out a text input's own value, which checks read.
pub(crate) fn label_of(world: &World, widget: Entity) -> String {
    let mut blocks: Vec<String> = Vec::new();
    if world.get::<EditableText>(widget).is_some() {
        collect_below(world, widget, &mut blocks);
    } else {
        collect_text(world, widget, &mut blocks);
    }
    blocks.join(" ")
}

fn collect_below(world: &World, entity: Entity, blocks: &mut Vec<String>) {
    if let Some(children) = world.get::<Children>(entity) {
        for child in children {
            collect_text(world, *child, blocks);
        }
    }
}

fn collect_text(world: &World, entity: Entity, blocks: &mut Vec<String>) {
    if world.get::<InlineBox>(entity).is_some() {
        // Room in the text, not text; Bevy lays out nothing below it.
        return;
    }
    let text = node_text(world, entity);
    let has_spans_read = text.is_some();
    if let Some(text) = text {
        blocks.push(text.into_owned());
    } else if let Some(editable) = world.get::<EditableText>(entity) {
        let value = editable.value().to_string();
        if !value.is_empty() {
            blocks.push(value);
        }
    } else if let Some(span) = world.get::<TextSpan>(entity) {
        match blocks.last_mut() {
            Some(last) => last.push_str(&span.0),
            None => blocks.push(span.0.clone()),
        }
    }
    if let Some(children) = world.get::<Children>(entity) {
        for child in children {
            // `node_text` has read the spans already.
            if !(has_spans_read && world.get::<TextSpan>(*child).is_some()) {
                collect_text(world, *child, blocks);
            }
        }
    }
}

pub(crate) fn hovered_entities(world: &World) -> Vec<Entity> {
    let Some(map) = world.get_resource::<HoverMap>() else {
        return Vec::new();
    };
    let Some(hits) = map.get(&PointerId::Mouse) else {
        return Vec::new();
    };
    let mut hits: Vec<_> = hits
        .iter()
        .map(|(entity, hit)| (*entity, hit.depth))
        .collect();
    // Smaller depth is nearer; ties break by entity so order never depends on hashing.
    hits.sort_by(|(a, depth_a), (b, depth_b)| depth_a.total_cmp(depth_b).then(a.cmp(b)));
    hits.into_iter().map(|(entity, _)| entity).collect()
}

pub(crate) fn check_hover(world: &World, widget: Entity, label: &str) -> Result<(), String> {
    let hovered = hovered_entities(world);
    if hovered
        .iter()
        .any(|entity| is_within(world, *entity, widget))
    {
        return Ok(());
    }
    let wanted = describe_entity(world, widget);
    Err(hovered.first().map_or_else(
        || format!("{label} ({wanted}) is not under the pointer: nothing is"),
        |covering| {
            format!(
                "{label} ({wanted}) is not under the pointer: it is covered by {}",
                describe_entity(world, *covering)
            )
        },
    ))
}

pub(crate) fn describe_entity(world: &World, entity: Entity) -> String {
    if let Some(name) = world.get::<Name>(entity) {
        return format!("`{name}`");
    }
    if let Some(text) = text_within(world, entity) {
        return format!("a node showing \"{text}\"");
    }
    format!("an unnamed node ({entity})")
}

fn text_within(world: &World, entity: Entity) -> Option<String> {
    if let Some(text) = node_text(world, entity) {
        return Some(text.into_owned());
    }
    let children = world.get::<Children>(entity)?;
    children.iter().find_map(|child| text_within(world, *child))
}

pub(crate) fn is_within(world: &World, entity: Entity, ancestor: Entity) -> bool {
    let mut current = entity;
    loop {
        if current == ancestor {
            return true;
        }
        match world.get::<ChildOf>(current) {
            Some(parent) => current = parent.parent(),
            None => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::{prelude::children, ui::widget::Text};

    use super::*;
    use crate::NotUnderTest;

    #[test]
    fn count_leaves_out_the_tooling_and_what_is_below_it() {
        let mut world = World::new();
        world.spawn(Text::new("app"));
        world.spawn((NotUnderTest, Text::new("tooling")));
        world.spawn((NotUnderTest, children![Text::new("below the tooling")]));
        assert_eq!(Probe::new(&world).count::<Text>(), 1);
    }
}
