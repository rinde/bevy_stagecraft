//! The details panel redraws on `DetailsKey`, not every frame; the Scenario tab
//! then rewrites its lines in place, so a click on a step survives playback.
//! The gallery traces unfiltered and the Trace tab filters when drawing.

use bevy::{
    camera::{Camera2d, RenderTarget},
    color::Color,
    ecs::{
        bundle::Bundle,
        component::Component,
        entity::Entity,
        hierarchy::ChildOf,
        hierarchy::ChildSpawnerCommands,
        query::{Has, Or, With, Without},
        system::{Commands, Local, Query, Res, ResMut},
    },
    math::{DVec2, IVec2, Vec2},
    picking::{
        events::PointerClick,
        hover::HoverMap,
        pointer::{PointerButton, PointerId},
    },
    prelude::On,
    text::{FontSize, TextColor, TextFont},
    ui::{
        AlignItems, BackgroundColor, BorderRadius, ComputedNode, Display, FlexDirection, FlexWrap,
        Node, Overflow, ScrollPosition, UiRect, UiTargetCamera, Val, px, widget::Text,
    },
    window::{
        Monitor, PrimaryMonitor, PrimaryWindow, Window, WindowPosition, WindowRef, WindowResolution,
    },
};

use super::{
    Gallery, GalleryAction, GalleryEntry, GalleryState, Speed,
    input::{self, ScenariosScroll, scenarios_pointer},
    pick::spelled,
    state::{GalleryPhase, GalleryTab, NoisePreset, ScenarioResult, Suggestions, TraceWorld},
};
use crate::{
    check::{Check, pick::Picked, suggest::SnapshotChange},
    overlay::OverlayTheme,
    player::{CheckKind, CheckRecord, Outcome, ScenarioPlayer, ScenarioReport, ScenarioStatus},
    scenario::{Scenario, Step, flatten},
    session::SessionRecorder,
    targets::NotUnderTest,
    trace::{ScenarioTrace, StepView, TargetTrace, TraceCaptured, TraceCheck, step_title},
    wording::{TargetDescriptions, step_line},
};

pub const SCENARIOS_WINDOW_SIZE: (u32, u32) = (460, 800);

/// The Scenarios window's size, in logical pixels, under [`GalleryPlugin::with_recording_only`].
///
/// [`GalleryPlugin::with_recording_only`]: super::GalleryPlugin::with_recording_only
pub const RECORDING_WINDOW_SIZE: (u32, u32) = (360, 240);

/// Marks a gallery that shows only the recording button and the status line.
#[derive(bevy::ecs::resource::Resource, Debug, Clone, Copy)]
pub(super) struct RecordingOnly;
const FONT_SIZE: f32 = 15.0;
const PADDING: f32 = 6.0;
const GAP: f32 = 6.0;
/// The least share of the room the catalog and the details panel each keep,
/// however much the other has to show.
const MIN_PANEL_SHARE: f32 = 0.2;
/// How far a panel's height may be off its target before it is set again, in
/// logical pixels. Keeps layout rounding from setting it every frame.
const HEIGHT_TOLERANCE: f32 = 0.5;
/// Indent of a UI tree line per level of depth.
const TREE_INDENT: &str = "  ";

const BACKGROUND: Color = Color::srgb(0.1, 0.11, 0.14);
const BUTTON: Color = Color::srgb(0.2, 0.22, 0.28);
const BUTTON_ON: Color = Color::srgb(0.2, 0.4, 0.65);
const BUTTON_OFF: Color = Color::srgb(0.14, 0.15, 0.19);
const TEXT: Color = Color::srgb(0.9, 0.9, 0.92);
const ERROR: Color = Color::srgb(1.0, 0.4, 0.4);
const DIM: Color = Color::srgb(0.6, 0.62, 0.68);

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct ScenariosWindow;

/// Renders to the Scenarios window only, so it is never the default UI camera.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct ScenariosCamera;

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct GalleryToolbar;

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Control {
    Play,
    StepFrame,
    StepStep,
    Restart,
    Speed(Speed),
    Loop,
    TakeOver,
    Export,
    SaveAsSetup,
    Record,
    RetrySave,
    NewEmpty,
    NewFromCurrent,
    Entry(usize),
    Variant(usize),
    JumpTo(usize),
    Suggestion(usize),
    /// The checkpoint and the check's index in its list.
    CheckpointSuggestion(usize, usize),
    Pick,
    PickTarget(usize),
    PickCheck(usize),
    FormCheck(usize),
    /// The form, the field, and up rather than down.
    FormField(usize, usize, bool),
    Tab(GalleryTab),
    TraceFollow,
    TraceWorld(TraceWorld),
    InspectStep(usize),
    /// The line's index among those listed.
    NoiseType(usize),
    NoisePreset(NoisePreset),
    HiddenChanges,
    Filter,
}

/// Marks a button whose shade is decided where it is spawned, not by
/// [`style_controls`], because what it stands for is not in the state.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct StaticShade;

#[derive(Component, Debug, Clone, Copy)]
pub(super) struct ControlLabel(Control);

#[derive(Component, Debug, Clone, Copy)]
pub(super) struct EntryResult(usize);

#[derive(Component, Debug, Clone, Copy)]
pub(super) struct GroupHeading(usize);

#[derive(Component, Debug, Clone, Copy)]
pub(super) struct StatusLine;

#[derive(Component, Debug, Clone, Copy)]
pub(super) struct Catalogue;

#[derive(Component, Debug, Clone, Copy)]
pub(super) struct Details;

#[derive(Component, Debug, Clone, Copy)]
pub(super) struct Panels;

/// A text of the Scenario tab that the run changes, by its index.
#[derive(Component, Debug, Clone, Copy)]
pub(super) enum ScenarioLine {
    Check(usize),
    Step(usize),
}

