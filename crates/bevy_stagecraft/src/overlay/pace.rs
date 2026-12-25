//! Ages the effects by real time where a person drives the app.

use core::time::Duration;

use bevy::{
    ecs::system::{Local, Res, ResMut},
    platform::time::Instant,
};

use super::{EffectFrames, Pace, PacedUpdate};
use crate::player::ScenarioPlayer;

pub(super) fn follow_a_person(
    player: Option<Res<ScenarioPlayer>>,
    paced: Option<Res<PacedUpdate>>,
    mut effects: ResMut<EffectFrames>,
    mut pace: Local<Pace>,
    mut last_update: Local<Option<Instant>>,
) {
    let now = Instant::now();
    let real = last_update
        .replace(now)
        .map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
    *pace = pace.in_real_time(paced.map_or(real, |paced| paced.0));
    // A playing script advances one frame per update.
    *effects = if player.is_some_and(|player| player.is_active() && !player.halted()) {
        EffectFrames::default()
    } else {
        EffectFrames {
            pointer: pace.due(),
            notice: pace.due(),
            between: None,
        }
    };
}

#[cfg(test)]
#[expect(
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]
mod tests {
    use core::time::Duration;

    use bevy::{
        input::{ButtonState, mouse::MouseButtonInput},
        prelude::*,
        window::PrimaryWindow,
    };

    use crate::{
        CheckpointTaken, CursorOverlayPlugin, HeadlessPlugins, Scenario, ScenarioPlayer,
        ScenarioPlayerPlugin, SessionPlugin, Step,
        headless::ScriptFrameUpdates,
        overlay::{
            CHECKPOINT_CAPTION_FRAMES, CHECKPOINT_FLASH_FRAMES, OverlayCheckpointFlash,
            OverlayCheckpointText, OverlayRing, OverlayTrailDot, PacedUpdate, RING_FRAMES,
            TRAIL_LENGTH,
        },
        test_dir::TestDir,
    };

    const AT_144_HZ: Duration = Duration::from_nanos(6_944_445);

    #[derive(Clone, Copy)]
    enum Driver {
        Person,
        Script,
    }

    /// Updates that each take a 144th of a second.
    fn app(dir: &TestDir, driver: Driver) -> App {
        let mut app = App::new();
        app.add_plugins((
            HeadlessPlugins::default(),
            ScenarioPlayerPlugin,
            CursorOverlayPlugin,
            SessionPlugin::new(&**dir),
        ))
        .insert_resource(PacedUpdate(AT_144_HZ));
        if matches!(driver, Driver::Person) {
            app.world_mut().remove_resource::<ScriptFrameUpdates>();
        }
        app.world_mut().spawn(Camera2d);
        app.finish();
        app.cleanup();
        for _ in 0..3 {
            app.update();
        }
        app
    }

