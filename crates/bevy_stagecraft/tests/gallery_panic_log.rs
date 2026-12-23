#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup, and the app under test panics on purpose"
)]

extern crate alloc;

use alloc::sync::Arc;
use std::{io, sync::Mutex};

use bevy::{
    log::{tracing, tracing_subscriber},
    prelude::*,
};
use bevy_stagecraft::{
    Gallery, GalleryPlugin, HeadlessPlugins, Scenario, Step,
    gallery::{GalleryAction, GalleryState},
    player::ScenarioReport,
};

#[derive(Clone, Default)]
struct Logged(Arc<Mutex<Vec<u8>>>);

impl io::Write for Logged {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("the log").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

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
    let logged = Logged::default();
    let writer = logged.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let scenario = Scenario::new("calm").steps([Step::wait(2)]);
        let mut app = App::new();
        app.add_plugins((
            HeadlessPlugins::default(),
            GalleryPlugin::new(Gallery::new().group("All", [scenario])).with_loop_pause(u16::MAX),
        ))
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
    let text = String::from_utf8_lossy(&logged.0.lock().expect("the log")).into_owned();

    assert_eq!(lines_with(&text, "the same every frame"), 1, "{text}");
    assert_eq!(lines_with(&text, ""), 32, "{text}");
}
