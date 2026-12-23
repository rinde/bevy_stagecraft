//! The fingers on the screen and the marks where they land and lift.

use bevy::{
    color::Alpha,
    ecs::{
        change_detection::DetectChangesMut,
        component::Component,
        entity::Entity,
        system::{Commands, Query, Res},
    },
    input::touch::Touches,
    math::Vec2,
    picking::Pickable,
    ui::{BackgroundColor, BorderColor, GlobalZIndex, Node, UiTargetCamera, px},
};

use super::{OVERLAY_Z_INDEX, OverlayAim, OverlayRoot, OverlayTheme, place, round_marker};
use crate::targets::NotUnderTest;

pub const FINGER_SIZE: f32 = 30.0;
pub const TOUCH_MARK_FRAMES: u16 = 24;
pub const TOUCH_MARK_START_SIZE: f32 = 56.0;
pub const TOUCH_MARK_END_SIZE: f32 = 36.0;
pub const TOUCH_MARK_BORDER: f32 = 4.0;

/// Exists exactly while the finger is down. Not the arrow: a touch step never
/// moves the mouse cursor.
#[derive(Component, Debug, Clone, Copy)]
pub struct OverlayFinger(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchMarkKind {
    Down,
    Up,
}

#[derive(Component, Debug, Clone, Copy)]
pub struct OverlayTouchMark {
    pub kind: TouchMarkKind,
    pub age: u16,
    pub center: Vec2,
}

fn touch_mark_bundle(
    kind: TouchMarkKind,
    center: Vec2,
    theme: &OverlayTheme,
    camera: Entity,
) -> impl bevy::ecs::bundle::Bundle {
    let color = match kind {
        TouchMarkKind::Down => theme.touch_down_mark,
        TouchMarkKind::Up => theme.touch_up_mark,
    };
    (
        OverlayTouchMark {
            kind,
            age: 0,
            center,
        },
        OverlayRoot,
        NotUnderTest,
        UiTargetCamera(camera),
        Node {
            left: px(center.x - TOUCH_MARK_START_SIZE / 2.0),
            top: px(center.y - TOUCH_MARK_START_SIZE / 2.0),
            ..round_marker(TOUCH_MARK_START_SIZE, TOUCH_MARK_BORDER)
        },
        BorderColor::all(color),
        Pickable::IGNORE,
        GlobalZIndex(OVERLAY_Z_INDEX),
    )
}

/// Reads Bevy's `Touches`, so anything that writes `TouchInput` looks the same.
pub(super) fn show_fingers(
    mut commands: Commands,
    touches: Res<Touches>,
    theme: Res<OverlayTheme>,
    aim: Res<OverlayAim>,
    mut fingers: Query<(Entity, &OverlayFinger, &mut Node, &mut BackgroundColor)>,
) {
    let Some(camera) = aim.0 else {
        return;
    };
    for touch in touches.iter_just_pressed() {
        commands.spawn(touch_mark_bundle(
            TouchMarkKind::Down,
            touch.position(),
            &theme,
            camera,
        ));
    }
    for touch in touches
        .iter_just_released()
        .chain(touches.iter_just_canceled())
    {
        commands.spawn(touch_mark_bundle(
            TouchMarkKind::Up,
            touch.position(),
            &theme,
            camera,
        ));
    }
    let mut seen = Vec::new();
    for (entity, OverlayFinger(id), mut node, mut color) in &mut fingers {
        let Some(touch) = touches.get_pressed(*id) else {
            commands.entity(entity).despawn();
            continue;
        };
        seen.push(*id);
        let at = touch.position();
        place(&mut node, at - FINGER_SIZE / 2.0);
        color.set_if_neq(BackgroundColor(theme.finger));
    }
    for touch in touches.iter() {
        if seen.contains(&touch.id()) {
            continue;
        }
        let at = touch.position();
        commands.spawn((
            OverlayFinger(touch.id()),
            OverlayRoot,
            NotUnderTest,
            UiTargetCamera(camera),
            Node {
                left: px(at.x - FINGER_SIZE / 2.0),
                top: px(at.y - FINGER_SIZE / 2.0),
                ..round_marker(FINGER_SIZE, 0.0)
            },
            BackgroundColor(theme.finger),
            Pickable::IGNORE,
            GlobalZIndex(OVERLAY_Z_INDEX + 1),
        ));
    }
}

/// Counts frames, not seconds, so every runner draws the same thing.
pub(super) fn animate_touch_marks(
    mut commands: Commands,
    theme: Res<OverlayTheme>,
    mut marks: Query<(Entity, &mut OverlayTouchMark, &mut Node, &mut BorderColor)>,
) {
    for (entity, mut mark, mut node, mut border) in &mut marks {
        // The mark spawned this frame has not been drawn yet.
        mark.age += 1;
        if mark.age >= TOUCH_MARK_FRAMES {
            commands.entity(entity).despawn();
            continue;
        }
        let progress = f32::from(mark.age) / f32::from(TOUCH_MARK_FRAMES);
        let size =
            (TOUCH_MARK_END_SIZE - TOUCH_MARK_START_SIZE).mul_add(progress, TOUCH_MARK_START_SIZE);
        node.width = px(size);
        node.height = px(size);
        node.left = px(mark.center.x - size / 2.0);
        node.top = px(mark.center.y - size / 2.0);
        let color = match mark.kind {
            TouchMarkKind::Down => theme.touch_down_mark,
            TouchMarkKind::Up => theme.touch_up_mark,
        };
        *border = BorderColor::all(color.with_alpha(color.alpha() * (1.0 - progress)));
    }
}
