//! The arrow, the held ring, the press rings and the trail of the mouse.

use alloc::collections::VecDeque;

use bevy::{
    asset::{Assets, RenderAssetUsages},
    camera::visibility::Visibility,
    color::Alpha,
    ecs::{
        change_detection::DetectChangesMut,
        component::Component,
        entity::Entity,
        query::{With, Without},
        resource::Resource,
        system::{Commands, Local, Query, Res, ResMut},
    },
    image::Image,
    input::{ButtonInput, mouse::MouseButton},
    math::Vec2,
    picking::Pickable,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    ui::{
        BackgroundColor, BorderColor, GlobalZIndex, Node, PositionType, UiTargetCamera, px,
        widget::ImageNode,
    },
    window::{PrimaryWindow, Window},
};

use super::{
    EffectFrames, OVERLAY_Z_INDEX, OverlayAim, OverlayRoot, OverlaySpace, OverlayTheme, place,
    round_marker,
};
use crate::targets::NotUnderTest;

pub const CURSOR_WIDTH: u32 = 12;
pub const CURSOR_HEIGHT: u32 = 18;
pub const RING_FRAMES: u16 = 18;
pub const RING_START_SIZE: f32 = 8.0;
pub const RING_END_SIZE: f32 = 44.0;
pub const RING_BORDER: f32 = 3.0;
pub const HELD_SIZE: f32 = 26.0;
pub const TRAIL_LENGTH: u16 = 8;
pub const TRAIL_DOT_SIZE: f32 = 6.0;

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OverlayCursor;

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OverlayHeld;

#[derive(Component, Debug, Clone, Copy)]
pub struct OverlayRing {
    pub age: u16,
    pub center: Vec2,
}

#[derive(Component, Debug, Clone, Copy)]
pub struct OverlayTrailDot(pub u16);

#[derive(Resource, Debug, Default)]
pub(super) struct TrailHistory(VecDeque<Vec2>);

const fn arrow_contains(x: u32, y: u32) -> bool {
    y < CURSOR_HEIGHT && x * 5 <= y * 3
}

