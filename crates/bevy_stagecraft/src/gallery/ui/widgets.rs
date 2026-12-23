//! The look of the panels and the parts they are built from.

use bevy::{
    color::Color,
    ecs::{bundle::Bundle, entity::Entity, hierarchy::ChildSpawnerCommands, system::ResMut},
    picking::{events::PointerClick, pointer::PointerButton},
    prelude::On,
    text::{FontSize, TextColor, TextFont},
    ui::{BackgroundColor, BorderRadius, FlexWrap, Node, UiRect, px, widget::Text},
};

use super::controls::{Control, control_action};
use crate::{
    gallery::{GalleryAction, GalleryState},
    overlay::OverlayTheme,
    player::Outcome,
    targets::NotUnderTest,
};

const FONT_SIZE: f32 = 15.0;

pub(super) const PADDING: f32 = 6.0;
pub(super) const GAP: f32 = 6.0;

pub(super) const BUTTON: Color = Color::srgb(0.2, 0.22, 0.28);
pub(super) const BUTTON_ON: Color = Color::srgb(0.2, 0.4, 0.65);

pub(super) const TEXT: Color = Color::srgb(0.9, 0.9, 0.92);

pub(super) const DIM: Color = Color::srgb(0.6, 0.62, 0.68);

pub(super) fn font() -> TextFont {
    TextFont {
        font_size: FontSize::Px(FONT_SIZE),
        ..TextFont::default()
    }
}

pub(super) fn label(
    parent: &mut ChildSpawnerCommands<'_>,
    text: impl Into<String>,
    color: Color,
) -> Entity {
    parent
        .spawn((Text::new(text), font(), TextColor(color), NotUnderTest))
        .id()
}

/// Returns the label's entity.
pub(super) fn clickable(
    parent: &mut ChildSpawnerCommands<'_>,
    marker: impl Bundle,
    text: String,
    action: impl Fn(&GalleryState) -> GalleryAction + Send + Sync + 'static,
) -> Entity {
    let mut text_entity = Entity::PLACEHOLDER;
    parent
        .spawn((
            marker,
            NotUnderTest,
            Node {
                padding: UiRect::axes(px(PADDING * 2.0), px(PADDING)),
                border_radius: BorderRadius::all(px(4)),
                ..Node::default()
            },
            BackgroundColor(BUTTON),
        ))
        .observe(
            move |click: On<PointerClick>, mut state: ResMut<GalleryState>| {
                if click.button == PointerButton::Primary {
                    let action = action(&state);
                    state.request(action);
                }
            },
        )
        .with_children(|button| text_entity = label(button, text, TEXT));
    text_entity
}

pub(super) fn row(
    parent: &mut ChildSpawnerCommands<'_>,
    fill: impl FnOnce(&mut ChildSpawnerCommands<'_>),
) {
    row_with(parent, (), fill);
}

pub(super) fn row_with(
    parent: &mut ChildSpawnerCommands<'_>,
    extra: impl Bundle,
    fill: impl FnOnce(&mut ChildSpawnerCommands<'_>),
) {
    parent
        .spawn((
            NotUnderTest,
            extra,
            Node {
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(GAP),
                row_gap: px(GAP),
                ..Node::default()
            },
        ))
        .with_children(fill);
}

pub(super) fn outcome_mark(outcome: &Outcome, theme: &OverlayTheme) -> (String, Color) {
    match outcome {
        Outcome::Pass => (theme.pass_mark.clone(), theme.pass_text),
        Outcome::Fail(_) => (theme.fail_mark.clone(), theme.fail_text),
        Outcome::Skipped => (theme.skipped_mark.clone(), DIM),
    }
}

pub(super) fn panel_button(
    parent: &mut ChildSpawnerCommands<'_>,
    control: Control,
    text: impl Into<String>,
    on: bool,
) -> (Entity, Entity) {
    let mut line = Entity::PLACEHOLDER;
    let button = parent
        .spawn((
            control,
            NotUnderTest,
            Node {
                padding: UiRect::axes(px(PADDING), px(1)),
                border_radius: BorderRadius::all(px(3)),
                ..Node::default()
            },
            BackgroundColor(if on { BUTTON_ON } else { BUTTON }),
        ))
        .observe(
            move |click: On<PointerClick>, mut state: ResMut<GalleryState>| {
                if click.button == PointerButton::Primary {
                    let action = control_action(control, &state);
                    state.request(action);
                }
            },
        )
        .with_children(|button| {
            line = label(button, text, TEXT);
        })
        .id();
    (button, line)
}
