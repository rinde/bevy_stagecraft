//! The caption strip, and the checkpoint notice that shares it.

use bevy::{
    camera::visibility::Visibility,
    color::{Alpha, Color},
    ecs::{
        change_detection::DetectChangesMut,
        component::Component,
        entity::Entity,
        message::MessageReader,
        query::{With, Without},
        resource::Resource,
        system::{Commands, Query, Res, ResMut},
    },
    picking::Pickable,
    text::{FontSize, TextColor, TextFont},
    ui::{
        AlignItems, BackgroundColor, Display, FlexDirection, GlobalZIndex, Node, PositionType,
        UiRect, UiTargetCamera, px, widget::Text,
    },
};

use super::{EffectFrames, OVERLAY_Z_INDEX, OverlayRoot, OverlayTheme, write_text};
use crate::{
    player::{CheckRecord, Outcome, ScenarioReport},
    session::{CheckpointTaken, SessionRecorder},
    targets::NotUnderTest,
    wording::{TargetDescriptions, current_step_text},
};

pub const CAPTION_HEIGHT: f32 = 56.0;
pub const CAPTION_PADDING: f32 = 8.0;
pub const CHECKPOINT_FLASH_FRAMES: u16 = 24;
pub const CHECKPOINT_CAPTION_FRAMES: u16 = 150;

#[must_use]
pub fn checks_text(checks: &[CheckRecord], theme: &OverlayTheme) -> String {
    checks
        .iter()
        .map(|check| {
            let mark = match check.outcome {
                Outcome::Pass => &theme.pass_mark,
                Outcome::Fail(_) => &theme.fail_mark,
                Outcome::Skipped => &theme.skipped_mark,
            };
            format!("{mark} {}", check.name)
        })
        .collect::<Vec<_>>()
        .join("  ")
}

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OverlayCaptionStrip;

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OverlayCaptionText;

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OverlayStepText;

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OverlayChecksText;

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OverlayCheckpointFlash;

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OverlayCheckpointText;

#[derive(Resource, Debug, Default)]
pub(super) struct CheckpointNotice {
    flash_age: Option<u16>,
    /// The frames the line has carried the caption, and the caption.
    shown: Option<(u16, String)>,
}

#[must_use]
pub fn checkpoint_text(taken: &CheckpointTaken) -> String {
    let checks = match taken.candidates {
        0 => "nothing changed".to_owned(),
        1 => "1 check suggested".to_owned(),
        many => format!("{many} checks suggested"),
    };
    format!("Checkpoint {}: {checks}", taken.number)
}

/// ASCII only: the bundled font has no more.
#[must_use]
pub fn naming_text(number: usize, typed: &str) -> String {
    format!("Name checkpoint {number} (Enter keeps, Esc skips): {typed}_")
}

/// ASCII only: the bundled font has no more.
#[must_use]
pub fn recording_name_text(typed: &str) -> String {
    format!("Name the recording (Enter keeps, Esc skips): {typed}_")
}

#[derive(Debug, Clone, Copy)]
enum LineMarker {
    Caption,
    Step,
    Checks,
    Checkpoint,
}

pub(super) fn spawn_caption_strip(commands: &mut Commands, theme: &OverlayTheme, camera: Entity) {
    let target = UiTargetCamera(camera);
    let z = GlobalZIndex(OVERLAY_Z_INDEX);
    let text_font = TextFont {
        font: theme.font.clone(),
        font_size: FontSize::Px(theme.font_size),
        ..TextFont::default()
    };
    commands
        .spawn((
            OverlayCaptionStrip,
            OverlayRoot,
            NotUnderTest,
            target,
            Node {
                position_type: PositionType::Absolute,
                left: px(0),
                right: px(0),
                bottom: px(0),
                min_height: px(CAPTION_HEIGHT),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Start,
                padding: UiRect::all(px(CAPTION_PADDING)),
                ..Node::default()
            },
            BackgroundColor(theme.caption_background),
            Pickable::IGNORE,
            z,
        ))
        .with_children(|strip| {
            let mut line = |marker: LineMarker, color: Color| {
                let mut line = strip.spawn((
                    Text::new(""),
                    text_font.clone(),
                    TextColor(color),
                    Pickable::IGNORE,
                ));
                match marker {
                    LineMarker::Caption => line.insert(OverlayCaptionText),
                    LineMarker::Step => line.insert(OverlayStepText),
                    LineMarker::Checks => line.insert(OverlayChecksText),
                    LineMarker::Checkpoint => line.insert(OverlayCheckpointText),
                };
            };
            line(LineMarker::Caption, theme.caption_text);
            line(LineMarker::Step, theme.step_text);
            line(LineMarker::Checks, theme.pass_text);
            line(LineMarker::Checkpoint, theme.checkpoint_text);
        });
}

