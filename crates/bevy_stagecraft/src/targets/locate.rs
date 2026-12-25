//! Strict lookup: a target that matches several nodes names none.
//!
//! Match lists are in document order, never hash order, so `Target::Nth` counts as the UI reads.

use alloc::borrow::Cow;

use bevy::{
    ecs::{
        entity::Entity,
        hierarchy::{ChildOf, Children},
        name::Name,
        world::{EntityRef, World},
    },
    ui::{ComputedNode, UiGlobalTransform, widget::Text},
};

use super::{Detail, Lookup, PointerSpace, Target, is_tooling};
use crate::{
    check::TextMatch,
    probe::{describe_entity, label_of, node_text},
    type_lookup::{close_names, component_id},
    wording::target_words,
};

const MESSAGE_PRECISION: f32 = 10.0;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Matches {
    Nodes(Vec<Entity>),
    Missing(String),
    NotANode(String),
}

pub(super) fn locate(world: &World, target: &Target, detail: Detail) -> Lookup {
    match matches(world, target, detail) {
        Matches::Nodes(nodes) => match nodes.as_slice() {
            [one] => Lookup::Found(*one),
            [] => Lookup::Missing(missing(world, target, detail)),
            several => Lookup::Ambiguous(ambiguous(world, target, several)),
        },
        Matches::Missing(message) => Lookup::Missing(message),
        Matches::NotANode(message) => Lookup::NotANode(message),
    }
}

fn matches(world: &World, target: &Target, detail: Detail) -> Matches {
    matches_among(world, target, detail, &|_| true)
}

/// `among` narrows the matches before a `Text` prefers whole texts to first parts.
fn matches_among(
    world: &World,
    target: &Target,
    detail: Detail,
    among: &dyn Fn(Entity) -> bool,
) -> Matches {
    let found = match target {
        Target::Screen(_) | Target::World(_) => Matches::NotANode(position_named(world, target)),
        Target::App(value) => match value.resolve(world) {
            Ok(Ok(resolved)) => resolved.widget.map_or_else(
                || Matches::NotANode(position_named(world, target)),
                |widget| Matches::Nodes(vec![widget]),
            ),
            Ok(Err(message)) => Matches::Missing(message),
            Err(panicked) => Matches::NotANode(panicked),
        },
        Target::Text(text) => Matches::Nodes(showing(world, among, |shown| shown == text)),
        Target::TextLike(matching) => {
            Matches::Nodes(showing(world, among, |shown| matching.matches(shown)))
        }
        Target::Name(name) => Matches::Nodes(app_nodes(world, |entity| {
            entity
                .get::<Name>()
                .is_some_and(|named| named.as_str() == name)
        })),
        Target::Role { role, label } => Matches::Nodes(app_nodes(world, |entity| {
            role.fits(entity)
                && label
                    .as_ref()
                    .is_none_or(|label| label_of(world, entity.id()) == *label)
        })),
        Target::Component(name) => match component_id(world, name) {
            Ok(Some(id)) => Matches::Nodes(app_nodes(world, |entity| entity.contains_id(id))),
            // A type never used as a component is on no entity.
            Ok(None) => Matches::Nodes(Vec::new()),
            Err(message) => Matches::NotANode(message),
        },
        Target::Within(outer, inner) => {
            let outers = match matches(world, outer, detail) {
                Matches::Nodes(nodes) if nodes.is_empty() => {
                    return Matches::Missing(missing(world, outer, detail));
                }
                Matches::Nodes(nodes) => nodes,
                other => return other,
            };
            matches_among(world, inner, detail, &|node| {
                among(node) && outers.iter().any(|outer| is_below(world, node, *outer))
            })
        }
        Target::Nth(index, inner) => match matches_among(world, inner, detail, among) {
            Matches::Nodes(nodes) => {
                Matches::Nodes(nodes.get(*index).copied().into_iter().collect())
            }
            other => other,
        },
    };
    match found {
        Matches::Nodes(mut nodes) => {
            nodes.retain(|node| among(*node));
            Matches::Nodes(nodes)
        }
        other => other,
    }
}

