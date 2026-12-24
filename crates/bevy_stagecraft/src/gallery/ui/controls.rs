//! The buttons: what each one says and asks for, and which are on.

use bevy::{
    ecs::{
        change_detection::DetectChangesMut,
        component::Component,
        entity::Entity,
        hierarchy::ChildSpawnerCommands,
        query::Without,
        system::{Query, Res, ResMut},
    },
    picking::{events::PointerClick, pointer::PointerButton},
    prelude::On,
    ui::{BackgroundColor, BorderColor, BorderRadius, Display, FlexWrap, Node, UiRect, px},
};

use super::widgets::{BORDER, BUTTON_OFF, DIM, GAP, PADDING, TEXT, clickable, label, row, shade};
use crate::{
    gallery::{
        Gallery, GalleryAction, GalleryState, Speed,
        state::{GalleryTab, ListedKind, NoisePreset, TraceWorld},
    },
    session::SessionRecorder,
    targets::NotUnderTest,
};

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct GalleryToolbar;

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gallery) enum Control {
    Play,
    StepFrame,
    StepStep,
    Restart,
    RunAll,
    RunFailed,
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
pub(in crate::gallery) struct StaticShade;

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct ControlLabel(pub(super) Control);

#[derive(Component, Debug, Clone, Copy)]
pub(in crate::gallery) struct TagFilterRow;

/// Holds the name, so a button keeps its tag when the tags change around it.
#[derive(Component, Debug, Clone)]
pub(in crate::gallery) struct TagButton(Option<String>);

pub(super) fn control_text(control: Control, state: &GalleryState) -> String {
    match control {
        Control::Play => if state.is_playing() { "Pause" } else { "Play" }.into(),
        Control::StepFrame => "Step frame".into(),
        Control::StepStep => "Step to next step".into(),
        Control::Restart => "Restart".into(),
        Control::RunAll => "Run all".into(),
        Control::RunFailed => "Run failed".into(),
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
                "Filter scenarios by name, description, group or file path".into()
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

pub(super) const fn control_action(control: Control, state: &GalleryState) -> GalleryAction {
    match control {
        Control::Play => GalleryAction::TogglePlay,
        Control::StepFrame => GalleryAction::StepFrame,
        Control::StepStep => GalleryAction::StepStep,
        Control::Restart => GalleryAction::Restart,
        Control::RunAll => GalleryAction::RunAll,
        Control::RunFailed => GalleryAction::RunFailed,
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
                padding: UiRect::axes(px(PADDING - BORDER), px(0)),
                border: UiRect::all(px(BORDER)),
                border_radius: BorderRadius::all(px(3)),
                ..Node::default()
            },
            shade(on),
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

pub(super) fn button(
    parent: &mut ChildSpawnerCommands<'_>,
    control: Control,
    state: &GalleryState,
) {
    button_with(parent, control, control_text(control, state), true);
}

/// Kept up to date by [`update_labels`](super::update_labels) only when `live`.
pub(super) fn button_with(
    parent: &mut ChildSpawnerCommands<'_>,
    control: Control,
    text: String,
    live: bool,
) {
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

fn tag_button(parent: &mut ChildSpawnerCommands<'_>, tag: Option<String>, text: String) {
    clickable(parent, TagButton(tag.clone()), text, move |_| {
        GalleryAction::SelectTag(tag.clone())
    });
}

/// Stays while a tag is chosen, so "all" can drop one no entry carries.
pub(super) fn tag_row_node(tags: &[String], state: &GalleryState) -> Node {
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

pub(super) fn spawn_tag_buttons(row: &mut ChildSpawnerCommands<'_>, tags: Vec<String>) {
    label(row, "Tag", DIM);
    tag_button(row, None, "all".into());
    for tag in tags {
        tag_button(row, Some(tag.clone()), tag);
    }
}

pub(super) fn spawn_controls(
    root: &mut ChildSpawnerCommands<'_>,
    state: &GalleryState,
    gallery: &Gallery,
) {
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

/// A click on it still asks for its action, which is refused in the status line.
pub(super) const fn is_disabled(control: Control, state: &GalleryState) -> bool {
    matches!(control, Control::SaveAsSetup) && !state.can_save_as_setup()
}

pub(in crate::gallery) fn style_controls(
    state: Res<GalleryState>,
    gallery: Res<Gallery>,
    recorder: Option<Res<SessionRecorder>>,
    mut buttons: Query<
        (&Control, &mut BackgroundColor, &mut BorderColor, &mut Node),
        Without<StaticShade>,
    >,
    mut tag_buttons: Query<(&TagButton, &mut BackgroundColor, &mut BorderColor), Without<Control>>,
) {
    let tag = state.tag_in_force(&gallery);
    for (TagButton(own), mut color, mut border) in &mut tag_buttons {
        let (wanted, wanted_border) = shade(own.as_deref() == tag);
        color.set_if_neq(wanted);
        border.set_if_neq(wanted_border);
    }
    for (control, mut color, mut border, mut node) in &mut buttons {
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
            Control::RunAll => state.running_listed_kind() == Some(ListedKind::All),
            Control::RunFailed => state.running_listed_kind() == Some(ListedKind::Failed),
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
        let disabled = is_disabled(*control, &state);
        let (mut wanted, wanted_border) = shade(on && !disabled);
        if disabled {
            wanted.0 = BUTTON_OFF;
        }
        color.set_if_neq(wanted);
        border.set_if_neq(wanted_border);
    }
}
