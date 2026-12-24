//! Scrolls the two lists to the step that plays and to the selected scenario.

use bevy::{
    camera::NormalizedRenderTarget,
    ecs::{
        entity::{ContainsEntity, Entity},
        hierarchy::ChildOf,
        query::{With, Without},
        system::{Local, Query, Res},
    },
    picking::pointer::{PointerLocation, PointerPressState},
    ui::{ComputedNode, Display, Node, ScrollPosition, UiGlobalTransform},
};

use super::{
    catalog::Catalogue,
    controls::Control,
    details::{Details, ScenarioLine},
    layout::scroll_end,
};
use crate::{
    gallery::{GalleryState, ScenariosWindow, state::StepList},
    player::{Outcome, ScenarioPlayer, ScenarioReport},
};

/// Updates until the list of scenarios has its height for a new selection: the
/// details are laid out first, then the panels are split.
const REVEAL_DELAY: u8 = 2;

/// `None` while there is nothing to follow, as after a failed setup.
fn playing_step(report: &ScenarioReport, player: Option<&ScenarioPlayer>) -> Option<usize> {
    let last = report.steps.len().checked_sub(1)?;
    if let Some(player) = player.filter(|player| player.is_active()) {
        return Some(player.steps_started().checked_sub(1)?.min(last));
    }
    report
        .steps
        .iter()
        .position(|record| matches!(record.outcome, Outcome::Fail(_)))
        .or_else(|| {
            report
                .steps
                .iter()
                .rposition(|record| record.outcome != Outcome::Skipped)
        })
}

type Laid<'a> = (&'a ComputedNode, &'a UiGlobalTransform);

/// Scrolls as little as it takes to show `first` to `last`; `first` wins if both do not fit.
fn reveal(panel: Laid<'_>, position: &ScrollPosition, first: Laid<'_>, last: Laid<'_>) -> f32 {
    let (node, transform) = panel;
    let scale = node.inverse_scale_factor();
    let top_of = |(row, at): Laid<'_>| {
        let from_list = (at.affine().translation.y - row.size().y / 2.0)
            - (transform.affine().translation.y - node.size().y / 2.0);
        (from_list + node.scroll_position.y) * scale
    };
    let end = scroll_end(node);
    let bottom = last.0.size().y.mul_add(scale, top_of(last));
    position
        .0
        .y
        .min(end)
        .max(node.size().y.mul_add(-scale, bottom))
        .min(top_of(first))
        .clamp(0.0, end)
}

#[derive(Debug, Default)]
pub(in crate::gallery) struct Followed {
    run: u32,
    /// Where the list of steps was, while the panel shows something else.
    left_at: Option<f32>,
}

pub(in crate::gallery) fn follow_steps(
    state: Res<GalleryState>,
    report: Res<ScenarioReport>,
    player: Option<Res<ScenarioPlayer>>,
    mut details: Query<(&ComputedNode, &UiGlobalTransform, &mut ScrollPosition), With<Details>>,
    lines: Query<(&ScenarioLine, &ChildOf)>,
    buttons: Query<Laid<'static>, Without<Details>>,
    pointers: Query<(&PointerPressState, &PointerLocation)>,
    scenarios: Query<Entity, With<ScenariosWindow>>,
    mut followed: Local<Followed>,
) {
    let Some((node, transform, mut position)) = details.iter_mut().next() else {
        return;
    };
    // The panel is shared: the Trace tab and the checklists start at their top.
    if !state.shows_steps() {
        if followed.left_at.is_none() {
            followed.left_at = Some(position.0.y);
            position.0.y = 0.0;
        }
        return;
    }
    if let Some(left_at) = followed.left_at.take() {
        position.0.y = left_at;
    }
    // A line that moves between a press and its release loses the click.
    let held = pointers.iter().any(|(press, at)| {
        press.is_primary_pressed()
            && at.location().is_some_and(|location| {
                matches!(
                    location.target,
                    NormalizedRenderTarget::Window(window)
                        if scenarios.contains(window.entity())
                )
            })
    });
    if held {
        return;
    }
    if followed.run != state.runs {
        followed.run = state.runs;
        position.0.y = 0.0;
    }
    if state.step_list == StepList::Left {
        return;
    }
    let Some(step) = playing_step(&report, player.as_deref()) else {
        return;
    };
    let button_of = |wanted: usize| {
        lines
            .iter()
            .find(|(line, _)| matches!(line, ScenarioLine::Step(index) if *index == wanted))
            .and_then(|(_, line)| buttons.get(line.parent()).ok())
            .filter(|(button, _)| button.size().y > 0.0)
    };
    let Some(current) = button_of(step) else {
        return;
    };
    // A jump pauses before the next step, so show that one too.
    let next = button_of(step + 1).unwrap_or(current);
    let wanted = reveal((node, transform), &position, current, next);
    if (position.0.y - wanted).abs() > f32::EPSILON {
        position.0.y = wanted;
    }
}

#[derive(Debug, Default)]
pub(in crate::gallery) struct Reveal {
    seen: u32,
    wait: Option<u8>,
}

pub(in crate::gallery) fn reveal_selected(
    state: Res<GalleryState>,
    mut catalogue: Query<(&ComputedNode, &UiGlobalTransform, &mut ScrollPosition), With<Catalogue>>,
    entries: Query<(&Control, &Node, &ComputedNode, &UiGlobalTransform), Without<Catalogue>>,
    mut pending: Local<Reveal>,
) {
    if pending.seen != state.reveals {
        pending.seen = state.reveals;
        pending.wait = Some(REVEAL_DELAY);
    }
    let Some(wait) = pending.wait else {
        return;
    };
    if let Some(left) = wait.checked_sub(1) {
        pending.wait = Some(left);
        return;
    }
    pending.wait = None;
    let Some((node, transform, mut position)) = catalogue.iter_mut().next() else {
        return;
    };
    let selected = state.selected();
    let Some((_, _, row, at)) = entries.iter().find(|(control, style, ..)| {
        matches!(control, Control::Entry(index) if Some(*index) == selected)
            && style.display != Display::None
    }) else {
        return;
    };
    position.0.y = reveal((node, transform), &position, (row, at), (row, at));
}