#[derive(Component, Debug, Clone, Copy)]
pub(super) struct TabRow;

#[derive(Component, Debug, Clone, Copy)]
pub(super) struct TagFilterRow;

/// Holds the name, so a button keeps its tag when the tags change around it.
#[derive(Component, Debug, Clone)]
pub(super) struct TagButton(Option<String>);

fn font() -> TextFont {
    TextFont {
        font_size: FontSize::Px(FONT_SIZE),
        ..TextFont::default()
    }
}

fn label(parent: &mut ChildSpawnerCommands<'_>, text: impl Into<String>, color: Color) -> Entity {
    parent
        .spawn((Text::new(text), font(), TextColor(color), NotUnderTest))
        .id()
}

fn control_text(control: Control, state: &GalleryState) -> String {
    match control {
        Control::Play => if state.is_playing() { "Pause" } else { "Play" }.into(),
        Control::StepFrame => "Step frame".into(),
        Control::StepStep => "Step to next step".into(),
        Control::Restart => "Restart".into(),
        Control::Speed(speed) => speed.label().into(),
        Control::Loop => format!("Loop: {}", if state.is_looping() { "on" } else { "off" }),
        Control::TakeOver => if state.is_taken_over() {
            "Resume script"
        } else {
            "Take over"
        }
        .into(),
        Control::Export => "Export RON".into(),
        Control::SaveAsSetup => "Save as setup".into(),
        Control::Record => if state.is_recording() {
            "Stop recording"
        } else {
            "Record"
        }
        .into(),
        Control::RetrySave => "Retry save".into(),
        Control::NewEmpty => "New: empty world".into(),
        Control::NewFromCurrent => "New: current state".into(),
        Control::Pick => if state.is_picking() {
            "Stop picking"
        } else {
            "Pick"
        }
        .into(),
        Control::Tab(tab) => tab.label().into(),
        Control::TraceFollow => format!(
            "Follow: {}",
            if state.is_following_trace() {
                "on"
            } else {
                "off"
            }
        ),
        Control::TraceWorld(world) => world.label().into(),
        Control::NoisePreset(preset) => preset.label().into(),
        Control::HiddenChanges => if state.shows_hidden_changes() {
            "Close"
        } else {
            "List"
        }
        .into(),
        Control::Filter => {
            if state.filter().is_empty() && !state.is_filter_focused() {
                "Filter scenarios by name, description or group".into()
            } else if state.is_filter_focused() {
                format!("{}|", state.filter())
            } else {
                state.filter().to_owned()
            }
        }
        Control::Entry(_)
        | Control::NoiseType(_)
        | Control::Variant(_)
        | Control::InspectStep(_)
        | Control::JumpTo(_)
        | Control::Suggestion(_)
        | Control::CheckpointSuggestion(..)
        | Control::PickTarget(_)
        | Control::PickCheck(_)
        | Control::FormCheck(_)
        | Control::FormField(..) => String::new(),
    }
}

const fn control_action(control: Control, state: &GalleryState) -> GalleryAction {
    match control {
        Control::Play => GalleryAction::TogglePlay,
        Control::StepFrame => GalleryAction::StepFrame,
        Control::StepStep => GalleryAction::StepStep,
        Control::Restart => GalleryAction::Restart,
        Control::Speed(speed) => GalleryAction::SetSpeed(speed),
        Control::Loop => GalleryAction::ToggleLoop,
        Control::TakeOver => {
            if state.is_taken_over() {
                GalleryAction::Resume
            } else {
                GalleryAction::TakeOver
            }
        }
        Control::Export => GalleryAction::Export,
        Control::SaveAsSetup => GalleryAction::SaveAsSetup,
        Control::Record => {
            if state.is_recording() {
                GalleryAction::StopRecording
            } else {
                GalleryAction::Record
            }
        }
        Control::RetrySave => GalleryAction::RetrySave,
        Control::NewEmpty => GalleryAction::NewEmpty,
        Control::NewFromCurrent => GalleryAction::NewFromCurrent,
        Control::Entry(index) => GalleryAction::Select(index),
        Control::Variant(index) => GalleryAction::SelectVariant(index),
        Control::JumpTo(step) => GalleryAction::JumpTo(step),
        Control::Suggestion(index) => GalleryAction::ToggleSuggestion(index),
        Control::CheckpointSuggestion(checkpoint, index) => {
            GalleryAction::ToggleCheckpointSuggestion { checkpoint, index }
        }
        Control::Pick => GalleryAction::TogglePick,
        Control::PickTarget(index) => GalleryAction::PickTarget(index),
        Control::PickCheck(index) => GalleryAction::AddPickedCheck(index),
        Control::FormCheck(index) => GalleryAction::AddFormCheck(index),
        Control::FormField(form, field, up) => GalleryAction::StepFormField { form, field, up },
        Control::Tab(tab) => GalleryAction::ShowTab(tab),
        Control::TraceFollow => GalleryAction::ToggleTraceFollow,
        Control::TraceWorld(world) => GalleryAction::ShowTraceWorld(world),
        Control::InspectStep(step) => GalleryAction::InspectStep(step),
        Control::NoiseType(index) => GalleryAction::ToggleType(index),
        Control::NoisePreset(preset) => GalleryAction::UseNoise(preset),
        Control::HiddenChanges => GalleryAction::ToggleHiddenChanges,
        Control::Filter => GalleryAction::FocusFilter,
    }
}

fn button(parent: &mut ChildSpawnerCommands<'_>, control: Control, state: &GalleryState) {
    button_with(parent, control, control_text(control, state), true);
}

