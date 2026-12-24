//! The scenario list: its entries and headings, and which of them show.

use std::{collections::HashMap, path::Path};

use bevy::{
    color::Color,
    ecs::{
        component::Component,
        entity::Entity,
        hierarchy::ChildSpawnerCommands,
        query::{With, Without},
        system::{Commands, Local, Query, Res, ResMut},
    },
    picking::{events::PointerClick, pointer::PointerButton},
    prelude::On,
    ui::{AlignItems, BackgroundColor, BorderRadius, Display, FlexDirection, Node, UiRect, px},
};

use super::{
    controls::{Control, TagFilterRow, spawn_tag_buttons, tag_row_node},
    widgets::{BUTTON, DIM, GAP, PADDING, TEXT, label},
};
use crate::{
    gallery::{Gallery, GalleryAction, GalleryState},
    targets::NotUnderTest,
};

const ERROR: Color = Color::srgb(1.0, 0.4, 0.4);

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct EntryResult(pub(super) usize);

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct GroupHeading(usize);

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct Catalogue;

pub(in crate::gallery) fn rebuild_catalogue(
    gallery: Res<Gallery>,
    state: Res<GalleryState>,
    catalogues: Query<Entity, With<Catalogue>>,
    tag_rows: Query<Entity, With<TagFilterRow>>,
    mut commands: Commands,
    mut shown: Local<u32>,
) {
    if gallery.revision() == *shown {
        return;
    }
    *shown = gallery.revision();
    for catalogue in &catalogues {
        commands
            .entity(catalogue)
            .despawn_children()
            .with_children(|list| spawn_catalogue(list, &gallery));
    }
    for row in &tag_rows {
        let tags = gallery.tags();
        commands
            .entity(row)
            .insert(tag_row_node(&tags, &state))
            .despawn_children()
            .with_children(|row| spawn_tag_buttons(row, tags));
    }
}

const MAX_ERROR_LINES: usize = 3;

pub(super) fn spawn_catalogue(list: &mut ChildSpawnerCommands<'_>, gallery: &Gallery) {
    let mut uses = HashMap::<&str, usize>::new();
    for (_, entry) in gallery.entries() {
        *uses.entry(entry.scenario.name()).or_default() += 1;
    }
    let mut index = 0;
    for (group_index, group) in gallery.groups().iter().enumerate() {
        let heading = label(list, group.name.clone(), DIM);
        list.commands()
            .entity(heading)
            .insert(GroupHeading(group_index));
        for entry in &group.entries {
            let at = index;
            index += 1;
            list.spawn((
                Control::Entry(at),
                NotUnderTest,
                Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(PADDING)),
                    border_radius: BorderRadius::all(px(4)),
                    ..Node::default()
                },
                BackgroundColor(BUTTON),
            ))
            .observe(
                move |click: On<PointerClick>, mut state: ResMut<GalleryState>| {
                    if click.button == PointerButton::Primary {
                        state.request(GalleryAction::Select(at));
                    }
                },
            )
            .with_children(|item| {
                item.spawn((
                    NotUnderTest,
                    Node {
                        align_items: AlignItems::Center,
                        column_gap: px(GAP),
                        ..Node::default()
                    },
                ))
                .with_children(|head| {
                    let result = label(head, "-", DIM);
                    head.commands().entity(result).insert(EntryResult(at));
                    let disabled = entry.scenario.disabled();
                    let name_color = if disabled.is_some() { DIM } else { TEXT };
                    let name = entry.scenario.name();
                    let file = entry
                        .source()
                        .and_then(Path::file_name)
                        .filter(|_| uses.get(name).is_some_and(|uses| *uses > 1));
                    let shown = file.map_or_else(
                        || name.to_owned(),
                        |file| format!("{name} ({})", file.display()),
                    );
                    label(head, shown, name_color);
                    if !entry.scenario.tag_names().is_empty() {
                        let tags = entry
                            .scenario
                            .tag_names()
                            .iter()
                            .map(|tag| format!("#{tag}"))
                            .collect::<Vec<_>>()
                            .join(" ");
                        label(head, tags, DIM);
                    }
                });
                if let Some(disabled) = entry.scenario.disabled() {
                    label(item, disabled.describe(), DIM);
                }
                if let Some(reason) = entry.scenario.should_fail_reason() {
                    label(item, format!("should fail: {reason}"), DIM);
                }
                if !entry.description.is_empty() {
                    label(item, entry.description.clone(), DIM);
                }
                if let Some(error) = entry.error() {
                    let heading = if entry.is_unloaded() {
                        "Does not load:"
                    } else {
                        "Does not load, the previous version stays:"
                    };
                    label(item, heading, ERROR);
                    for line in error.lines().take(MAX_ERROR_LINES) {
                        label(item, line.to_owned(), ERROR);
                    }
                }
            });
        }
    }
}

pub(in crate::gallery) fn filter_entries(
    state: Res<GalleryState>,
    gallery: Res<Gallery>,
    mut entries: Query<(&Control, &mut Node), Without<GroupHeading>>,
    mut headings: Query<(&GroupHeading, &mut Node)>,
) {
    let wanted = state.tag_in_force(&gallery);
    let matching = gallery.matching(state.filter());
    let shown = |index: usize| {
        gallery.get(index).is_some_and(|entry| {
            wanted.is_none_or(|tag| entry.scenario.tag_names().iter().any(|own| own == tag))
                && matching.contains(&index)
        })
    };
    let display_of = |shown: bool| {
        if shown { Display::Flex } else { Display::None }
    };
    for (control, mut node) in &mut entries {
        let Control::Entry(index) = control else {
            continue;
        };
        let display = display_of(shown(*index));
        if node.display != display {
            node.display = display;
        }
    }
    let mut first = 0;
    let mut group_shown = Vec::new();
    for group in gallery.groups() {
        let last = first + group.entries.len();
        group_shown.push((first..last).any(shown));
        first = last;
    }
    for (GroupHeading(group), mut node) in &mut headings {
        let display = display_of(group_shown.get(*group).copied().unwrap_or(true));
        if node.display != display {
            node.display = display;
        }
    }
}
