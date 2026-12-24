//! Plays `ScrollIntoView`: asks Bevy's `ScrollArea`s to show a widget, then waits until they have.

use bevy::{
    ecs::{entity::Entity, hierarchy::ChildOf, world::World},
    ui::ScrollPosition,
    ui_widgets::{ScrollArea, ScrollIntoView},
};

use super::{Op, Running, ScenarioReport};
use crate::{
    scenario::Step,
    targets::{NotActionable, Sighting, Target, sight, stable},
};

impl Running {
    pub(super) fn expand_scroll(
        &mut self,
        world: &mut World,
        report: &mut ScenarioReport,
        index: usize,
        step: Step,
        timeout: u16,
        forced: bool,
    ) {
        if let Step::ScrollIntoView(target) = &step
            && forced
        {
            if let Err(NotActionable::Yet(message) | NotActionable::Never(message)) =
                self.scroll_into_view(world, index, target, true)
            {
                self.abort(report, index, message);
            }
        } else {
            self.ops.push_back(Op::Act {
                step: index,
                action: step,
                timeout,
                waited: 0,
            });
        }
    }

    /// `Ok` once the widget's middle is in view, or at once if `forced`.
    pub(super) fn scroll_into_view(
        &mut self,
        world: &mut World,
        index: usize,
        target: &Target,
        forced: bool,
    ) -> Result<(), NotActionable> {
        let sighting = sight(world, target, self.detail, forced);
        if self.tracing {
            self.trace_target(index, target, sighting.as_ref().map(|seen| seen.found));
        }
        let Sighting {
            widget,
            out_of_view,
            ..
        } = sighting?;
        let label = format!("{target:?}");
        if forced {
            scroll_areas_to(world, widget);
        } else if let Some(reason) = out_of_view {
            // Bevy scrolls by the last layout, so asking again before the next one misses.
            if self.scrolled != Some(index) {
                stable(world, widget, &label)?;
                if scroll_areas_to(world, widget) {
                    self.scrolled = Some(index);
                }
            }
            return Err(NotActionable::Yet(if self.scrolled == Some(index) {
                format!("{reason} after scrolling")
            } else {
                format!(
                    "{reason}; nothing scrolled: the app does not use Bevy's `ScrollArea` there"
                )
            }));
        }
        self.frame(index, Vec::new());
        Ok(())
    }
}

/// Bevy's event scrolls only the nearest `ScrollArea`, so each area asks the next one out to
/// show it. Returns whether any of them moved.
fn scroll_areas_to(world: &mut World, widget: Entity) -> bool {
    let mut areas = Vec::new();
    let mut current = widget;
    while let Some(parent) = world.get::<ChildOf>(current).map(ChildOf::parent) {
        if world.get::<ScrollArea>(parent).is_some() {
            areas.push(parent);
        }
        current = parent;
    }
    let positions = |world: &World| -> Vec<_> {
        areas
            .iter()
            .map(|area| {
                world
                    .get::<ScrollPosition>(*area)
                    .map(|position| position.0)
            })
            .collect()
    };
    let before = positions(world);
    for entity in core::iter::once(widget).chain(areas.iter().copied()) {
        world.trigger(ScrollIntoView { entity });
    }
    positions(world) != before
}
