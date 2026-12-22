#![allow(clippy::expect_used, reason = "tests may panic on a broken setup")]

extern crate alloc;

use alloc::sync::Arc;
use std::{io, sync::Mutex};

use bevy::{
    log::{tracing, tracing_subscriber},
    prelude::*,
};
use bevy_stagecraft::{Gallery, GalleryPlugin, HeadlessPlugins, Registry};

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

#[test]
fn the_error_of_the_first_directory_scan_is_logged() {
    let dir = std::env::temp_dir().join(format!("rin-gallery-unlogged-{}", std::process::id()));
    let logged = Logged::default();
    let writer = logged.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let gallery = Gallery::new().directory("Missing", dir, &Registry::default());
        let mut app = App::new();
        app.add_plugins((HeadlessPlugins::default(), GalleryPlugin::new(gallery)));
        app.finish();
    });
    let text = String::from_utf8_lossy(&logged.0.lock().expect("the log")).into_owned();
    assert!(
        text.contains("a gallery directory could not be read"),
        "{text}"
    );
    assert!(text.contains("rin-gallery-unlogged"), "{text}");
}