pub(super) fn spawn_checkpoint_flash(
    commands: &mut Commands,
    theme: &OverlayTheme,
    camera: Entity,
) {
    commands.spawn((
        OverlayCheckpointFlash,
        OverlayRoot,
        NotUnderTest,
        UiTargetCamera(camera),
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            top: px(0),
            bottom: px(0),
            ..Node::default()
        },
        BackgroundColor(theme.checkpoint_flash.with_alpha(0.0)),
        Pickable::IGNORE,
        Visibility::Hidden,
        GlobalZIndex(OVERLAY_Z_INDEX),
    ));
}

/// Counts [`EffectFrames`], never a clock: runners whose updates are script frames must agree.
pub(super) fn show_checkpoint(
    frames: Res<EffectFrames>,
    mut taken: MessageReader<CheckpointTaken>,
    mut notice: ResMut<CheckpointNotice>,
    theme: Res<OverlayTheme>,
    recorder: Option<Res<SessionRecorder>>,
    mut flash: Query<(&mut BackgroundColor, &mut Visibility), With<OverlayCheckpointFlash>>,
    mut line: Query<(&mut Text, &mut TextColor), With<OverlayCheckpointText>>,
) {
    // The prompt takes the line for as long as it is open.
    let prompt = recorder.as_deref().and_then(|recorder| {
        recorder
            .naming()
            .map(|typed| naming_text(recorder.checkpoints_taken(), typed))
            .or_else(|| recorder.naming_recording().map(recording_name_text))
    });
    if let Some(latest) = taken.read().last() {
        notice.flash_age = Some(0);
        notice.shown = Some((0, checkpoint_text(latest)));
    } else if let Some(age) = notice.flash_age.as_mut() {
        *age = age.saturating_add(frames.notice.into());
    }
    if prompt.is_none()
        && let Some((shown_for, _)) = notice.shown.as_mut()
    {
        *shown_for = shown_for.saturating_add(frames.notice.into());
    }
    if notice
        .shown
        .as_ref()
        .is_some_and(|(frames, _)| *frames > CHECKPOINT_CAPTION_FRAMES)
    {
        notice.shown = None;
    }
    let fading = notice
        .flash_age
        .filter(|age| *age < CHECKPOINT_FLASH_FRAMES);
    for (mut color, mut visibility) in &mut flash {
        if let Some(age) = fading {
            let left = 1.0 - f32::from(age) / f32::from(CHECKPOINT_FLASH_FRAMES);
            color.set_if_neq(BackgroundColor(
                theme
                    .checkpoint_flash
                    .with_alpha(theme.checkpoint_flash.alpha() * left),
            ));
            visibility.set_if_neq(Visibility::Inherited);
        } else {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
    let caption = prompt.as_deref().unwrap_or_else(|| {
        notice
            .shown
            .as_ref()
            .map_or("", |(_, caption)| caption.as_str())
    });
    for (mut text, mut color) in &mut line {
        write_text(&mut text, caption);
        color.set_if_neq(TextColor(theme.checkpoint_text));
    }
}

pub(super) fn update_caption(
    report: Res<ScenarioReport>,
    notice: Res<CheckpointNotice>,
    theme: Res<OverlayTheme>,
    descriptions: Res<TargetDescriptions>,
    recorder: Option<Res<SessionRecorder>>,
    mut strip: Query<&mut Node, With<OverlayCaptionStrip>>,
    mut caption: Query<
        &mut Text,
        (
            With<OverlayCaptionText>,
            Without<OverlayStepText>,
            Without<OverlayChecksText>,
        ),
    >,
    mut step: Query<
        &mut Text,
        (
            With<OverlayStepText>,
            Without<OverlayCaptionText>,
            Without<OverlayChecksText>,
        ),
    >,
    mut checks: Query<
        (&mut Text, &mut TextColor),
        (
            With<OverlayChecksText>,
            Without<OverlayCaptionText>,
            Without<OverlayStepText>,
        ),
    >,
) {
    let step_text = current_step_text(&report, &descriptions).unwrap_or_default();
    let checks_text = checks_text(&report.checks, &theme);
    let failed = report
        .checks
        .iter()
        .any(|check| matches!(check.outcome, Outcome::Fail(_)));
    for mut text in &mut caption {
        write_text(&mut text, report.caption.as_deref().unwrap_or_default());
    }
    for mut text in &mut step {
        write_text(&mut text, &step_text);
    }
    for (mut text, mut color) in &mut checks {
        write_text(&mut text, &checks_text);
        color.set_if_neq(TextColor(if failed {
            theme.fail_text
        } else {
            theme.pass_text
        }));
    }
    let naming = recorder.is_some_and(|recorder| {
        recorder.naming().is_some() || recorder.naming_recording().is_some()
    });
    let display =
        if step_text.is_empty() && checks_text.is_empty() && notice.shown.is_none() && !naming {
            Display::None
        } else {
            Display::Flex
        };
    for node in &mut strip {
        node.map_unchanged(|node| &mut node.display)
            .set_if_neq(display);
    }
}