    fn updates_until(app: &mut App, mut done: impl FnMut(&mut World) -> bool) -> u32 {
        for updates in 0..2000 {
            if done(app.world_mut()) {
                return updates;
            }
            app.update();
        }
        panic!("gave up after 2000 updates");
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

    /// Updates for which the flash and the caption of a checkpoint show.
    fn notice_updates(app: &mut App) -> (u32, u32) {
        app.world_mut().write_message(CheckpointTaken {
            number: 1,
            candidates: 2,
        });
        app.update();
        assert!(flash_shows(app.world_mut()) && caption_shows(app.world_mut()));
        let flash = updates_until(app, |world| !flash_shows(world));
        let caption = flash + updates_until(app, |world| !caption_shows(world));
        (flash, caption)
    }

    fn move_to(app: &mut App, at: Vec2) {
        app.world_mut()
            .query_filtered::<&mut Window, With<PrimaryWindow>>()
            .single_mut(app.world_mut())
            .expect("a window")
            .set_cursor_position(Some(at));
    }

    fn ring_updates(app: &mut App) -> u32 {
        move_to(app, Vec2::splat(100.0));
        let window = app
            .world_mut()
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(app.world())
            .expect("a window");
        app.world_mut().write_message(MouseButtonInput {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
            window,
        });
        let rings = |world: &mut World| world.query::<&OverlayRing>().iter(world).count();
        updates_until(app, |world| rings(world) > 0);
        updates_until(app, |world| rings(world) == 0)
    }

    fn at_144_hz(frames: u16) -> u32 {
        u32::from(frames) * 144 / 60
    }

    #[test]
    fn a_person_sees_the_effects_at_the_pace_of_real_time() {
        let dir = TestDir::new("pace-person");
        let mut app = app(&dir, Driver::Person);
        let (flash, caption) = notice_updates(&mut app);
        assert!(
            flash.abs_diff(at_144_hz(CHECKPOINT_FLASH_FRAMES)) <= 3,
            "{flash}"
        );
        assert!(
            caption.abs_diff(at_144_hz(CHECKPOINT_CAPTION_FRAMES)) <= 3,
            "{caption}"
        );
        let ring = ring_updates(&mut app);
        assert!(ring.abs_diff(at_144_hz(RING_FRAMES)) <= 3, "{ring}");
    }

    #[test]
    fn a_person_sees_a_trail_as_long_in_time_at_any_update_rate() {
        let dir = TestDir::new("pace-trail");
        let mut app = app(&dir, Driver::Person);
        for update in 0..200_u8 {
            move_to(&mut app, Vec2::new(f32::from(update), 100.0));
            app.update();
        }
        let lefts: Vec<f32> = app
            .world_mut()
            .query::<(&OverlayTrailDot, &Node)>()
            .iter(app.world())
            .map(|(_, node)| match node.left {
                Val::Px(left) => left,
                _ => panic!("a dot is placed in pixels"),
            })
            .collect();
        let span = lefts.iter().copied().fold(f32::MIN, f32::max)
            - lefts.iter().copied().fold(f32::MAX, f32::min);
        let expected = f32::from(TRAIL_LENGTH - 1) * 144.0 / 60.0;
        assert!((span - expected).abs() <= 3.0, "{span} pixels");
    }

    #[test]
    fn script_frame_updates_age_the_effects_one_each() {
        let dir = TestDir::new("pace-frames");
        let mut app = app(&dir, Driver::Script);
        let (flash, _) = notice_updates(&mut app);
        assert_eq!(flash, u32::from(CHECKPOINT_FLASH_FRAMES));
    }

    #[test]
    fn a_playing_script_ages_the_effects_one_frame_per_update() {
        let dir = TestDir::new("pace-playing");
        let mut app = app(&dir, Driver::Person);
        let scenario = Scenario::new("wait").steps([Step::wait(1000)]);
        app.world_mut()
            .resource_mut::<ScenarioPlayer>()
            .start(scenario);
        app.update();
        let (flash, _) = notice_updates(&mut app);
        assert_eq!(flash, u32::from(CHECKPOINT_FLASH_FRAMES));
    }

    #[test]
    fn a_halted_run_ages_the_effects_in_real_time_until_it_resumes() {
        let dir = TestDir::new("pace-halted");
        let mut app = app(&dir, Driver::Person);
        let scenario = Scenario::new("wait").steps([Step::wait(1000)]);
        let mut player = app.world_mut().resource_mut::<ScenarioPlayer>();
        player.pause_before(Some(0));
        player.start(scenario);
        app.update();
        assert!(app.world().resource::<ScenarioPlayer>().halted());
        let (flash, _) = notice_updates(&mut app);
        assert!(
            flash.abs_diff(at_144_hz(CHECKPOINT_FLASH_FRAMES)) <= 3,
            "{flash}"
        );

        app.world_mut()
            .resource_mut::<ScenarioPlayer>()
            .pause_before(None);
        app.update();
        let (flash, _) = notice_updates(&mut app);
        assert_eq!(flash, u32::from(CHECKPOINT_FLASH_FRAMES));
    }
}