/// The nodes whose whole text is wanted, else those whose first part is.
fn showing(
    world: &World,
    among: &dyn Fn(Entity) -> bool,
    wanted: impl Fn(&str) -> bool,
) -> Vec<Entity> {
    let whole = app_nodes(world, |entity| {
        among(entity.id()) && node_text(world, entity.id()).is_some_and(|shown| wanted(&shown))
    });
    if !whole.is_empty() {
        return whole;
    }
    app_nodes(world, |entity| {
        among(entity.id()) && entity.get::<Text>().is_some_and(|first| wanted(&first.0))
    })
}

fn position_named(world: &World, target: &Target) -> String {
    format!(
        "{} is a position, not a widget",
        target_words(world, target)
    )
}

fn missing(world: &World, target: &Target, detail: Detail) -> String {
    match detail {
        Detail::Full => nothing_matches(world, target),
        Detail::Omitted => String::new(),
    }
}

fn count_of(count: usize) -> String {
    if count == 1 {
        "1 widget".to_owned()
    } else {
        format!("{count} widgets")
    }
}

fn counted_matching(count: usize) -> String {
    let verb = if count == 1 { "matches" } else { "match" };
    format!("{} {verb}", count_of(count))
}

fn app_nodes(world: &World, keep: impl Fn(&EntityRef<'_>) -> bool) -> Vec<Entity> {
    let mut found: Vec<Entity> = world.try_query::<EntityRef>().map_or_default(|query| {
        query
            .iter_manual(world)
            .filter(|entity| keep(entity) && !is_tooling(world, entity.id()))
            .map(|entity| entity.id())
            .collect()
    });
    in_document_order(world, &mut found);
    found
}

fn in_document_order(world: &World, entities: &mut [Entity]) {
    entities.sort_by_cached_key(|entity| tree_key(world, *entity));
}

fn tree_key(world: &World, entity: Entity) -> (Entity, Vec<usize>) {
    let mut indices = Vec::new();
    let mut current = entity;
    while let Some(parent) = world.get::<ChildOf>(current) {
        let parent = parent.parent();
        let index = world
            .get::<Children>(parent)
            .and_then(|children| children.iter().position(|child| *child == current))
            .unwrap_or(usize::MAX);
        indices.push(index);
        current = parent;
    }
    indices.reverse();
    (current, indices)
}

fn is_below(world: &World, entity: Entity, ancestor: Entity) -> bool {
    let mut current = entity;
    while let Some(parent) = world.get::<ChildOf>(current) {
        current = parent.parent();
        if current == ancestor {
            return true;
        }
    }
    false
}

fn nothing_matches(world: &World, target: &Target) -> String {
    match target {
        Target::Text(text) => format!(
            "no widget shows \"{text}\"{}",
            did_you_mean_quoted(text, &shown_texts(world))
        ),
        Target::TextLike(matching) => {
            let (TextMatch::Exact(text) | TextMatch::Contains(text) | TextMatch::StartsWith(text)) =
                matching;
            format!(
                "no widget shows a text that {matching}{}",
                did_you_mean_quoted(text, &shown_texts(world))
            )
        }
        Target::Name(name) => {
            let names = app_values(world, |entity| {
                entity.get::<Name>().map(|n| n.as_str().to_owned())
            });
            format!(
                "no entity is named \"{name}\"{}",
                did_you_mean_quoted(name, &names)
            )
        }
        Target::Role {
            role,
            label: Some(label),
        } => {
            let labels = app_values(world, |entity| {
                role.fits(entity)
                    .then(|| label_of(world, entity.id()))
                    .filter(|text| !text.is_empty())
            });
            format!(
                "no {role:?} is labeled \"{label}\"{}",
                did_you_mean_quoted(label, &labels)
            )
        }
        Target::Role { role, label: None } => format!("there is no {role:?}"),
        Target::Component(name) => format!("no entity has a `{name}`"),
        Target::Within(outer, inner) => nothing_below(world, outer, inner),
        Target::Nth(_, inner) => match matches(world, inner, Detail::Full) {
            Matches::Nodes(nodes) if !nodes.is_empty() => format!(
                "{} counts from 0, but only {} {}",
                target_words(world, target),
                counted_matching(nodes.len()),
                target_words(world, inner)
            ),
            _ => nothing_matches(world, inner),
        },
        Target::Screen(_) | Target::World(_) | Target::App(_) => {
            format!("nothing matches {}", target_words(world, target))
        }
    }
}

fn nothing_below(world: &World, outer: &Target, inner: &Target) -> String {
    if let Target::Nth(_, counted) = inner {
        let narrowed = Target::within(outer.clone(), (**counted).clone());
        return match matches(world, &narrowed, Detail::Omitted) {
            Matches::Nodes(nodes) if !nodes.is_empty() => format!(
                "{} counts from 0, but only {} {} below {}",
                target_words(world, inner),
                counted_matching(nodes.len()),
                target_words(world, counted),
                target_words(world, outer)
            ),
            _ => nothing_below(world, outer, counted),
        };
    }
    match matches(world, inner, Detail::Full) {
        Matches::Nodes(nodes) if !nodes.is_empty() => format!(
            "{} matches {}, but none below {}",
            target_words(world, inner),
            count_of(nodes.len()),
            target_words(world, outer)
        ),
        _ => format!(
            "{}, below {} or anywhere",
            nothing_matches(world, inner),
            target_words(world, outer)
        ),
    }
}

fn shown_texts(world: &World) -> Vec<String> {
    app_values(world, |entity| {
        node_text(world, entity.id()).map(Cow::into_owned)
    })
}

fn app_values(world: &World, read: impl Fn(&EntityRef<'_>) -> Option<String>) -> Vec<String> {
    let mut values: Vec<String> = world.try_query::<EntityRef>().map_or_default(|query| {
        query
            .iter_manual(world)
            .filter(|entity| !is_tooling(world, entity.id()))
            .filter_map(|entity| read(&entity))
            .filter(|value| !value.is_empty())
            .collect()
    });
    values.sort_unstable();
    values.dedup();
    values
}

fn did_you_mean_quoted(wanted: &str, candidates: &[String]) -> String {
    let close = close_names(wanted, candidates.iter().map(String::as_str));
    if close.is_empty() {
        return String::new();
    }
    let quoted: Vec<String> = close.iter().map(|value| format!("\"{value}\"")).collect();
    format!("; did you mean {}?", quoted.join(" or "))
}

fn ambiguous(world: &World, target: &Target, nodes: &[Entity]) -> String {
    let listed: Vec<String> = nodes
        .iter()
        .map(|node| describe_match(world, *node))
        .collect();
    format!(
        "{} is ambiguous: it matches {}: {}; pick one with Nth(..) or narrow it with Within(..)",
        target_words(world, target),
        count_of(nodes.len()),
        listed.join(", ")
    )
}

fn describe_match(world: &World, entity: Entity) -> String {
    let what = describe_entity(world, entity);
    match (
        world.get::<ComputedNode>(entity),
        world.get::<UiGlobalTransform>(entity),
    ) {
        (Some(node), Some(transform)) => {
            let center =
                PointerSpace::of(world, entity, node).to_window(transform.affine().translation);
            let center = (center * MESSAGE_PRECISION).round() / MESSAGE_PRECISION;
            format!("{what} ({entity}) at ({}, {})", center.x, center.y)
        }
        _ => format!("{what} ({entity})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::targets::WidgetRole;

    #[test]
    fn a_hint_quotes_the_close_values_and_is_empty_when_none_is_close() {
        let shown = ["Pause".to_owned(), "Settings".to_owned()];
        assert_eq!(
            did_you_mean_quoted("Pasue", &shown),
            "; did you mean \"Pause\"?"
        );
        assert_eq!(did_you_mean_quoted("Quit", &shown), "");
    }

    #[test]
    fn roles_are_tried_most_specific_first() {
        assert_eq!(WidgetRole::ALL.first(), Some(&WidgetRole::MenuButton));
        assert_eq!(WidgetRole::ALL.last(), Some(&WidgetRole::Button));
    }
}
