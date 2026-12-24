//! The scenario list: its entries and headings, and which of them show.

use bevy::{
    ecs::{
        component::Component,
        entity::Entity,
        hierarchy::ChildSpawnerCommands,
        query::{With, Without},
        system::{Commands, Local, Query, Res, ResMut},
    },
    picking::{events::PointerClick, pointer::PointerButton},
    prelude::On,
    ui::{AlignItems, BorderRadius, Display, FlexDirection, Node, UiRect, px, widget::Text},
};

use super::{
    controls::{Control, TagFilterRow, spawn_tag_buttons, tag_row_node},
    widgets::{BORDER, DIM, ERROR, GAP, PADDING, TEXT, label, shade},
};
use crate::{
    gallery::{Gallery, GalleryAction, GalleryState, state::ScenarioResult},
    targets::NotUnderTest,
};

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct EntryResult(pub(super) usize);

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct FailedVariants(usize);

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct GroupHeading(usize);

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct Catalog;

pub(in crate::gallery) fn rebuild_catalog(
    gallery: Res<Gallery>,
    state: Res<GalleryState>,
    catalogs: Query<Entity, With<Catalog>>,
    tag_rows: Query<Entity, With<TagFilterRow>>,
    mut commands: Commands,
    mut shown: Local<u32>,
) {
    if gallery.revision() == *shown {
        return;
    }
    *shown = gallery.revision();
    for catalog in &catalogs {
        commands
            .entity(catalog)
            .despawn_children()
            .with_children(|list| spawn_catalog(list, &gallery));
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

pub(super) fn spawn_catalog(list: &mut ChildSpawnerCommands<'_>, gallery: &Gallery) {
    let mut names = gallery.listed_names().into_iter();
    let mut index = 0;
    for (group_index, group) in gallery.groups().iter().enumerate() {
        let heading = label(list, group.name.clone(), DIM);
        list.commands()
            .entity(heading)
            .insert(GroupHeading(group_index));
        for entry in &group.entries {
            let at = index;
            index += 1;
            let shown = names.next().unwrap_or_default();
            list.spawn((
                Control::Entry(at),
                NotUnderTest,
                Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(PADDING - BORDER)),
                    border: UiRect::all(px(BORDER)),
                    border_radius: BorderRadius::all(px(4)),
                    ..Node::default()
                },
                shade(false),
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
                if gallery.variant_list().len() > 1 {
                    let failed = label(item, "", ERROR);
                    item.commands().entity(failed).insert((
                        FailedVariants(at),
                        Node {
                            display: Display::None,
                            ..Node::default()
                        },
                    ));
                }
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
    let listed = gallery.listed(state.filter(), state.tag_in_force(&gallery));
    let shown = |index: usize| listed.contains(&index);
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

/// The entry's mark is the chosen variant's alone.
pub(in crate::gallery) fn name_failed_variants(
    state: Res<GalleryState>,
    gallery: Res<Gallery>,
    mut lines: Query<(&FailedVariants, &mut Text, &mut Node)>,
) {
    for (FailedVariants(entry), mut text, mut node) in &mut lines {
        let failed: Vec<String> = gallery
            .variant_list()
            .iter()
            .enumerate()
            .filter(|(variant, _)| {
                state.result_in(*entry, *variant) == Some(ScenarioResult::Failed)
            })
            .map(|(_, variant)| variant.to_string())
            .collect();
        let (display, wanted) = if failed.is_empty() {
            (Display::None, String::new())
        } else {
            (Display::Flex, format!("Failed in: {}", failed.join(", ")))
        };
        if node.display != display {
            node.display = display;
        }
        if text.0 != wanted {
            text.0 = wanted;
        }
    }
}
