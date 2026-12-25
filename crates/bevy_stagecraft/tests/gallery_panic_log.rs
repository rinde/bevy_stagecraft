#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup, and the app under test panics on purpose"
)]

mod common;

use bevy::prelude::*;
use bevy_stagecraft::{
    FRAME_STEP, Gallery, GalleryPlugin, HeadlessPlugins, Scenario, Step, SyntheticInput,
    gallery::{GalleryAction, GalleryState, PacedUpdate},
    player::ScenarioReport,
};
use common::logged_during;

#[derive(Resource)]
struct Armed;

fn explode_the_same_way(armed: Option<Res<Armed>>) {
    assert!(armed.is_none(), "the same every frame");
}

fn explode_differently(armed: Option<Res<Armed>>, mut frame: Local<u32>) {
    if armed.is_some() {
        *frame += 1;
        panic!("new on frame {}", *frame);
    }
}

fn lines_with(text: &str, part: &str) -> usize {
    text.lines()
        .filter(|line| line.contains("outside a scenario run") && line.contains(part))
        .count()
}

#[test]
fn a_panic_between_runs_is_logged_once_per_message_and_only_up_to_a_limit() {
    let text = logged_during(|| {
        let scenario = Scenario::new("calm").steps([Step::wait(2)]);
        let mut app = App::new();
        app.add_plugins((
            HeadlessPlugins::default(),
            GalleryPlugin::new(Gallery::new().group("All", [scenario])).with_loop_pause(u16::MAX),
        ))
        .insert_resource(PacedUpdate(FRAME_STEP))
        .add_systems(Update, (explode_the_same_way, explode_differently));
        app.finish();
        app.cleanup();
        app.update();
        app.world_mut()
            .resource_mut::<GalleryState>()
            .request(GalleryAction::Select(0));
        for _ in 0..100 {
            app.update();
        }
        assert!(app.world().resource::<ScenarioReport>().finished);

        app.world_mut().insert_resource(Armed);
        for _ in 0..50 {
            app.update();
        }
    });

    assert_eq!(lines_with(&text, "the same every frame"), 1, "{text}");
    assert_eq!(lines_with(&text, ""), 32, "{text}");
}

fn explode_on_release(keys: Res<ButtonInput<KeyCode>>) {
    assert!(!keys.just_released(KeyCode::KeyA), "the release broke");
}

#[test]
fn a_panic_on_a_release_made_by_selecting_what_does_not_run_is_logged() {
    for not_run in [
        Scenario::new("disabled").skip("issue 7"),
        Scenario::new("another variant").variants(["narrow"]),
    ] {
        let name = not_run.name().to_owned();
        let text = logged_during(|| {
            let held = Scenario::new("held").steps([Step::wait(1000)]);
            let mut app = App::new();
            app.add_plugins((
                HeadlessPlugins::default(),
                GalleryPlugin::new(Gallery::new().group("All", [held, not_run])),
            ))
            .insert_resource(PacedUpdate(FRAME_STEP))
            .add_systems(Update, explode_on_release);
            app.finish();
            app.cleanup();
            app.update();
            app.world_mut()
                .resource_mut::<GalleryState>()
                .request(GalleryAction::Select(0));
            app.update();
            app.world_mut()
                .resource_mut::<SyntheticInput>()
                .press_key(KeyCode::KeyA);
            app.update();
            app.world_mut()
                .resource_mut::<GalleryState>()
                .request(GalleryAction::Select(1));
            for _ in 0..5 {
                app.update();
            }
        });

        assert!(text.contains("the release broke"), "{name}: {text}");
    }
}

#[test]
fn a_panic_on_a_release_made_for_new_from_empty_is_logged() {
    for selects_first in [true, false] {
        let text = logged_during(|| {
            let held = Scenario::new("held").steps([Step::wait(1000)]);
            let mut app = App::new();
            app.add_plugins((
                HeadlessPlugins::default(),
                GalleryPlugin::new(Gallery::new().group("All", [held, Scenario::new("next")])),
            ))
            .insert_resource(PacedUpdate(FRAME_STEP))
            .add_systems(Update, explode_on_release);
            app.finish();
            app.cleanup();
            app.update();
            app.world_mut()
                .resource_mut::<GalleryState>()
                .request(GalleryAction::Select(0));
            app.update();
            app.world_mut()
                .resource_mut::<SyntheticInput>()
                .press_key(KeyCode::KeyA);
            app.update();
            if selects_first {
                app.world_mut()
                    .resource_mut::<GalleryState>()
                    .request(GalleryAction::Select(1));
                app.update();
                app.update();
            }
            app.world_mut()
                .resource_mut::<GalleryState>()
                .request(GalleryAction::NewEmpty);
            for _ in 0..8 {
                app.update();
            }
        });

        assert!(
            text.contains("the release broke"),
            "selects first: {selects_first}: {text}"
        );
    }
}

#[test]
fn a_panic_while_a_selection_settles_is_logged_when_another_is_selected() {
    let text = logged_during(|| {
        let armed = Scenario::new("armed")
            .setup(|world| world.insert_resource(Armed))
            .steps([Step::wait(1000)]);
        let mut app = App::new();
        app.add_plugins((
            HeadlessPlugins::default(),
            GalleryPlugin::new(Gallery::new().group("All", [armed, Scenario::new("next")]))
                .with_reset(|world| {
                    world.remove_resource::<Armed>();
                }),
        ))
        .insert_resource(PacedUpdate(FRAME_STEP))
        .add_systems(Update, explode_the_same_way);
        app.finish();
        app.cleanup();
        app.update();
        app.world_mut()
            .resource_mut::<GalleryState>()
            .request(GalleryAction::Select(0));
        app.update();
        app.world_mut()
            .resource_mut::<GalleryState>()
            .request(GalleryAction::Select(1));
        for _ in 0..8 {
            app.update();
        }
    });

    assert!(text.contains("the same every frame"), "{text}");
}
