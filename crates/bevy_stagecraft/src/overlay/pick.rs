//! The outlines and the tag around hovered and selected nodes.

use bevy::{
    camera::{Camera, visibility::Visibility},
    ecs::{
        change_detection::DetectChangesMut,
        component::Component,
        entity::Entity,
        query::{With, Without},
        resource::Resource,
        system::{Commands, Query, Res},
    },
    math::Vec2,
    picking::Pickable,
    text::{FontSize, TextColor, TextFont},
    ui::{
        AlignItems, BackgroundColor, BorderColor, ComputedNode, ComputedUiTargetCamera,
        GlobalZIndex, Node, PositionType, UiGlobalTransform, UiRect, UiTargetCamera, px,
        widget::Text,
    },
};

use super::{OVERLAY_Z_INDEX, OverlayRoot, OverlayTheme, place, write_text};
use crate::targets::{NotUnderTest, PointerSpace};

pub const PICK_OUTLINE_WIDTH: f32 = 2.0;
pub const PICK_TAG_FONT_SIZE: f32 = 13.0;
pub const PICK_TAG_HEIGHT: f32 = 19.0;
pub const PICK_TAG_PADDING: f32 = 3.0;

#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct PickHighlight {
    pub hovered: Option<Entity>,
    /// Outlined a little further out, so both show on the same node.
    pub selected: Option<Entity>,
    pub tag: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickOutlineKind {
    Hovered,
    Selected,
}

#[derive(Component, Debug, Clone, Copy)]
pub struct OverlayPickOutline(pub PickOutlineKind);

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OverlayPickTag;

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OverlayPickTagText;

pub(super) fn spawn_pick_outlines(commands: &mut Commands, theme: &OverlayTheme, camera: Entity) {
    for kind in [PickOutlineKind::Selected, PickOutlineKind::Hovered] {
        let color = match kind {
            PickOutlineKind::Hovered => theme.pick_hovered,
            PickOutlineKind::Selected => theme.pick_selected,
        };
        let mut outline = commands.spawn((
            OverlayPickOutline(kind),
            OverlayRoot,
            NotUnderTest,
            UiTargetCamera(camera),
            Node {
                position_type: PositionType::Absolute,
                border: UiRect::all(px(PICK_OUTLINE_WIDTH)),
                ..Node::default()
            },
            BorderColor::all(color),
            Pickable::IGNORE,
            Visibility::Hidden,
            GlobalZIndex(OVERLAY_Z_INDEX),
        ));
        if kind == PickOutlineKind::Hovered {
            outline.with_children(|outline| {
                outline
                    .spawn((
                        OverlayPickTag,
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(-PICK_OUTLINE_WIDTH),
                            height: px(PICK_TAG_HEIGHT),
                            padding: UiRect::axes(px(PICK_TAG_PADDING * 2.0), px(PICK_TAG_PADDING)),
                            align_items: AlignItems::Center,
                            ..Node::default()
                        },
                        BackgroundColor(theme.pick_tag_background),
                        Pickable::IGNORE,
                    ))
                    .with_children(|tag| {
                        tag.spawn((
                            OverlayPickTagText,
                            Text::new(""),
                            TextFont {
                                font: theme.font.clone(),
                                font_size: FontSize::Px(PICK_TAG_FONT_SIZE),
                                ..TextFont::default()
                            },
                            TextColor(theme.pick_tag_text),
                            Pickable::IGNORE,
                        ));
                    });
            });
        }
    }
}

/// In the window's logical pixels.
fn logical_rect(
    nodes: &Query<
        (
            &ComputedNode,
            &UiGlobalTransform,
            Option<&ComputedUiTargetCamera>,
        ),
        Without<OverlayRoot>,
    >,
    cameras: &Query<&Camera>,
    entity: Entity,
) -> Option<(Vec2, Vec2)> {
    let (node, transform, target) = nodes.get(entity).ok()?;
    let space = pointer_space(cameras, target, node);
    let size = space.window_size(node.size());
    let center = space.to_window(transform.affine().translation);
    Some((center - size / 2.0, size))
}

fn pointer_space(
    cameras: &Query<&Camera>,
    target: Option<&ComputedUiTargetCamera>,
    node: &ComputedNode,
) -> PointerSpace {
    let camera = target
        .and_then(ComputedUiTargetCamera::get)
        .and_then(|camera| cameras.get(camera).ok());
    PointerSpace::new(camera, node)
}

