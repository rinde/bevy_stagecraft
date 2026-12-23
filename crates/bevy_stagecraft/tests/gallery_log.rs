#![allow(clippy::expect_used, reason = "tests may panic on a broken setup")]

mod common;

use bevy::prelude::*;
use bevy_stagecraft::{Gallery, GalleryPlugin, HeadlessPlugins, Registry};
use common::logged_during;

#[test]
fn the_error_of_the_first_directory_scan_is_logged() {
    let dir = std::env::temp_dir().join(format!("rin-gallery-unlogged-{}", std::process::id()));
    let text = logged_during(|| {
        let gallery = Gallery::new().directory("Missing", dir, &Registry::default());
        let mut app = App::new();
        app.add_plugins((HeadlessPlugins::default(), GalleryPlugin::new(gallery)));
        app.finish();
    });
    assert!(
        text.contains("a gallery directory could not be read"),
        "{text}"
    );
    assert!(text.contains("rin-gallery-unlogged"), "{text}");
}
