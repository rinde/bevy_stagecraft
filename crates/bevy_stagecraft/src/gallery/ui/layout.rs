//! The catalog and details panels: how they share the window and scroll.

use bevy::{
    color::Color,
    ecs::{
        component::Component,
        entity::Entity,
        hierarchy::{ChildOf, ChildSpawnerCommands},
        query::{Has, Or, With, Without},
        system::{Query, Res, ResMut},
    },
    math::Vec2,
    picking::{hover::HoverMap, pointer::PointerId},
    ui::{
        BackgroundColor, ComputedNode, FlexDirection, Node, Overflow, ScrollPosition, UiRect, Val,
        px,
    },
};

use super::{
    catalog::{Catalogue, spawn_catalogue},
    controls::{Control, button},
    details::Details,
    widgets::{GAP, PADDING, row_with},
};
use crate::{
    gallery::{
        Gallery, GalleryState,
        input::{ScenariosScroll, scenarios_pointer},
        state::{GalleryTab, StepList},
    },
    targets::NotUnderTest,
};

/// The least share of the room the catalog and the details panel each keep,
/// however much the other has to show.
const MIN_PANEL_SHARE: f32 = 0.2;
/// How far a panel's height may be off its target before it is set again, in
/// logical pixels. Keeps layout rounding from setting it every frame.
const HEIGHT_TOLERANCE: f32 = 0.5;

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct Panels;

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct TabRow;

pub(super) fn spawn_panels(
    root: &mut ChildSpawnerCommands<'_>,
    gallery: &Gallery,
    state: &GalleryState,
) {
    root.spawn((
        Panels,
        NotUnderTest,
        Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            min_height: px(0),
            row_gap: px(GAP),
            ..Node::default()
        },
    ))
    .with_children(|panels| {
        panels
            .spawn((
                Catalogue,
                NotUnderTest,
                ScrollPosition::default(),
                Node {
                    flex_direction: FlexDirection::Column,
                    height: Val::Percent(50.0),
                    flex_shrink: 0.0,
                    row_gap: px(GAP),
                    overflow: Overflow::scroll_y(),
                    ..Node::default()
                },
            ))
            .with_children(|list| spawn_catalogue(list, gallery));
        row_with(panels, TabRow, |row| {
            for tab in GalleryTab::ALL {
                button(row, Control::Tab(tab), state);
            }
        });
        panels.spawn((
            Details,
            NotUnderTest,
            ScrollPosition::default(),
            Node {
                flex_direction: FlexDirection::Column,
                height: Val::Percent(50.0),
                flex_shrink: 0.0,
                overflow: Overflow::scroll_y(),
                padding: UiRect::all(px(PADDING)),
                row_gap: px(2),
                ..Node::default()
            },
            BackgroundColor(Color::srgb(0.07, 0.08, 0.1)),
        ));
    });
}

/// Both get half unless one needs less; the other gets the rest. Neither gets
/// less than [`MIN_PANEL_SHARE`] of the room.
fn share_room(catalogue: f32, details: f32, room: f32) -> (f32, f32) {
    let room = room.max(0.0);
    let half = room / 2.0;
    let least = room * MIN_PANEL_SHARE;
    if catalogue > half && details <= half {
        let details = details.max(least);
        (room - details, details)
    } else if details > half && catalogue <= half {
        let catalogue = catalogue.max(least);
        (catalogue, room - catalogue)
    } else {
        (half, half)
    }
}

