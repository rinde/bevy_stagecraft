//! Screen-space UI with [`Pickable::IGNORE`](bevy::picking::Pickable::IGNORE), so it never takes a picking hit.

mod caption;
mod pace;
mod pick;
mod pointer;
mod theme;
mod touch;

use core::time::Duration;

use bevy::{
    app::{App, Plugin, Update},
    asset::Assets,
    camera::Camera,
    ecs::{
        change_detection::{DetectChangesMut, Mut},
        component::Component,
        entity::Entity,
        query::With,
        resource::Resource,
        schedule::{
            IntoScheduleConfigs, SystemSet,
            common_conditions::{not, resource_exists},
        },
        system::{Commands, Query, Res, ResMut, SystemParam},
    },
    image::Image,
    math::Vec2,
    ui::{
        BorderRadius, DefaultUiCamera, Node, PositionType, UiRect, UiScale, UiTargetCamera, px,
        widget::Text,
    },
};

pub use self::{
    caption::{
        CAPTION_HEIGHT, CAPTION_PADDING, CHECKPOINT_CAPTION_FRAMES, CHECKPOINT_FLASH_FRAMES,
        OverlayCaptionStrip, OverlayCaptionText, OverlayCheckpointFlash, OverlayCheckpointText,
        OverlayChecksText, OverlayStepText, checkpoint_text, checks_text, naming_text,
        recording_name_text,
    },
    pick::{
        OverlayPickOutline, OverlayPickTag, OverlayPickTagText, PICK_OUTLINE_WIDTH,
        PICK_TAG_FONT_SIZE, PICK_TAG_HEIGHT, PICK_TAG_PADDING, PickHighlight, PickOutlineKind,
    },
    pointer::{
        CURSOR_HEIGHT, CURSOR_WIDTH, HELD_SIZE, OverlayCursor, OverlayHeld, OverlayRing,
        OverlayTrailDot, RING_BORDER, RING_END_SIZE, RING_FRAMES, RING_START_SIZE, TRAIL_DOT_SIZE,
        TRAIL_LENGTH,
    },
    theme::{CAPTION_FONT_SIZE, FAIL_MARK, OverlayTheme, PASS_MARK, SKIPPED_MARK},
    touch::{
        FINGER_SIZE, OverlayFinger, OverlayTouchMark, TOUCH_MARK_BORDER, TOUCH_MARK_END_SIZE,
        TOUCH_MARK_FRAMES, TOUCH_MARK_START_SIZE, TouchMarkKind,
    },
};

use self::{
    caption::{
        CheckpointNotice, show_checkpoint, spawn_caption_strip, spawn_checkpoint_flash,
        update_caption,
    },
    pace::follow_a_person,
    pick::{show_pick_outlines, spawn_pick_outlines},
    pointer::{
        TrailHistory, animate_rings, move_cursor, spawn_pointer_marks, spawn_rings, update_trail,
    },
    touch::{animate_touch_marks, show_fingers},
};
use crate::{
    headless::{ExternallyDriven, FRAME_STEP, ScriptFrameUpdates},
    player::ScenarioReport,
    session::{CheckpointTaken, SessionConfig},
    targets::PointerSpace,
    wording::TargetDescriptions,
};

pub const OVERLAY_Z_INDEX: i32 = i32::MAX - 16;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverlaySystems {
    Update,
}

/// `None` aims at Bevy's default UI camera, which never renders to an image: set
/// this, or mark one `IsDefaultUiCamera`, when the recorder retargets cameras.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlayCamera(pub Option<Entity>);

/// The frames of 1/60 s by which this update ages the effects. The default is for a runner
/// whose updates are script frames. The gallery sets it, and `pace` does where a person drives
/// the app.
#[derive(Resource, Debug, Clone, Copy)]
pub(crate) struct EffectFrames {
    /// Ages what shows the script's input.
    pub(crate) pointer: u8,
    /// Ages what tells a person something.
    pub(crate) notice: u8,
    /// Where the script's pointer was after the first of two frames, which no update shows.
    pub(crate) between: Option<Vec2>,
}

impl Default for EffectFrames {
    fn default() -> Self {
        Self {
            pointer: 1,
            notice: 1,
            between: None,
        }
    }
}

/// Stands in for the wall clock in the pacing, so that a test can say how long an update takes.
#[doc(hidden)]
#[derive(Resource, Debug, Clone, Copy)]
pub struct PacedUpdate(pub Duration);

/// Bounds what one stalled update takes off a pause or an effect.
const MOST_REAL_FRAMES: u8 = 6;

/// Real time not yet turned into frames of 1/60 s.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Pace {
    /// Real time times quarters of the speed, so that 1/4x loses no nanosecond.
    owed: Duration,
    due: u8,
}

impl Pace {
    /// Real time itself, whatever the speed and the script.
    #[must_use]
    pub(crate) fn in_real_time(self, update: Duration) -> Self {
        self.taking(update, 4, MOST_REAL_FRAMES)
    }

