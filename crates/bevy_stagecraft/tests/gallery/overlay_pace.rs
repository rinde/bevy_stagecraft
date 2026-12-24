use core::time::Duration;

use crate::support::*;
use bevy::prelude::*;
use bevy_stagecraft::{
    FRAME_STEP, Gallery, GalleryAction, GalleryPlugin, GalleryState, Scenario, Speed, Step, Target,
    gallery::{DEFAULT_LOOP_PAUSE, GalleryPhase, PacedUpdate},
    overlay::{
        CHECKPOINT_CAPTION_FRAMES, CHECKPOINT_FLASH_FRAMES, OverlayCheckpointFlash,
        OverlayCheckpointText, OverlayRing, OverlayTouchMark, OverlayTrailDot, RING_FRAMES,
        TOUCH_MARK_FRAMES, TRAIL_LENGTH, TouchMarkKind,
    },
    session::CheckpointTaken,
};

const AT_144_HZ: Duration = Duration::from_nanos(6_944_445);
const AT_30_HZ: Duration = Duration::from_nanos(33_333_334);

fn paced_app(steps: Vec<Step>, update: Duration) -> App {
    let scenario = Scenario::new("effects").setup(spawn_app).steps(steps);
    let mut app =
        app_with(GalleryPlugin::new(Gallery::new().group("All", [scenario])).with_reset(reset_app));
    app.insert_resource(PacedUpdate(update));
    app
}

fn click_then_wait() -> Vec<Step> {
    vec![
        Step::move_to(Target::screen(Vec2::splat(300.0))),
        Step::click(),
        Step::wait(300),
    ]
}

fn rings(world: &mut World) -> usize {
    world.query::<&OverlayRing>().iter(world).count()
}

fn lifted_marks(world: &mut World) -> usize {
    world
        .query::<&OverlayTouchMark>()
        .iter(world)
        .filter(|mark| mark.kind == TouchMarkKind::Up)
        .count()
}

/// Updates until `done`, at most 2000.
fn updates_until(app: &mut App, mut done: impl FnMut(&mut World) -> bool) -> u32 {
    for updates in 0..2000 {
        if done(app.world_mut()) {
            return updates;
        }
        app.update();
    }
    panic!("gave up after 2000 updates");
}

/// Script frames for which `count` sees something.
fn frames_shown(app: &mut App, count: fn(&mut World) -> usize) -> u32 {
    updates_until(app, |world| count(world) > 0);
    let from = frames(app.world());
    updates_until(app, |world| count(world) == 0);
    frames(app.world()) - from
}

#[test]
fn a_press_ring_lasts_as_many_script_frames_at_any_pace() {
    for (speed, update) in [
        (Speed::Quarter, AT_144_HZ),
        (Speed::Normal, AT_144_HZ),
        (Speed::Normal, AT_30_HZ),
        (Speed::Double, AT_30_HZ),
    ] {
        let mut app = paced_app(click_then_wait(), update);
        ask(&mut app, GalleryAction::SetSpeed(speed));
        ask(&mut app, GalleryAction::Select(0));
        let shown = frames_shown(&mut app, rings);
        let expected = u32::from(RING_FRAMES) - 1;
        assert!(
            shown.abs_diff(expected) <= 1,
            "{} with {update:?} updates: {shown} frames",
            speed.label()
        );
    }
}

#[test]
fn a_touch_mark_lasts_as_many_script_frames_as_in_a_recording() {
    let steps = vec![
        Step::touch_down(Target::screen(Vec2::splat(300.0))),
        Step::touch_up(),
        Step::wait(300),
    ];
    let mut app = paced_app(steps, AT_144_HZ);
    ask(&mut app, GalleryAction::Select(0));
    assert_eq!(
        frames_shown(&mut app, lifted_marks),
        u32::from(TOUCH_MARK_FRAMES) - 1
    );
}

#[test]
fn updates_that_play_no_frame_leave_the_trail() {
    let steps = vec![
        Step::move_to(Target::screen(Vec2::splat(100.0))),
        Step::glide(Target::screen(Vec2::splat(400.0)), 60),
    ];
    let mut app = paced_app(steps, AT_144_HZ);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 200, |world| frames(world) >= 30);
    let dots = app
        .world_mut()
        .query_filtered::<&BackgroundColor, With<OverlayTrailDot>>()
        .iter(app.world())
        .filter(|color| color.0.alpha() > 0.0)
        .count();
    assert_eq!(dots, usize::from(TRAIL_LENGTH));
}

