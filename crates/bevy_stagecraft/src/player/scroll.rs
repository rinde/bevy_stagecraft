//! Plays `ScrollIntoView`: asks Bevy's `ScrollArea`s to show a widget, then waits until they have.

use bevy::{
    ecs::{entity::Entity, hierarchy::ChildOf, world::World},
    math::{BVec2, Vec2},
    ui::{
        ComputedNode, FixedNode, IgnoreScroll, Node, OverflowAxis, ScrollPosition,
        UiGlobalTransform,
    },
    ui_widgets::{ScrollArea, ScrollIntoView},
};

use super::{Op, Running, ScenarioReport};
use crate::{
    scenario::Step,
    targets::{NotActionable, ResolvedTarget, Sighting, Target, sight, stable},
    wording::target_words,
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

    /// `Ok` once the widget's middle is in view and no scroll would move it out from under a
    /// border or scrollbar gutter, or at once if `forced`.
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
            if laid_out(world, widget) {
                scroll(world, widget, &areas);
            }
            return Ok(found);
        }
        let clipped = out_of_view.is_some();
        let reason = match out_of_view {
            Some(reason) => reason,
            None if clear_of_edges(world, widget, &areas) => return Ok(found),
            None => format!(
                "{} is not clear of a `ScrollArea`'s border or scrollbar gutter",
                target_words(world, target)
            ),
        };
        // Bevy scrolls by the last layout, so asking again before the next one misses.
        match stable(world, widget, &target_words(world, target)) {
            Ok(()) => {
                if scroll(world, widget, &areas) {
                    self.scrolled = Some(index);
                } else if !clipped {
                    // Failing would refuse a widget that is meant to sit there.
                    return Ok(found);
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

// Not by `Node::display`, which may have changed since the layout that a scroll goes by.
fn laid_out(world: &World, widget: Entity) -> bool {
    // Not `is_empty`, which also holds for a laid out widget without height or width.
    world
        .get::<ComputedNode>(widget)
        .is_some_and(|computed| computed.size() != Vec2::ZERO)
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
/// show it, then makes sure that shows the widget too. Returns whether any of them moved.
fn scroll(world: &mut World, widget: Entity, areas: &[Entity]) -> bool {
    let position = |world: &World, area| world.get::<ScrollPosition>(area).map(|it| it.0);
    let mut moved = false;
    // What the areas passed so far show of the widget, at the scrolls not laid out yet.
    let mut seen = rect(world, widget).map(|(at, size)| (at, at + size));
    let mut middle = seen.map_or(Vec2::ZERO, |(start, end)| start.midpoint(end));
    let mut target = widget;
    for &area in areas {
        clamp_to_layout(world, area);
        let before = position(world, area);
        world.trigger(ScrollIntoView { entity: target });
        if let Some(seen) = seen {
            reveal(world, area, seen, middle, before.unwrap_or_default());
        }
        // Scrolling an axis the widget does not follow walks the area to its end.
        let held = held_axes(world, widget, area);
        hold(world, area, before, held);
        moved |= position(world, area) != before;
        let shift = pending_scroll(world, area);
        seen = seen.map(|(start, end)| clipped(world, area, held, (start - shift, end - shift)));
        middle -= shift;
        target = area;
    }
    moved
}

/// The part of `start` to `end` in the view of `area`, or all of it on an axis where none is.
/// A `held` axis keeps all: what sits there may show in a gutter, out of the view.
fn clipped(world: &World, area: Entity, held: BVec2, (start, end): (Vec2, Vec2)) -> (Vec2, Vec2) {
    let (Some(node), Some(computed), Some((at, _))) = (
        world.get::<Node>(area),
        world.get::<ComputedNode>(area),
        rect(world, area),
    ) else {
        return (start, end);
    };
    let (min, max) = view(node, computed);
    let along = |axis, held, start: f32, end: f32, min: f32, max: f32| {
        let (low, high) = (start.max(min), end.min(max));
        if held || axis == OverflowAxis::Visible || low >= high {
            (start, end)
        } else {
            (low, high)
        }
    };
    let (min, max) = (at + min, at + max);
    let x = along(node.overflow.x, held.x, start.x, end.x, min.x, max.x);
    let y = along(node.overflow.y, held.y, start.y, end.y, min.y, max.y);
    (Vec2::new(x.0, y.0), Vec2::new(x.1, y.1))
}

/// The axes on which scrolling `area` leaves the widget where it is.
fn held_axes(world: &World, widget: Entity, area: Entity) -> BVec2 {
    let mut current = widget;
    loop {
        if world.get::<FixedNode>(current).is_some() {
            return BVec2::TRUE;
        }
        match world.get::<ChildOf>(current).map(ChildOf::parent) {
            // Bevy's `IgnoreScroll` ignores the parent's scroll only.
            Some(parent) if parent == area => {
                return world
                    .get::<IgnoreScroll>(current)
                    .map_or(BVec2::FALSE, |ignored| ignored.0);
            }
            Some(parent) => current = parent,
            None => return BVec2::FALSE,
        }
    }
}

fn hold(world: &mut World, area: Entity, before: Option<Vec2>, held: BVec2) {
    let (Some(before), Some(mut position)) = (before, world.get_mut::<ScrollPosition>(area)) else {
        return;
    };
    let next = Vec2::select(held, before, position.0);
    if position.0 != next {
        position.0 = next;
    }
}

// Stop where Bevy's layout does: past the content by the border and the scrollbar gutter.
fn layout_end(computed: &ComputedNode) -> Vec2 {
    (computed.content_size() + computed.scrollbar_size.min(computed.size()) - computed.size()
        + computed.border.min_inset
        + computed.border.max_inset)
        .max(Vec2::ZERO)
        * computed.inverse_scale_factor
}

// Bevy's layout clamps only the scroll it shows, and `ScrollIntoView` reads `ScrollPosition`.
fn clamp_to_layout(world: &mut World, area: Entity) {
    let (Some(node), Some(computed)) = (world.get::<Node>(area), world.get::<ComputedNode>(area))
    else {
        return;
    };
    // An area not laid out yet is empty; clamping to it loses the position it keeps.
    if computed.is_empty() {
        return;
    }
    let overflow = node.overflow;
    let end = layout_end(computed);
    let Some(mut position) = world.get_mut::<ScrollPosition>(area) else {
        return;
    };
    let along = |axis, position: f32, end: f32| {
        if axis == OverflowAxis::Scroll {
            position.clamp(0.0, end)
        } else {
            position
        }
    };
    let next = Vec2::new(
        along(overflow.x, position.x, end.x),
        along(overflow.y, position.y, end.y),
    );
    if position.0 != next {
        position.0 = next;
    }
}

fn rect(world: &World, entity: Entity) -> Option<(Vec2, Vec2)> {
    let node = world.get::<ComputedNode>(entity)?;
    let center = world.get::<UiGlobalTransform>(entity)?.affine().translation;
    let size = node.size() * node.inverse_scale_factor;
    Some((center * node.inverse_scale_factor - size * 0.5, size))
}

fn pending_scroll(world: &World, area: Entity) -> Vec2 {
    let (Some(node), Some(computed), Some(position)) = (
        world.get::<Node>(area),
        world.get::<ComputedNode>(area),
        world.get::<ScrollPosition>(area),
    ) else {
        return Vec2::ZERO;
    };
    let laid_out = computed.scroll_position * computed.inverse_scale_factor;
    let next = position.0.clamp(Vec2::ZERO, layout_end(computed));
    Vec2::new(
        if node.overflow.x == OverflowAxis::Scroll {
            next.x - laid_out.x
        } else {
            0.0
        },
        if node.overflow.y == OverflowAxis::Scroll {
            next.y - laid_out.y
        } else {
            0.0
        },
    )
}

/// From the top left: inside the clip, the border and the scrollbar gutter.
fn view(node: &Node, computed: &ComputedNode) -> (Vec2, Vec2) {
    let clip = computed.resolve_clip_rect(node.overflow, node.overflow_clip_margin);
    let half = computed.size() * 0.5;
    let min = clip.min.max(computed.border.min_inset - half);
    let max = clip
        .max
        .min(half - computed.border.max_inset - computed.scrollbar_size);
    (
        (min + half) * computed.inverse_scale_factor,
        (max + half) * computed.inverse_scale_factor,
    )
}

fn clear_of_edges(world: &World, widget: Entity, areas: &[Entity]) -> bool {
    let Some((at, size)) = rect(world, widget) else {
        return true;
    };
    areas.iter().all(|&area| {
        let (Some(node), Some(computed), Some((area_at, _))) = (
            world.get::<Node>(area),
            world.get::<ComputedNode>(area),
            rect(world, area),
        ) else {
            return true;
        };
        let (min, max) = view(node, computed);
        let middle = at + size * 0.5 - area_at;
        middle.cmpge(min).all() && middle.cmplt(max).all()
    })
}

// Bevy's `ScrollIntoView` takes the whole node as the view, so call this after it, also inside.
/// Scrolls `area` as little as shows `start` to `end`. Where that is longer than the view, shows
/// its start, or centers `middle` if the start leaves it out and it lies between the two.
fn reveal(world: &mut World, area: Entity, (start, end): (Vec2, Vec2), middle: Vec2, before: Vec2) {
    let Some((area_at, _)) = rect(world, area) else {
        return;
    };
    let (Some(node), Some(computed)) = (world.get::<Node>(area), world.get::<ComputedNode>(area))
    else {
        return;
    };
    // A node that is not displayed has no layout; its end of zero would lose the position.
    if computed.is_empty() {
        return;
    }
    let overflow = node.overflow;
    let (min, max) = view(node, computed);
    let range = layout_end(computed);
    let to_content = computed.scroll_position * computed.inverse_scale_factor - area_at;
    let (start, middle, end) = (start + to_content, middle + to_content, end + to_content);
    let Some(mut position) = world.get_mut::<ScrollPosition>(area) else {
        return;
    };
    // A long widget may stay where it was at `before`; Bevy's event moves it anyway.
    let along = |axis,
                 position: f32,
                 before: f32,
                 (start, middle, end): (f32, f32, f32),
                 (min, max): (f32, f32),
                 range: f32| {
        if axis != OverflowAxis::Scroll {
            position
        } else if end - start > max - min {
            // As `clear_of_edges`: a middle on the far edge does not show.
            let shows = |at: f32| middle >= at + min && middle < at + max;
            // Centering a middle that an inner area clips away can show nothing of the widget.
            let cut = !(start..end).contains(&middle);
            let from_start = (start - min).clamp(0.0, range);
            if start <= before + min && end >= before + max && (cut || shows(before)) {
                before
            } else if cut || shows(from_start) {
                from_start
            } else {
                (middle - f32::midpoint(min, max)).clamp(0.0, range)
            }
        } else if start < position + min {
            (start - min).clamp(0.0, range)
        } else if end > position + max {
            (end - max).clamp(0.0, range)
        } else {
            position
        }
    };
    let next = Vec2::new(
        along(
            overflow.x,
            position.x,
            before.x,
            (start.x, middle.x, end.x),
            (min.x, max.x),
            range.x,
        ),
        along(
            overflow.y,
            position.y,
            before.y,
            (start.y, middle.y, end.y),
            (min.y, max.y),
            range.y,
        ),
    );
    if position.0 != next {
        position.0 = next;
    }
}
