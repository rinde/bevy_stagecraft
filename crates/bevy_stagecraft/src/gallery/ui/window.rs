//! The Scenarios window: its size, camera, root and place on the screen.

use bevy::{
    camera::{Camera2d, RenderTarget},
    color::Color,
    ecs::{
        component::Component,
        query::{With, Without},
        system::{Commands, Local, Query, Res},
    },
    math::{DVec2, IVec2},
    text::TextColor,
    ui::{BackgroundColor, FlexDirection, Node, UiRect, UiTargetCamera, Val, px, widget::Text},
    window::{
        Monitor, PrimaryMonitor, PrimaryWindow, Window, WindowPosition, WindowRef, WindowResolution,
    },
};

use super::{
    StatusLine,
    controls::{Control, button, spawn_controls},
    layout::spawn_panels,
    widgets::{DIM, GAP, PADDING, TEXT, font, label, row},
};
use crate::{
    gallery::{Gallery, GalleryState, input},
    targets::NotUnderTest,
};

pub const SCENARIOS_WINDOW_SIZE: (u32, u32) = (460, 800);

/// The Scenarios window's size, in logical pixels, under [`GalleryPlugin::with_recording_only`].
///
/// [`GalleryPlugin::with_recording_only`]: crate::gallery::GalleryPlugin::with_recording_only
pub const RECORDING_WINDOW_SIZE: (u32, u32) = (360, 240);

/// Marks a gallery that shows only the recording button and the status line.
#[derive(bevy::ecs::resource::Resource, Debug, Clone, Copy)]
pub(in crate::gallery) struct RecordingOnly;

const BACKGROUND: Color = Color::srgb(0.1, 0.11, 0.14);

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct ScenariosWindow;

/// Renders to the Scenarios window only, so it is never the default UI camera.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct ScenariosCamera;

/// Places it at the top, not the middle: macOS pushes windows that overlap the
/// menu bar or Dock. Waits for the monitors; Wayland places windows itself.
pub(in crate::gallery) fn place_scenarios_window(
    mut done: Local<bool>,
    monitors: Query<&Monitor, With<PrimaryMonitor>>,
    mut primary: Query<&mut Window, (With<PrimaryWindow>, Without<ScenariosWindow>)>,
    mut scenarios: Query<&mut Window, With<ScenariosWindow>>,
) {
    if *done {
        return;
    }
    let (Some(monitor), Some(mut primary), Some(mut scenarios)) = (
        monitors.iter().next(),
        primary.iter_mut().next(),
        scenarios.iter_mut().next(),
    ) else {
        return;
    };
    let physical = |window: &Window| {
        (DVec2::new(f64::from(window.width()), f64::from(window.height())) * monitor.scale_factor)
            .round()
            .as_ivec2()
    };
    let (left, right) = (physical(&scenarios), physical(&primary));
    let pair = left.x.saturating_add(right.x);
    let screen = i32::try_from(monitor.physical_width).unwrap_or(i32::MAX);
    let corner = monitor
        .physical_position
        .saturating_add(IVec2::new(screen.saturating_sub(pair).max(0) / 2, 0));
    scenarios.position = WindowPosition::At(corner);
    primary.position = WindowPosition::At(corner.saturating_add(IVec2::new(left.x, 0)));
    *done = true;
}

pub(in crate::gallery) fn spawn_window(
    mut commands: Commands,
    gallery: Res<Gallery>,
    state: Res<GalleryState>,
    recording_only: Option<Res<RecordingOnly>>,
) {
    let recording_only = recording_only.is_some();
    let (width, height) = if recording_only {
        RECORDING_WINDOW_SIZE
    } else {
        SCENARIOS_WINDOW_SIZE
    };
    let window = commands
        .spawn((
            ScenariosWindow,
            Window {
                title: "Scenarios".into(),
                resolution: WindowResolution::new(width, height),
                ..Window::default()
            },
        ))
        .id();
    let camera = commands
        .spawn((
            ScenariosCamera,
            NotUnderTest,
            Camera2d,
            RenderTarget::Window(WindowRef::Entity(window)),
        ))
        .id();
    commands
        .spawn((
            NotUnderTest,
            UiTargetCamera(camera),
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                // The implicit grid's auto row grows to its content (taffy, Bevy
                // 0.20): fix it or a long catalog stretches the root.
                min_height: px(0),
                flex_direction: FlexDirection::Column,
                row_gap: px(GAP),
                padding: UiRect::all(px(PADDING * 2.0)),
                ..Node::default()
            },
            BackgroundColor(BACKGROUND),
        ))
        .observe(input::keep_app_focus)
        .with_children(|root| {
            if recording_only {
                label(root, "Scenarios", TEXT);
                row(root, |row| {
                    button(row, Control::Record, &state);
                    button(row, Control::RetrySave, &state);
                });
            } else {
                row(root, |row| {
                    label(row, "Scenarios", TEXT);
                    button(row, Control::RunAll, &state);
                    button(row, Control::RunFailed, &state);
                });
                spawn_controls(root, &state, &gallery);
            }
            root.spawn((
                StatusLine,
                NotUnderTest,
                Text::new(""),
                font(),
                TextColor(DIM),
            ));
            if recording_only {
                return;
            }
            spawn_panels(root, &gallery, &state);
        });
}