/// Where the visible dots are after at least `after` script frames, and how many those were.
fn trail_at(speed: Speed, after: u32) -> (u32, Vec<Val>) {
    let steps = vec![
        Step::move_to(Target::screen(Vec2::splat(100.0))),
        Step::glide(Target::screen(Vec2::new(700.0, 100.0)), 60),
    ];
    let mut app = paced_app(steps, FRAME_STEP);
    ask(&mut app, GalleryAction::SetSpeed(speed));
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 200, |world| frames(world) >= after);
    let mut dots: Vec<(u16, Val)> = app
        .world_mut()
        .query::<(&OverlayTrailDot, &Node, &BackgroundColor)>()
        .iter(app.world())
        .filter(|(_, _, color)| color.0.alpha() > 0.0)
        .map(|(dot, node, _)| (dot.0, node.left))
        .collect();
    dots.sort_by_key(|(index, _)| *index);
    let lefts = dots.into_iter().map(|(_, left)| left).collect();
    (frames(app.world()), lefts)
}

#[test]
fn at_double_speed_the_trail_has_a_dot_for_every_script_frame() {
    let (played, double) = trail_at(Speed::Double, 40);
    assert_eq!(trail_at(Speed::Normal, played), (played, double));
}

#[test]
fn one_long_update_does_not_swallow_the_loop_pause() {
    let mut app = paced_app(vec![Step::wait(5)], FRAME_STEP);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 200, finished);
    app.insert_resource(PacedUpdate(Duration::from_secs(10)));
    app.update();
    assert_eq!(
        app.world().resource::<GalleryState>().phase(),
        GalleryPhase::Finished(DEFAULT_LOOP_PAUSE - 6)
    );
}

#[test]
fn a_pause_holds_a_press_ring() {
    let mut app = paced_app(click_then_wait(), AT_144_HZ);
    ask(&mut app, GalleryAction::Select(0));
    updates_until(&mut app, |world| rings(world) > 0);
    ask(&mut app, GalleryAction::TogglePlay);
    for _ in 0..500 {
        app.update();
    }
    assert_eq!(rings(app.world_mut()), 1);
}

#[test]
fn a_press_ring_of_a_finished_run_fades_in_real_time() {
    let steps = vec![
        Step::move_to(Target::screen(Vec2::splat(300.0))),
        Step::click(),
    ];
    let mut app = paced_app(steps, AT_144_HZ);
    ask(&mut app, GalleryAction::ToggleLoop);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 200, finished);
    assert_eq!(rings(app.world_mut()), 1);
    let updates = updates_until(&mut app, |world| rings(world) == 0);
    // Under 0.3 s is left of the ring.
    assert!((25..=45).contains(&updates), "{updates} updates");
}

#[test]
fn the_loop_pause_is_as_long_at_any_update_rate() {
    for (update, expected) in [(AT_144_HZ, 144), (AT_30_HZ, 30)] {
        let mut app = paced_app(vec![Step::wait(5)], update);
        ask(&mut app, GalleryAction::Select(0));
        run_until(&mut app, 200, finished);
        let updates = updates_until(&mut app, |world| {
            !matches!(
                world.resource::<GalleryState>().phase(),
                GalleryPhase::Finished(_)
            )
        });
        assert!(
            updates.abs_diff(expected) <= 2,
            "{updates} updates of {update:?}"
        );
    }
}

fn flash_shows(world: &mut World) -> bool {
    world
        .query_filtered::<&Visibility, With<OverlayCheckpointFlash>>()
        .iter(world)
        .any(|visibility| *visibility != Visibility::Hidden)
}

fn caption_shows(world: &mut World) -> bool {
    world
        .query_filtered::<&Text, With<OverlayCheckpointText>>()
        .iter(world)
        .any(|text| !text.0.is_empty())
}

#[test]
fn the_checkpoint_flash_and_caption_go_by_real_time() {
    for (update, per_second) in [(AT_144_HZ, 144), (AT_30_HZ, 30)] {
        let mut app = paced_app(Vec::new(), update);
        app.update();
        app.world_mut().write_message(CheckpointTaken {
            number: 1,
            candidates: 2,
        });
        app.update();
        assert!(flash_shows(app.world_mut()) && caption_shows(app.world_mut()));
        let flash = updates_until(&mut app, |world| !flash_shows(world));
        let caption = flash + updates_until(&mut app, |world| !caption_shows(world));
        for (updates, frames) in [
            (flash, CHECKPOINT_FLASH_FRAMES),
            (caption, CHECKPOINT_CAPTION_FRAMES),
        ] {
            let expected = u32::from(frames) * per_second / 60;
            assert!(
                updates.abs_diff(expected) <= 3,
                "{updates} updates of {update:?} for {frames} frames"
            );
        }
    }
}