/// Kept up to date by [`update_labels`] only when `live`.
fn button_with(parent: &mut ChildSpawnerCommands<'_>, control: Control, text: String, live: bool) {
    let label = clickable(parent, control, text, move |state| {
        control_action(control, state)
    });
    if live {
        parent
            .commands()
            .entity(label)
            .insert(ControlLabel(control));
    }
}

/// Returns the label's entity.
fn clickable(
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

fn tag_button(parent: &mut ChildSpawnerCommands<'_>, tag: Option<String>, text: String) {
    clickable(parent, TagButton(tag.clone()), text, move |_| {
        GalleryAction::SelectTag(tag.clone())
    });
}

/// Stays while a tag is chosen, so "all" can drop one no entry carries.
fn tag_row_node(tags: &[String], state: &GalleryState) -> Node {
    Node {
        display: if tags.is_empty() && state.tag().is_none() {
            Display::None
        } else {
            Display::Flex
        },
        flex_wrap: FlexWrap::Wrap,
        column_gap: px(GAP),
        row_gap: px(GAP),
        ..Node::default()
    }
}

fn spawn_tag_buttons(row: &mut ChildSpawnerCommands<'_>, tags: Vec<String>) {
    label(row, "Tag", DIM);
    tag_button(row, None, "all".into());
    for tag in tags {
        tag_button(row, Some(tag.clone()), tag);
    }
}

fn row(parent: &mut ChildSpawnerCommands<'_>, fill: impl FnOnce(&mut ChildSpawnerCommands<'_>)) {
    row_with(parent, (), fill);
}