    /// `quarters` is the speed in quarters of real time.
    pub(crate) fn taking(self, update: Duration, quarters: u32, most: u8) -> Self {
        let frame = FRAME_STEP.saturating_mul(4);
        let mut owed = self.owed.saturating_add(update.saturating_mul(quarters));
        let mut due = 0;
        while due < most && owed >= frame {
            owed = owed.saturating_sub(frame);
            due += 1;
        }
        // Drop what is too much to catch up on, keeping half a frame against jitter.
        if owed >= frame {
            owed = frame / 2;
        }
        Self { owed, due }
    }

    pub(crate) const fn due(self) -> u8 {
        self.due
    }
}

#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
struct OverlayAim(Option<Entity>);

/// Carries `UiTargetCamera` from its spawn bundle, so an app's `Add<Node>`
/// observer can tell it from the app's own roots.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OverlayRoot;

#[derive(Debug, Default, Clone, Copy)]
pub struct CursorOverlayPlugin;

impl Plugin for CursorOverlayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OverlayTheme>()
            .init_resource::<OverlayCamera>()
            .init_resource::<OverlayAim>()
            .init_resource::<EffectFrames>()
            .init_resource::<TargetDescriptions>()
            .init_resource::<TrailHistory>()
            .init_resource::<ScenarioReport>()
            .init_resource::<CheckpointNotice>()
            .init_resource::<PickHighlight>()
            .add_message::<CheckpointTaken>()
            .add_systems(
                Update,
                (
                    maintain_overlay,
                    move_cursor,
                    spawn_rings,
                    animate_rings,
                    show_fingers,
                    animate_touch_marks,
                    update_trail,
                    show_checkpoint,
                    show_pick_outlines,
                    update_caption,
                )
                    .chain()
                    .in_set(OverlaySystems::Update),
            )
            .add_systems(
                Update,
                follow_a_person
                    .run_if(resource_exists::<SessionConfig>)
                    .run_if(not(resource_exists::<ScriptFrameUpdates>))
                    .run_if(not(resource_exists::<ExternallyDriven>))
                    .before(OverlaySystems::Update),
            );
    }
}

fn round_marker(size: f32, border: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        width: px(size),
        height: px(size),
        border: UiRect::all(px(border)),
        border_radius: BorderRadius::MAX,
        ..Node::default()
    }
}

#[derive(SystemParam)]
struct OverlaySpace<'w, 's> {
    aim: Res<'w, OverlayAim>,
    cameras: Query<'w, 's, &'static Camera>,
    ui_scale: Res<'w, UiScale>,
}

impl OverlaySpace<'_, '_> {
    /// Where an overlay node goes to be drawn at a pointer position.
    fn at(&self, pointer: Vec2) -> Vec2 {
        let camera = self.aim.0.and_then(|camera| self.cameras.get(camera).ok());
        PointerSpace::with_fallback_scale(camera, 1.0).to_val(pointer, self.ui_scale.0)
    }
}

// Compare before writing: Bevy lays out a changed `Node` and measures a changed `Text` again.
fn place(node: &mut Mut<Node>, corner: Vec2) {
    node.reborrow()
        .map_unchanged(|node| &mut node.left)
        .set_if_neq(px(corner.x));
    node.reborrow()
        .map_unchanged(|node| &mut node.top)
        .set_if_neq(px(corner.y));
}

fn write_text(text: &mut Mut<Text>, wanted: &str) {
    if text.0 != wanted {
        wanted.clone_into(&mut text.0);
    }
}

fn wanted_camera(
    named: OverlayCamera,
    default: &DefaultUiCamera,
    cameras: &Query<(), With<Camera>>,
) -> Option<Entity> {
    named.0.map_or_else(
        || default.get(),
        |camera| cameras.contains(camera).then_some(camera),
    )
}

/// Spawn roots only once a camera exists: each must carry `UiTargetCamera` from
/// its spawn bundle, or an app's `Add<Node>` observer takes it for the app's.
fn maintain_overlay(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut aim: ResMut<OverlayAim>,
    named: Res<OverlayCamera>,
    default: DefaultUiCamera,
    cameras: Query<(), With<Camera>>,
    theme: Res<OverlayTheme>,
    roots: Query<(Entity, Option<&UiTargetCamera>), With<OverlayRoot>>,
) {
    let wanted = wanted_camera(*named, &default, &cameras);
    match (aim.0, wanted) {
        (None, Some(camera)) => {
            spawn_pointer_marks(&mut commands, &mut images, &theme, camera);
            spawn_caption_strip(&mut commands, &theme, camera);
            spawn_checkpoint_flash(&mut commands, &theme, camera);
            spawn_pick_outlines(&mut commands, &theme, camera);
        }
        (Some(_), None) => {
            for (entity, _) in &roots {
                commands.entity(entity).despawn();
            }
        }
        (Some(_), Some(camera)) => {
            for (entity, aimed) in &roots {
                if aimed.is_none_or(|aimed| aimed.0 != camera) {
                    commands.entity(entity).insert(UiTargetCamera(camera));
                }
            }
        }
        (None, None) => {}
    }
    if aim.0 != wanted {
        aim.0 = wanted;
    }
}