/// A white body with a dark outline, so the tint colors the body and the outline
/// stays readable on any background.
fn arrow_image() -> Image {
    let mut data = Vec::new();
    for y in 0..CURSOR_HEIGHT {
        for x in 0..CURSOR_WIDTH {
            let pixel: [u8; 4] = if !arrow_contains(x, y) {
                [0, 0, 0, 0]
            } else if x == 0 || y + 1 == CURSOR_HEIGHT || !arrow_contains(x + 1, y) {
                [20, 20, 20, 255]
            } else {
                [255, 255, 255, 255]
            };
            data.extend_from_slice(&pixel);
        }
    }
    Image::new(
        Extent3d {
            width: CURSOR_WIDTH,
            height: CURSOR_HEIGHT,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

pub(super) fn spawn_pointer_marks(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    theme: &OverlayTheme,
    camera: Entity,
) {
    let target = UiTargetCamera(camera);
    let z = GlobalZIndex(OVERLAY_Z_INDEX);
    for index in 0..TRAIL_LENGTH {
        commands.spawn((
            OverlayTrailDot(index),
            OverlayRoot,
            NotUnderTest,
            target.clone(),
            round_marker(TRAIL_DOT_SIZE, 0.0),
            BackgroundColor(theme.trail.with_alpha(0.0)),
            Pickable::IGNORE,
            z,
        ));
    }
    commands.spawn((
        OverlayHeld,
        OverlayRoot,
        NotUnderTest,
        target.clone(),
        round_marker(HELD_SIZE, RING_BORDER),
        BorderColor::all(theme.held_ring),
        Pickable::IGNORE,
        Visibility::Hidden,
        z,
    ));
    commands.spawn((
        OverlayCursor,
        OverlayRoot,
        NotUnderTest,
        target,
        Node {
            position_type: PositionType::Absolute,
            width: px(CURSOR_WIDTH),
            height: px(CURSOR_HEIGHT),
            ..Node::default()
        },
        ImageNode {
            color: theme.cursor,
            image: images.add(arrow_image()),
            ..ImageNode::default()
        },
        Pickable::IGNORE,
        Visibility::Hidden,
        GlobalZIndex(OVERLAY_Z_INDEX + 1),
    ));
}

fn pointer_position(windows: &Query<&Window, With<PrimaryWindow>>) -> Option<Vec2> {
    windows.iter().next().and_then(Window::cursor_position)
}

pub(super) fn move_cursor(
    windows: Query<&Window, With<PrimaryWindow>>,
    buttons: Res<ButtonInput<MouseButton>>,
    theme: Res<OverlayTheme>,
    space: OverlaySpace,
    mut cursor: Query<
        (&mut Node, &mut ImageNode, &mut Visibility),
        (With<OverlayCursor>, Without<OverlayHeld>),
    >,
    mut held: Query<
        (&mut Node, &mut Visibility, &mut BorderColor),
        (With<OverlayHeld>, Without<OverlayCursor>),
    >,
) {
    let position = pointer_position(&windows);
    let down = buttons.pressed(MouseButton::Left)
        || buttons.pressed(MouseButton::Right)
        || buttons.pressed(MouseButton::Middle);
    let visibility = |shown: bool| {
        if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        }
    };
    for (mut node, mut image, mut shown) in &mut cursor {
        shown.set_if_neq(visibility(position.is_some()));
        if let Some(position) = position {
            place(&mut node, space.at(position));
        }
        let color = if down {
            theme.cursor_held
        } else {
            theme.cursor
        };
        image
            .reborrow()
            .map_unchanged(|image| &mut image.color)
            .set_if_neq(color);
    }
    for (mut node, mut shown, mut border) in &mut held {
        shown.set_if_neq(visibility(position.is_some() && down));
        border.set_if_neq(BorderColor::all(theme.held_ring));
        if let Some(position) = position {
            place(&mut node, space.at(position) - HELD_SIZE / 2.0);
        }
    }
}

pub(super) fn spawn_rings(
    mut commands: Commands,
    windows: Query<&Window, With<PrimaryWindow>>,
    buttons: Res<ButtonInput<MouseButton>>,
    theme: Res<OverlayTheme>,
    aim: Res<OverlayAim>,
    space: OverlaySpace,
) {
    let pressed = buttons.just_pressed(MouseButton::Left)
        || buttons.just_pressed(MouseButton::Right)
        || buttons.just_pressed(MouseButton::Middle);
    let (Some(position), Some(camera)) = (pointer_position(&windows).filter(|_| pressed), aim.0)
    else {
        return;
    };
    let corner = space.at(position) - RING_START_SIZE / 2.0;
    commands.spawn((
        OverlayRing {
            age: 0,
            center: position,
        },
        OverlayRoot,
        NotUnderTest,
        UiTargetCamera(camera),
        Node {
            left: px(corner.x),
            top: px(corner.y),
            ..round_marker(RING_START_SIZE, RING_BORDER)
        },
        BorderColor::all(theme.press_ring),
        Pickable::IGNORE,
        GlobalZIndex(OVERLAY_Z_INDEX),
    ));
}

/// Counts [`EffectFrames`], never a clock: runners whose updates are script frames must agree.
pub(super) fn animate_rings(
    mut commands: Commands,
    frames: Res<EffectFrames>,
    theme: Res<OverlayTheme>,
    space: OverlaySpace,
    mut rings: Query<(Entity, &mut OverlayRing, &mut Node, &mut BorderColor)>,
) {
    for (entity, mut ring, mut node, mut border) in &mut rings {
        ring.age = ring.age.saturating_add(frames.pointer.into());
        if ring.age >= RING_FRAMES {
            commands.entity(entity).despawn();
            continue;
        }
        let progress = f32::from(ring.age) / f32::from(RING_FRAMES);
        let size = (RING_END_SIZE - RING_START_SIZE).mul_add(progress, RING_START_SIZE);
        let center = space.at(ring.center);
        node.width = px(size);
        node.height = px(size);
        node.left = px(center.x - size / 2.0);
        node.top = px(center.y - size / 2.0);
        *border = BorderColor::all(
            theme
                .press_ring
                .with_alpha(theme.press_ring.alpha() * (1.0 - progress)),
        );
    }
}

/// Adds where the pointer is, or ages the trail by `frames` while it rests.
fn sample_trail(
    history: &mut TrailHistory,
    last: &mut Option<Vec2>,
    position: Option<Vec2>,
    frames: u8,
) {
    match position {
        Some(position) if *last != Some(position) => {
            history.0.push_front(position);
            history.0.truncate(usize::from(TRAIL_LENGTH) + 1);
        }
        _ => {
            for _ in 0..frames {
                history.0.pop_back();
            }
        }
    }
    *last = position;
}

pub(super) fn update_trail(
    frames: Res<EffectFrames>,
    windows: Query<&Window, With<PrimaryWindow>>,
    theme: Res<OverlayTheme>,
    space: OverlaySpace,
    mut history: ResMut<TrailHistory>,
    mut dots: Query<(&OverlayTrailDot, &mut Node, &mut BackgroundColor)>,
    mut last: Local<Option<Vec2>>,
) {
    // An update that plays no frame adds no dot, or the trail is shorter at a higher rate.
    if frames.pointer > 0 {
        let mut left = frames.pointer;
        if let Some(between) = frames.between {
            sample_trail(&mut history, &mut last, Some(between), 1);
            left = left.saturating_sub(1);
        }
        sample_trail(&mut history, &mut last, pointer_position(&windows), left);
    }
    for (dot, mut node, mut color) in &mut dots {
        // Index 0 is where the arrow is now, so the dots start behind it.
        let Some(at) = history.0.get(usize::from(dot.0) + 1) else {
            color.set_if_neq(BackgroundColor(theme.trail.with_alpha(0.0)));
            continue;
        };
        let fade = 1.0 - (f32::from(dot.0) / f32::from(TRAIL_LENGTH));
        place(&mut node, space.at(*at) - TRAIL_DOT_SIZE / 2.0);
        color.set_if_neq(BackgroundColor(
            theme.trail.with_alpha(theme.trail.alpha() * fade),
        ));
    }
}