fn row_with(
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

/// Places it at the top, not the middle: macOS pushes windows that overlap the
/// menu bar or Dock. Waits for the monitors; Wayland places windows itself.
pub(super) fn place_scenarios_window(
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

fn spawn_controls(root: &mut ChildSpawnerCommands<'_>, state: &GalleryState, gallery: &Gallery) {
    if gallery.variant_count() > 1 {
        row(root, |row| {
            label(row, "Variant", DIM);
            for (index, variant) in gallery.variant_list().iter().enumerate() {
                button_with(row, Control::Variant(index), variant.to_string(), false);
            }
        });
    }
    let tags = gallery.tags();
    root.spawn((TagFilterRow, NotUnderTest, tag_row_node(&tags, state)))
        .with_children(|row| spawn_tag_buttons(row, tags));
    row(root, |row| {
        button(row, Control::Play, state);
        button(row, Control::StepFrame, state);
        button(row, Control::StepStep, state);
        button(row, Control::Restart, state);
    });
    row(root, |row| {
        for speed in Speed::ALL {
            button(row, Control::Speed(speed), state);
        }
        button(row, Control::Loop, state);
    });
    root.spawn((
        GalleryToolbar,
        NotUnderTest,
        Node {
            flex_wrap: FlexWrap::Wrap,
            column_gap: px(GAP),
            row_gap: px(GAP),
            ..Node::default()
        },
    ))
    .with_children(|row| {
        button(row, Control::TakeOver, state);
        button(row, Control::Export, state);
        button(row, Control::SaveAsSetup, state);
        button(row, Control::Record, state);
        button(row, Control::RetrySave, state);
        button(row, Control::NewEmpty, state);
        button(row, Control::NewFromCurrent, state);
        button(row, Control::Pick, state);
    });
    row(root, |row| {
        label(row, "Filter", DIM);
        button(row, Control::Filter, state);
    });
}

pub(super) fn spawn_window(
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
            label(root, "Scenarios", TEXT);
            if recording_only {
                row(root, |row| {
                    button(row, Control::Record, &state);
                    button(row, Control::RetrySave, &state);
                });
            } else {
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

fn spawn_panels(root: &mut ChildSpawnerCommands<'_>, gallery: &Gallery, state: &GalleryState) {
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

pub(super) fn rebuild_catalogue(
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

fn spawn_catalogue(list: &mut ChildSpawnerCommands<'_>, gallery: &Gallery) {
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
                    label(head, entry.scenario.name(), name_color);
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

/// A click on it still asks for its action, which is refused in the status line.
const fn is_disabled(control: Control, state: &GalleryState) -> bool {
    matches!(control, Control::SaveAsSetup) && !state.can_save_as_setup()
}

pub(super) fn style_controls(
    state: Res<GalleryState>,
    gallery: Res<Gallery>,
    recorder: Option<Res<SessionRecorder>>,
    mut buttons: Query<(&Control, &mut BackgroundColor, &mut Node), Without<StaticShade>>,
    mut tag_buttons: Query<(&TagButton, &mut BackgroundColor), Without<Control>>,
) {
    let tag = state.tag_in_force(&gallery);
    for (TagButton(own), mut color) in &mut tag_buttons {
        let wanted = if own.as_deref() == tag {
            BUTTON_ON
        } else {
            BUTTON
        };
        if color.0 != wanted {
            color.0 = wanted;
        }
    }
    for (control, mut color, mut node) in &mut buttons {
        if matches!(control, Control::RetrySave) {
            let unsaved = recorder
                .as_ref()
                .is_some_and(|recorder| !recorder.unsaved().is_empty());
            let display = if unsaved {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        }
        let on = match control {
            Control::Play => state.is_playing(),
            Control::Speed(speed) => state.speed() == *speed,
            Control::Loop => state.is_looping(),
            Control::TakeOver => state.is_taken_over(),
            Control::Record => state.is_recording(),
            Control::Entry(index) => state.selected() == Some(*index),
            Control::Variant(index) => state.variant() == *index,
            Control::Suggestion(index) => state
                .suggestions()
                .is_some_and(|suggestions| suggestions.is_ticked(*index)),
            Control::CheckpointSuggestion(checkpoint, index) => state
                .suggestions()
                .is_some_and(|suggestions| suggestions.is_checkpoint_ticked(*checkpoint, *index)),
            Control::Pick => state.is_picking(),
            Control::Tab(tab) => state.tab() == *tab,
            Control::TraceFollow => state.is_following_trace(),
            Control::TraceWorld(world) => state.trace_world() == *world,
            Control::NoisePreset(preset) => state.noise_preset() == Some(*preset),
            Control::HiddenChanges => state.shows_hidden_changes(),
            Control::Filter => state.is_filter_focused(),
            Control::PickTarget(index) => state
                .picked()
                .is_some_and(|picked| picked.chosen() == *index),
            Control::PickCheck(index) => state.picked().is_some_and(|picked| {
                picked
                    .checks()
                    .get(*index)
                    .is_some_and(|check| picked.is_added(check))
            }),
            Control::FormCheck(index) => state.picked().is_some_and(|picked| {
                picked
                    .forms()
                    .get(*index)
                    .and_then(|form| form.check.as_ref().ok())
                    .is_some_and(|check| picked.is_added(check))
            }),
            Control::InspectStep(_)
            | Control::NoiseType(_)
            | Control::JumpTo(_)
            | Control::StepFrame
            | Control::StepStep
            | Control::Restart
            | Control::Export
            | Control::SaveAsSetup
            | Control::RetrySave
            | Control::NewEmpty
            | Control::NewFromCurrent
            | Control::FormField(..) => false,
        };
        let wanted = if is_disabled(*control, &state) {
            BUTTON_OFF
        } else if on {
            BUTTON_ON
        } else {
            BUTTON
        };
        if color.0 != wanted {
            color.0 = wanted;
        }
    }
}

pub(super) fn filter_entries(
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

pub(super) fn update_labels(
    state: Res<GalleryState>,
    report: Res<ScenarioReport>,
    theme: Res<OverlayTheme>,
    gallery: Res<Gallery>,
    mut labels: Query<
        (&ControlLabel, &mut Text, &mut TextColor),
        (Without<EntryResult>, Without<StatusLine>),
    >,
    mut results: Query<
        (&EntryResult, &mut Text, &mut TextColor),
        (Without<ControlLabel>, Without<StatusLine>),
    >,
    mut status: Query<
        &mut Text,
        (
            With<StatusLine>,
            Without<ControlLabel>,
            Without<EntryResult>,
        ),
    >,
) {
    for (ControlLabel(control), mut text, mut color) in &mut labels {
        let wanted = control_text(*control, &state);
        if text.0 != wanted {
            text.0 = wanted;
        }
        let placeholder = matches!(control, Control::Filter)
            && state.filter().is_empty()
            && !state.is_filter_focused();
        let tint = if is_disabled(*control, &state) || placeholder {
            DIM
        } else {
            TEXT
        };
        if color.0 != tint {
            color.0 = tint;
        }
    }
    for (EntryResult(index), mut text, mut color) in &mut results {
        let (mark, tint) = match state.result(*index) {
            Some(ScenarioResult::Passed) => (theme.pass_mark.clone(), theme.pass_text),
            Some(ScenarioResult::Failed) => (theme.fail_mark.clone(), theme.fail_text),
            Some(ScenarioResult::Skipped) | None => (theme.skipped_mark.clone(), DIM),
        };
        if text.0 != mark {
            text.0 = mark;
        }
        color.0 = tint;
    }
    let mut line = status_text(&state, &report, &gallery);
    // Not written to `state.status`, which a restart or the next action replaces.
    if let Some(tag) = state.tag().filter(|tag| !gallery.has_tag(tag)) {
        line = format!("No scenario is tagged #{tag}, showing all. {line}");
    }
    for mut text in &mut status {
        if text.0 != line {
            text.0.clone_from(&line);
        }
    }
}

fn status_text(state: &GalleryState, report: &ScenarioReport, gallery: &Gallery) -> String {
    if !state.status().is_empty() {
        return state.status().to_owned();
    }
    let Some(entry) = state.selected().and_then(|index| gallery.get(index)) else {
        return "Pick a scenario to play it".into();
    };
    let reached = report
        .steps
        .iter()
        .filter(|record| !matches!(record.outcome, Outcome::Skipped))
        .count();
    let mode = if state.is_taken_over() {
        "taken over: the real mouse and keyboard have the app"
    } else {
        match state.phase() {
            GalleryPhase::Idle | GalleryPhase::Settling(_) => "starting",
            GalleryPhase::Running if state.is_playing() => "playing",
            GalleryPhase::Running => "paused",
            GalleryPhase::Finished(_) => {
                match report.status(entry.scenario.should_fail_reason().is_some()) {
                    ScenarioStatus::Passed => "finished, passed",
                    ScenarioStatus::Failed => "finished, failed",
                    ScenarioStatus::FailedAsExpected => "finished, failed as expected",
                    ScenarioStatus::PassedUnexpectedly => "finished, passed unexpectedly",
                }
            }
        }
    };
    let name = gallery.variant(state.variant()).map_or_else(
        || entry.scenario.name().to_owned(),
        |variant| variant.label(entry.scenario.name()),
    );
    format!("{name}: {mode} (step {reached}/{})", report.steps.len())
}

/// Both get half unless one needs less; the other gets the rest. Neither gets
/// less than [`MIN_PANEL_SHARE`] of the room.
pub(super) fn share_room(catalogue: f32, details: f32, room: f32) -> (f32, f32) {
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
pub(super) fn split_panels(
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

pub(super) fn scroll_catalogue(
    mut scroll: ResMut<ScenariosScroll>,
    hovers: Option<Res<HoverMap>>,
    parents: Query<&ChildOf>,
    details: Query<Entity, With<Details>>,
    mut lists: Query<(&mut ScrollPosition, Has<Details>), Or<(With<Catalogue>, With<Details>)>>,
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
    for (mut position, is_details) in &mut lists {
        if is_details == over_details {
            position.0 = Vec2::new(0.0, (position.0.y - scroll.0).max(0.0));
        }
    }
    scroll.0 = 0.0;
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct DetailsKey {
    selected: Option<usize>,
    suggestions: Option<Suggestions>,
    picking: bool,
    picked: Option<Picked>,
    revision: u32,
    tab: GalleryTab,
    trace: Option<TraceKey>,
}

/// What the run changes on the Scenario tab. A change here must not respawn rows.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct RunKey {
    steps: Vec<Outcome>,
    checks: Vec<CheckRecord>,
}

#[derive(Debug, Clone, PartialEq)]
struct TraceKey {
    step: Option<usize>,
    follow: bool,
    world: TraceWorld,
    outcomes: Vec<Outcome>,
    points: usize,
    trace_revision: u32,
    found: (Vec<TargetTrace>, Vec<TraceCheck>, Vec<TraceCaptured>),
}

pub(super) fn followed_step(report: &ScenarioReport, player: Option<&ScenarioPlayer>) -> usize {
    let last = report.steps.len().saturating_sub(1);
    player.filter(|player| player.is_active()).map_or_else(
        || {
            report
                .steps
                .iter()
                .position(|record| matches!(record.outcome, Outcome::Fail(_)))
                .unwrap_or(last)
        },
        |player| player.steps_started().saturating_sub(1).min(last),
    )
}

fn shown_step(
    state: &GalleryState,
    report: &ScenarioReport,
    player: Option<&ScenarioPlayer>,
) -> Option<usize> {
    let last = report.steps.len().checked_sub(1)?;
    Some(
        state
            .trace_step()
            .map_or_else(|| followed_step(report, player), |step| step.min(last)),
    )
}

fn redraw(
    commands: &mut Commands,
    details: &Query<Entity, With<Details>>,
    fill: impl Fn(&mut ChildSpawnerCommands<'_>),
) {
    for entity in details {
        commands
            .entity(entity)
            .despawn_children()
            .with_children(|panel| fill(panel));
    }
}

fn outcomes(report: &ScenarioReport) -> Vec<Outcome> {
    report
        .steps
        .iter()
        .map(|record| record.outcome.clone())
        .collect()
}

fn trace_key(
    state: &GalleryState,
    report: &ScenarioReport,
    trace: Option<&ScenarioTrace>,
    step: Option<usize>,
) -> TraceKey {
    TraceKey {
        step,
        follow: state.is_following_trace(),
        world: state.trace_world(),
        outcomes: outcomes(report),
        points: trace.map_or(0, |trace| trace.points().len()),
        trace_revision: state.trace_revision,
        found: step
            .and_then(|step| trace?.step(step))
            .map_or_default(|step| {
                (
                    step.targets.clone(),
                    step.checks.clone(),
                    step.captured.clone(),
                )
            }),
    }
}

fn step_titles(
    report: &ScenarioReport,
    descriptions: &TargetDescriptions,
) -> Vec<(String, Outcome)> {
    (0..report.steps.len())
        .filter_map(|index| {
            let title = step_title(index, &report.steps, descriptions)?;
            Some((title, report.steps.get(index)?.outcome.clone()))
        })
        .collect()
}

pub(super) fn update_details(
    mut commands: Commands,
    mut state: ResMut<GalleryState>,
    report: Res<ScenarioReport>,
    gallery: Res<Gallery>,
    theme: Res<OverlayTheme>,
    descriptions: Option<Res<TargetDescriptions>>,
    player: Option<Res<ScenarioPlayer>>,
    details: Query<Entity, With<Details>>,
    mut lines: Query<(&ScenarioLine, &mut Text, &mut TextColor)>,
    mut shown: Local<Option<DetailsKey>>,
    mut drawn: Local<Option<RunKey>>,
) {
    let tracing_tab =
        state.tab() == GalleryTab::Trace && !state.is_picking() && state.suggestions().is_none();
    let trace = state
        .trace()
        .or_else(|| player.as_deref().and_then(ScenarioPlayer::trace));
    let step = shown_step(&state, &report, player.as_deref());
    let trace_key = tracing_tab.then(|| trace_key(&state, &report, trace, step));
    let key = DetailsKey {
        selected: state.selected(),
        suggestions: state.suggestions().cloned(),
        picking: state.is_picking(),
        picked: state.picked().cloned(),
        revision: state.revision,
        tab: state.tab(),
        trace: trace_key,
    };
    let run = (!tracing_tab).then(|| RunKey {
        steps: outcomes(&report),
        checks: report.checks.clone(),
    });
    let rebuild = shown.as_ref() != Some(&key);
    if !rebuild && *drawn == run {
        return;
    }
    *shown = Some(key);
    *drawn = run;
    if !rebuild {
        if let Some(entry) = state.selected().and_then(|index| gallery.get(index)) {
            let descriptions = descriptions.as_deref().cloned().unwrap_or_default();
            rewrite_scenario(&mut lines, &entry.scenario, &report, &theme, &descriptions);
        }
        return;
    }
    if state.is_picking() {
        let destination = if state.is_recording() {
            "the recording, here"
        } else {
            "the expect"
        };
        redraw(&mut commands, &details, |panel| {
            spawn_pick_panel(panel, state.picked(), destination, &theme);
        });
        return;
    }
    if let Some(suggestions) = state.suggestions() {
        redraw(&mut commands, &details, |panel| {
            spawn_checklist(panel, suggestions);
        });
        return;
    }
    let descriptions = descriptions.as_deref().cloned().unwrap_or_default();
    if tracing_tab {
        let view = step.zip(trace).and_then(|(step, trace)| {
            StepView::new(step, &report.steps, trace, &descriptions, state.noise())
        });
        let titles = step_titles(&report, &descriptions);
        let types = noise_types(view.as_ref(), state.shows_hidden_changes());
        redraw(&mut commands, &details, |panel| {
            spawn_trace_panel(panel, &titles, view.as_ref(), &state, &theme);
        });
        if state.noise_types != types {
            state.noise_types = types;
        }
        return;
    }
    let Some(entry) = state.selected().and_then(|index| gallery.get(index)) else {
        redraw(&mut commands, &details, |panel| {
            label(panel, "Pick a scenario to see its checks and steps", DIM);
        });
        return;
    };
    redraw(&mut commands, &details, |panel| {
        spawn_scenario(panel, entry, &report, &theme, &descriptions);
    });
}

fn spawn_scenario(
    panel: &mut ChildSpawnerCommands<'_>,
    entry: &GalleryEntry,
    report: &ScenarioReport,
    theme: &OverlayTheme,
    descriptions: &TargetDescriptions,
) {
    let scenario = &entry.scenario;
    label(panel, scenario.name(), TEXT);
    if !entry.description.is_empty() {
        label(panel, entry.description.clone(), DIM);
    }
    let checks = check_lines(scenario, report, theme);
    if checks.is_empty() {
        label(panel, "No checks", DIM);
    }
    for (index, (words, tint)) in checks.into_iter().enumerate() {
        let line = label(panel, words, tint);
        panel
            .commands()
            .entity(line)
            .insert(ScenarioLine::Check(index));
    }
    let steps = step_lines(scenario, report, theme, descriptions);
    if !steps.is_empty() {
        label(panel, "Steps (click to play up to one and pause)", DIM);
    }
    for (index, words) in steps.into_iter().enumerate() {
        let (_, line) = panel_button(panel, Control::JumpTo(index), words, false);
        panel
            .commands()
            .entity(line)
            .insert(ScenarioLine::Step(index));
    }
}

fn rewrite_scenario(
    lines: &mut Query<(&ScenarioLine, &mut Text, &mut TextColor)>,
    scenario: &Scenario,
    report: &ScenarioReport,
    theme: &OverlayTheme,
    descriptions: &TargetDescriptions,
) {
    let checks = check_lines(scenario, report, theme);
    let steps = step_lines(scenario, report, theme, descriptions);
    for (line, mut text, mut color) in lines {
        let wanted = match *line {
            ScenarioLine::Check(index) => checks.get(index).cloned(),
            ScenarioLine::Step(index) => steps.get(index).map(|words| (words.clone(), TEXT)),
        };
        let Some((words, tint)) = wanted else {
            continue;
        };
        if text.0 != words {
            text.0 = words;
        }
        if color.0 != tint {
            color.0 = tint;
        }
    }
}

fn outcome_mark(outcome: &Outcome, theme: &OverlayTheme) -> (String, Color) {
    match outcome {
        Outcome::Pass => (theme.pass_mark.clone(), theme.pass_text),
        Outcome::Fail(_) => (theme.fail_mark.clone(), theme.fail_text),
        Outcome::Skipped => (theme.skipped_mark.clone(), DIM),
    }
}

const MAX_CHANGES: usize = 30;

/// A real app's tree has hundreds of lines, each an entity.
const MAX_TREE_LINES: usize = 150;

fn spawn_trace_panel(
    panel: &mut ChildSpawnerCommands<'_>,
    titles: &[(String, Outcome)],
    view: Option<&StepView<'_>>,
    state: &GalleryState,
    theme: &OverlayTheme,
) {
    let Some(view) = view else {
        let words = if state.selected().is_none() {
            "Pick a scenario to trace it"
        } else {
            "No trace yet: it fills in as the script plays"
        };
        label(panel, words, DIM);
        return;
    };
    row(panel, |row| {
        panel_button(
            row,
            Control::TraceFollow,
            control_text(Control::TraceFollow, state),
            state.is_following_trace(),
        );
        for world in TraceWorld::ALL {
            panel_button(
                row,
                Control::TraceWorld(world),
                control_text(Control::TraceWorld(world), state),
                state.trace_world() == world,
            );
        }
        panel_button(
            row,
            Control::JumpTo(view.index),
            "Jump to the start of it",
            false,
        );
    });
    let (mark, tint) = outcome_mark(&view.outcome, theme);
    label(panel, format!("{mark} {}", view.title), tint);
    if let Some(why) = view.failure() {
        label(panel, why, theme.fail_text);
    }
    if !view.ran() {
        label(panel, "Never ran", DIM);
    }
    for target in view.targets {
        let tint = if target.is_found() {
            TEXT
        } else {
            theme.fail_text
        };
        label(
            panel,
            format!("target {}: {}", target.target, target.answer()),
            tint,
        );
    }
    for captured in view.captured {
        label(panel, format!("captured {}", captured.describe()), TEXT);
    }
    for check in view.checks {
        let (mark, tint) = outcome_mark(&check.outcome, theme);
        let why = match check.failure() {
            "" => String::new(),
            message => format!(": {message}"),
        };
        label(panel, format!("{mark} {}{why}", check.name), tint);
    }
    spawn_trace_changes(panel, view, state);
    label(panel, "Steps (click to look at one)", DIM);
    for (index, (title, outcome)) in titles.iter().enumerate() {
        let (mark, _) = outcome_mark(outcome, theme);
        let (button, _) = panel_button(
            panel,
            Control::InspectStep(index),
            format!("{mark} {title}"),
            index == view.index,
        );
        // `style_controls` has nothing to say about which step is shown.
        panel.commands().entity(button).insert(StaticShade);
    }
    spawn_trace_tree(panel, view, state.trace_world());
}

fn noise_types(view: Option<&StepView<'_>>, show_hidden: bool) -> Vec<String> {
    let Some(view) = view else {
        return Vec::new();
    };
    let hidden = if show_hidden {
        view.hidden.as_slice()
    } else {
        &[]
    };
    view.changes
        .iter()
        .take(MAX_CHANGES)
        .chain(hidden.iter().take(MAX_CHANGES))
        .filter_map(|change| change.type_path.clone())
        .collect()
}

fn spawn_trace_changes(
    panel: &mut ChildSpawnerCommands<'_>,
    view: &StepView<'_>,
    state: &GalleryState,
) {
    row(panel, |row| {
        label(row, "Changes under the filter:", DIM);
        for preset in NoisePreset::ALL {
            panel_button(
                row,
                Control::NoisePreset(preset),
                control_text(Control::NoisePreset(preset), state),
                state.noise_preset() == Some(preset),
            );
        }
        if state.noise_preset().is_none() {
            let (hidden, shown) = state.noise_edits();
            label(
                row,
                format!("(edited: {hidden} hidden, {shown} shown)"),
                DIM,
            );
        }
    });
    if view.changes.is_empty() {
        label(panel, "Changed nothing in the world's state", DIM);
    } else {
        label(panel, "Changed", DIM);
    }
    let mut next = 0;
    for change in view.changes.iter().take(MAX_CHANGES) {
        spawn_change(panel, change, "Hide", &mut next);
    }
    if let Some(more) = view
        .changes
        .len()
        .checked_sub(MAX_CHANGES)
        .filter(|more| *more > 0)
    {
        label(panel, format!("... and {more} more"), DIM);
    }
    if !view.hidden.is_empty() || state.shows_hidden_changes() {
        row(panel, |row| {
            label(
                row,
                format!("Hidden by the filter ({})", view.hidden.len()),
                DIM,
            );
            panel_button(
                row,
                Control::HiddenChanges,
                control_text(Control::HiddenChanges, state),
                state.shows_hidden_changes(),
            );
        });
    }
    if state.shows_hidden_changes() {
        for change in view.hidden.iter().take(MAX_CHANGES) {
            spawn_change(panel, change, "Show", &mut next);
        }
        if let Some(more) = view
            .hidden
            .len()
            .checked_sub(MAX_CHANGES)
            .filter(|more| *more > 0)
        {
            label(panel, format!("... and {more} more"), DIM);
        }
    }
    label(panel, format!("As code: {}", state.noise().to_code()), DIM);
}

fn spawn_change(
    panel: &mut ChildSpawnerCommands<'_>,
    change: &SnapshotChange,
    action: &str,
    next: &mut usize,
) {
    let text = change_text(change);
    if change.type_path.is_none() {
        label(panel, text, TEXT);
        return;
    }
    let index = *next;
    *next += 1;
    row(panel, |row| {
        panel_button(row, Control::NoiseType(index), action, false);
        label(row, text, TEXT);
    });
}

fn spawn_trace_tree(panel: &mut ChildSpawnerCommands<'_>, view: &StepView<'_>, world: TraceWorld) {
    let (point, words) = match world {
        TraceWorld::Before => (view.before, "UI before the step"),
        TraceWorld::After => (view.after, "UI after the step"),
    };
    let Some(point) = point else {
        label(panel, "The step has not finished yet", DIM);
        return;
    };
    label(panel, format!("{words} (frame {})", point.frame), DIM);
    for line in point.ui.iter().take(MAX_TREE_LINES) {
        let indent = TREE_INDENT.repeat(line.depth);
        label(panel, format!("{indent}{}", line.describe()), TEXT);
    }
    if let Some(more) = point
        .ui
        .len()
        .checked_sub(MAX_TREE_LINES)
        .filter(|more| *more > 0)
    {
        label(panel, format!("... and {more} more"), DIM);
    }
}

fn change_text(change: &SnapshotChange) -> String {
    let words = |value: &Option<String>| value.clone().unwrap_or_else(|| "(none)".into());
    format!(
        "{}: {} -> {}",
        change.key,
        words(&change.before),
        words(&change.after)
    )
}

fn check_lines(
    scenario: &Scenario,
    report: &ScenarioReport,
    theme: &OverlayTheme,
) -> Vec<(String, Color)> {
    let step_checks = flatten(scenario.script())
        .into_iter()
        .filter_map(|flat| match flat.step {
            Step::Check(check) => Some((CheckKind::Step, check.to_string())),
            _ => None,
        });
    let expects = scenario
        .expects()
        .into_iter()
        .map(|check| (CheckKind::Expect, check.to_string()));
    let mut seen_step = 0;
    let mut seen_expect = 0;
    let mut lines = Vec::new();
    for (kind, name) in step_checks.chain(expects) {
        let nth = match kind {
            CheckKind::Step => &mut seen_step,
            CheckKind::Expect => &mut seen_expect,
        };
        let record = report
            .checks
            .iter()
            .filter(|record| record.kind == kind)
            .nth(*nth);
        *nth += 1;
        let (mark, tint, why) = match record.map(|record| &record.outcome) {
            Some(Outcome::Pass) => (theme.pass_mark.clone(), theme.pass_text, String::new()),
            Some(Outcome::Fail(message)) => (
                theme.fail_mark.clone(),
                theme.fail_text,
                format!(": {message}"),
            ),
            Some(Outcome::Skipped) | None => (theme.skipped_mark.clone(), DIM, String::new()),
        };
        lines.push((format!("{mark} {name}{why}"), tint));
    }
    lines
}

fn step_lines(
    scenario: &Scenario,
    report: &ScenarioReport,
    theme: &OverlayTheme,
    descriptions: &TargetDescriptions,
) -> Vec<String> {
    let flat = flatten(scenario.script());
    flat.iter()
        .enumerate()
        .map(|(index, step)| {
            let outcome = report
                .steps
                .get(index)
                .map_or(&Outcome::Skipped, |record| &record.outcome);
            let (mark, _) = outcome_mark(outcome, theme);
            let earlier = flat
                .get(..index)
                .into_iter()
                .flatten()
                .map(|earlier| earlier.step);
            let group: Vec<String> = step.group.iter().map(|name| (*name).to_owned()).collect();
            let title = step_line(step.step, earlier, &group, Some(index + 1), descriptions);
            format!("{mark} {title}")
        })
        .collect()
}

/// ASCII: the bundled font has no tick.
const TICKED: &str = "[x]";

const UNTICKED: &str = "[ ]";

fn spawn_checklist(panel: &mut ChildSpawnerCommands<'_>, suggestions: &Suggestions) {
    if suggestions.checkpoints() == 0 {
        if suggestions.is_empty() {
            label(panel, "Nothing changed that a check could say", DIM);
            return;
        }
        label(panel, "Suggested checks (click to tick or untick)", TEXT);
        spawn_rows(panel, suggestions.entries(), Control::Suggestion);
        return;
    }
    label(panel, "Suggested checks (click to tick or untick)", TEXT);
    for checkpoint in 0..suggestions.checkpoints() {
        let number = checkpoint + 1;
        if suggestions.checkpoint_entries(checkpoint).next().is_none() {
            label(panel, format!("Checkpoint {number}: nothing changed"), DIM);
            continue;
        }
        label(panel, format!("Checkpoint {number}"), DIM);
        spawn_rows(panel, suggestions.checkpoint_entries(checkpoint), |index| {
            Control::CheckpointSuggestion(checkpoint, index)
        });
    }
    if suggestions.is_empty() {
        label(panel, "At the end: nothing changed", DIM);
    } else {
        label(panel, "At the end", DIM);
        spawn_rows(panel, suggestions.entries(), Control::Suggestion);
    }
}

fn spawn_rows<'a>(
    panel: &mut ChildSpawnerCommands<'_>,
    entries: impl Iterator<Item = (&'a Check, bool)>,
    control: impl Fn(usize) -> Control,
) {
    for (index, (check, ticked)) in entries.enumerate() {
        let control = control(index);
        panel
            .spawn((
                control,
                NotUnderTest,
                Node {
                    padding: UiRect::axes(px(PADDING), px(1)),
                    border_radius: BorderRadius::all(px(3)),
                    ..Node::default()
                },
                BackgroundColor(if ticked { BUTTON_ON } else { BUTTON }),
            ))
            .observe(
                move |click: On<PointerClick>, mut state: ResMut<GalleryState>| {
                    if click.button == PointerButton::Primary {
                        let action = control_action(control, &state);
                        state.request(action);
                    }
                },
            )
            .with_children(|row| {
                let mark = if ticked { TICKED } else { UNTICKED };
                label(row, format!("{mark} {check}"), TEXT);
            });
    }
}

/// ASCII: the bundled font has no other marks.
const TO_ADD: &str = "[+]";

const ADDED: &str = "[added]";

fn panel_button(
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

fn spawn_pick_panel(
    panel: &mut ChildSpawnerCommands<'_>,
    picked: Option<&Picked>,
    destination: &str,
    theme: &OverlayTheme,
) {
    let Some(picked) = picked else {
        label(
            panel,
            "Pick mode: point at a node in the app window and click it",
            TEXT,
        );
        label(
            panel,
            "The app gets no input meanwhile; Escape ends it",
            DIM,
        );
        return;
    };
    label(panel, "Target (click another to use it)", DIM);
    row(panel, |row| {
        for (index, target) in picked.targets().iter().enumerate() {
            panel_button(
                row,
                Control::PickTarget(index),
                format!("{target:?}"),
                index == picked.chosen(),
            );
        }
    });
    if picked.checks().is_empty() {
        label(panel, "No built-in check holds for it", DIM);
    } else {
        label(
            panel,
            format!("Checks that hold now (click to add to {destination})"),
            DIM,
        );
    }
    for (index, check) in picked.checks().iter().enumerate() {
        let added = picked.is_added(check);
        let mark = if added { ADDED } else { TO_ADD };
        panel_button(
            panel,
            Control::PickCheck(index),
            format!("{mark} {}", spelled(check)),
            added,
        );
    }
    if picked.forms().is_empty() {
        return;
    }
    label(panel, "App checks (- and + change a value)", DIM);
    for (index, form) in picked.forms().iter().enumerate() {
        match &form.check {
            Ok(check) => {
                let added = picked.is_added(check);
                let mark = if added {
                    ADDED.to_owned()
                } else if form.holds {
                    theme.pass_mark.clone()
                } else {
                    theme.fail_mark.clone()
                };
                panel_button(
                    panel,
                    Control::FormCheck(index),
                    format!("{mark} {}", spelled(check)),
                    added,
                );
            }
            Err(why) => {
                label(panel, format!("{}: {why}", form.form.variant.form()), DIM);
            }
        }
        for (field, value) in form.form.values.iter().enumerate() {
            if !value.can_step() {
                continue;
            }
            let name = form
                .form
                .variant
                .fields
                .get(field)
                .and_then(|field| field.name.clone())
                .unwrap_or_else(|| field.to_string());
            row(panel, |row| {
                label(
                    row,
                    format!("  {name}: {}", value.ron().unwrap_or_default()),
                    DIM,
                );
                panel_button(row, Control::FormField(index, field, false), "-", false);
                panel_button(row, Control::FormField(index, field, true), "+", false);
            });
        }
    }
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
