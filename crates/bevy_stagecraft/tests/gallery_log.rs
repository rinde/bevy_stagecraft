#![allow(clippy::expect_used, reason = "tests may panic on a broken setup")]

mod common;

use bevy::prelude::*;
use bevy_stagecraft::{Gallery, GalleryPlugin, HeadlessPlugins, Registry, Variant};
use common::logged_during;

#[test]
fn what_is_wrong_with_the_gallery_is_logged_when_it_starts() {
    let dir = std::env::temp_dir().join(format!("rin-gallery-unlogged-{}", std::process::id()));
    let text = logged_during(|| {
        let gallery = Gallery::new()
            .directory("Missing", dir, &Registry::default())
            .variants([Variant::new("narrow"), Variant::new("narrow")]);
        let mut app = App::new();
        app.add_plugins((HeadlessPlugins::default(), GalleryPlugin::new(gallery)));
        app.finish();
    });
    assert!(
        text.contains("a gallery directory could not be read"),
        "{text}"
    );
    assert!(text.contains("rin-gallery-unlogged"), "{text}");
    assert!(text.contains("two variants are named `narrow`"), "{text}");
}