pub(super) fn show_pick_outlines(
    highlight: Res<PickHighlight>,
    theme: Res<OverlayTheme>,
    nodes: Query<
        (
            &ComputedNode,
            &UiGlobalTransform,
            Option<&ComputedUiTargetCamera>,
        ),
        Without<OverlayRoot>,
    >,
    cameras: Query<&Camera>,
    mut outlines: Query<(
        &OverlayPickOutline,
        &ComputedNode,
        Option<&ComputedUiTargetCamera>,
        &mut Node,
        &mut Visibility,
        &mut BorderColor,
    )>,
    mut tags: Query<
        (&mut Node, &mut Visibility, &mut BackgroundColor),
        (With<OverlayPickTag>, Without<OverlayPickOutline>),
    >,
    mut texts: Query<(&mut Text, &mut TextColor), With<OverlayPickTagText>>,
) {
    let mut hovered_top = None;
    for (OverlayPickOutline(kind), computed, target, mut node, mut visibility, mut border) in
        &mut outlines
    {
        let (entity, color, gap) = match kind {
            PickOutlineKind::Hovered => (highlight.hovered, theme.pick_hovered, 0.0),
            PickOutlineKind::Selected => {
                (highlight.selected, theme.pick_selected, PICK_OUTLINE_WIDTH)
            }
        };
        let Some((corner, size)) = entity.and_then(|entity| logical_rect(&nodes, &cameras, entity))
        else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        // `Val::Px` is scaled by `UiScale` and starts at the overlay camera's viewport.
        let space = pointer_space(&cameras, target, computed);
        let corner = space.to_layout(corner) * computed.inverse_scale_factor;
        let size = space.layout_size(size) * computed.inverse_scale_factor;
        // Drawn just outside the node, so the node itself stays readable.
        let out = PICK_OUTLINE_WIDTH + gap;
        place(&mut node, corner - out);
        node.reborrow()
            .map_unchanged(|node| &mut node.width)
            .set_if_neq(px(2.0f32.mul_add(out, size.x)));
        node.reborrow()
            .map_unchanged(|node| &mut node.height)
            .set_if_neq(px(2.0f32.mul_add(out, size.y)));
        border.set_if_neq(BorderColor::all(color));
        visibility.set_if_neq(Visibility::Inherited);
        if *kind == PickOutlineKind::Hovered {
            hovered_top = Some((corner.y - out, 2.0f32.mul_add(out, size.y)));
        }
    }
    let shown = hovered_top.filter(|_| !highlight.tag.is_empty());
    for (node, mut visibility, mut background) in &mut tags {
        let Some((top, height)) = shown else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        // Above the outline, or below it where there is no room above. An
        // absolute child is placed from inside its parent's border.
        let tag_top = if top >= PICK_TAG_HEIGHT {
            px(-(PICK_TAG_HEIGHT + PICK_OUTLINE_WIDTH))
        } else {
            px(height - PICK_OUTLINE_WIDTH)
        };
        node.map_unchanged(|node| &mut node.top).set_if_neq(tag_top);
        background.set_if_neq(BackgroundColor(theme.pick_tag_background));
        visibility.set_if_neq(Visibility::Inherited);
    }
    for (mut text, mut color) in &mut texts {
        write_text(&mut text, &highlight.tag);
        color.set_if_neq(TextColor(theme.pick_tag_text));
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::expect_used,
        clippy::disallowed_methods,
        reason = "tests may panic on a broken setup"
    )]

    use bevy::{app::App, camera::Camera2d, ecs::system::RunSystemOnce as _};

    use super::*;
    use crate::HeadlessPlugins;

    // Drawing converts back with the same factor, so no drawn outline shows a wrong one here.
    #[test]
    fn the_rectangle_to_outline_is_in_logical_pixels_at_a_window_scale_above_one() {
        for window_scale in [1.5, 2.0] {
            let mut app = App::new();
            app.add_plugins(HeadlessPlugins::default().with_scale_factor(window_scale));
            app.finish();
            app.cleanup();
            app.world_mut().spawn(Camera2d);
            let widget = app
                .world_mut()
                .spawn(Node {
                    position_type: PositionType::Absolute,
                    left: px(200),
                    top: px(100),
                    width: px(120),
                    height: px(30),
                    ..Node::default()
                })
                .id();
            for _ in 0..3 {
                app.update();
            }

            let rect = app
                .world_mut()
                .run_system_once(
                    move |nodes: Query<
                        (
                            &ComputedNode,
                            &UiGlobalTransform,
                            Option<&ComputedUiTargetCamera>,
                        ),
                        Without<OverlayRoot>,
                    >,
                          cameras: Query<&Camera>| {
                        logical_rect(&nodes, &cameras, widget)
                    },
                )
                .expect("the system runs");

            assert_eq!(
                rect,
                Some((Vec2::new(200.0, 100.0), Vec2::new(120.0, 30.0))),
                "window scale {window_scale}"
            );
        }
    }
}
