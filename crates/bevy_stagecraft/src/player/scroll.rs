//! Plays `ScrollIntoView`: asks Bevy's `ScrollArea`s to show a widget, then waits until they have.

use bevy::{
    ecs::{entity::Entity, hierarchy::ChildOf, world::World},
    ui::ScrollPosition,
    ui_widgets::{ScrollArea, ScrollIntoView},
};

use super::{Op, Running, ScenarioReport};
use crate::{
    scenario::Step,
    targets::{NotActionable, ResolvedTarget, Sighting, Target, sight, stable},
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
        let result = self.try_scroll(world, index, target, forced);
        if self.tracing {
            self.trace_target(index, target, result.as_ref().copied());
        }
        result?;
        self.frame(index, Vec::new());
        Ok(())
    }

    fn try_scroll(
        &mut self,
        world: &mut World,
        index: usize,
        target: &Target,
        forced: bool,
    ) -> Result<ResolvedTarget, NotActionable> {
        let Sighting {
            found,
            widget,
            out_of_view,
        } = sight(world, target, self.detail, forced)?;
        let areas = areas_around(world, widget);
        if forced {
            scroll(world, widget, &areas);
            return Ok(found);
        }
        let Some(reason) = out_of_view else {
            return Ok(found);
        };
        // Bevy scrolls by the last layout, so asking again before the next one misses.
        match stable(world, widget, &format!("{target:?}")) {
            Ok(()) => {
                if scroll(world, widget, &areas) {
                    self.scrolled = Some(index);
                }
            }
            Err(moving) if self.scrolled != Some(index) => return Err(moving),
            Err(_) => {}
        }
        Err(NotActionable::Yet(if self.scrolled == Some(index) {
            format!("{reason} after scrolling")
        } else if areas.is_empty() {
            format!("{reason}; nothing scrolled: the app does not use Bevy's `ScrollArea` there")
        } else {
            format!("{reason}; the `ScrollArea`s around it cannot bring it into view")
        }))
    }
}

/// From the inside out.
fn areas_around(world: &World, widget: Entity) -> Vec<Entity> {
    let mut areas = Vec::new();
    let mut current = widget;
    while let Some(parent) = world.get::<ChildOf>(current).map(ChildOf::parent) {
        if world.get::<ScrollArea>(parent).is_some() {
            areas.push(parent);
        }
        current = parent;
    }
    areas
}

/// Bevy's event scrolls only the nearest `ScrollArea`, so each area asks the next one out to
/// show it. Returns whether any of them moved.
fn scroll(world: &mut World, widget: Entity, areas: &[Entity]) -> bool {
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