/// Works from the previous frame's layout, so a change shows a frame late.
pub(in crate::gallery) fn split_panels(
    panels: Query<&ComputedNode, With<Panels>>,
    tabs: Query<&ComputedNode, With<TabRow>>,
    mut catalogue: Query<(&ComputedNode, &mut Node), (With<Catalogue>, Without<Details>)>,
    mut details: Query<(&ComputedNode, &mut Node), (With<Details>, Without<Catalogue>)>,
) {
    let (Some(panels), Some(tabs), Some((list, mut list_node)), Some((panel, mut panel_node))) = (
        panels.iter().next(),
        tabs.iter().next(),
        catalogue.iter_mut().next(),
        details.iter_mut().next(),
    ) else {
        return;
    };
    let logical = |physical: f32, node: &ComputedNode| physical * node.inverse_scale_factor();
    let room = logical(panels.size().y, panels) - logical(tabs.size().y, tabs) - GAP - GAP;
    if room <= 0.0 {
        return;
    }
    // Taffy's content size includes the top padding but not the one below the
    // last child.
    let wanted =
        |node: &ComputedNode| logical(node.content_size().y + node.padding().max_inset.y, node);
    let (list_height, panel_height) = share_room(wanted(list), wanted(panel), room);
    for (node, height) in [
        (&mut list_node, list_height),
        (&mut panel_node, panel_height),
    ] {
        let near = matches!(node.height, Val::Px(now) if (now - height).abs() < HEIGHT_TOLERANCE);
        if !near {
            node.height = px(height);
        }
    }
}

pub(in crate::gallery) fn scroll_catalogue(
    mut scroll: ResMut<ScenariosScroll>,
    mut state: ResMut<GalleryState>,
    hovers: Option<Res<HoverMap>>,
    parents: Query<&ChildOf>,
    details: Query<Entity, With<Details>>,
    mut lists: Query<
        (&ComputedNode, &mut ScrollPosition, Has<Details>),
        Or<(With<Catalogue>, With<Details>)>,
    >,
) {
    if scroll.0 == 0.0 {
        return;
    }
    let over_details = hovers.is_some_and(|hovers| {
        [scenarios_pointer(), PointerId::Mouse]
            .iter()
            .filter_map(|pointer| hovers.get(pointer))
            .flat_map(|hits| hits.keys())
            .any(|hit| {
                parents
                    .iter_ancestors(*hit)
                    .chain(core::iter::once(*hit))
                    .any(|entity| details.contains(entity))
            })
    });
    if over_details && state.shows_steps() {
        state.step_list = StepList::Left;
    }
    for (node, mut position, is_details) in &mut lists {
        if is_details == over_details {
            let end = scroll_end(node);
            // Not from `node.scroll_position`: it is floored, which would swallow small deltas.
            let shown = position.0.y.min(end);
            position.0 = Vec2::new(0.0, (shown - scroll.0).clamp(0.0, end));
        }
    }
    scroll.0 = 0.0;
}

/// How far down layout lets a list scroll, in logical pixels.
pub(super) fn scroll_end(node: &ComputedNode) -> f32 {
    let border = node.border().min_inset.y + node.border().max_inset.y;
    let size = node.size().y;
    let end = node.content_size().y + node.scrollbar_size.y.min(size) - size + border;
    end.max(0.0) * node.inverse_scale_factor()
}

#[cfg(test)]
mod tests {
    use super::share_room;

    #[test]
    fn two_long_lists_get_half_the_room_each() {
        assert_eq!(share_room(900.0, 700.0, 600.0), (300.0, 300.0));
    }

    #[test]
    fn a_short_list_leaves_the_rest_to_a_long_one() {
        assert_eq!(share_room(900.0, 200.0, 600.0), (400.0, 200.0));
        assert_eq!(share_room(200.0, 900.0, 600.0), (200.0, 400.0));
    }

    #[test]
    fn the_shorter_list_keeps_a_fifth_at_least() {
        assert_eq!(share_room(900.0, 10.0, 600.0), (480.0, 120.0));
        assert_eq!(share_room(0.0, 900.0, 600.0), (120.0, 480.0));
    }

    #[test]
    fn two_short_lists_get_half_the_room_each() {
        assert_eq!(share_room(100.0, 50.0, 600.0), (300.0, 300.0));
    }

    #[test]
    fn no_room_gives_no_height() {
        assert_eq!(share_room(100.0, 100.0, -5.0), (0.0, 0.0));
    }
}
