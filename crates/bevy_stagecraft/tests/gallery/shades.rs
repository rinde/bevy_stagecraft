use crate::common::*;
use crate::support::*;
use bevy::prelude::*;
use bevy_stagecraft::{Gallery, GalleryAction, GalleryPlugin, GalleryTab, Speed};

#[test]
fn only_the_buttons_that_are_on_have_a_border() {
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", [adds(2).tags(["bridge"]), adds(3)]))
            .with_reset(reset_app),
    );
    ask(&mut app, GalleryAction::Select(0));
    app.update();
    assert!(bordered(&mut app, "1x"));
    assert!(!bordered(&mut app, "2x"));
    assert!(bordered(&mut app, "all"));
    assert!(!bordered(&mut app, "bridge"));

    ask(&mut app, GalleryAction::SetSpeed(Speed::Double));
    ask(&mut app, GalleryAction::SelectTag(Some("bridge".into())));
    app.update();
    assert!(!bordered(&mut app, "1x"));
    assert!(bordered(&mut app, "2x"));
    assert!(!bordered(&mut app, "all"));
    assert!(bordered(&mut app, "bridge"));
}

#[test]
fn only_the_selected_entry_has_a_border() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(1));
    app.update();
    let entries = ["add 2", "add 3"].map(|name| {
        let label = text_node(&mut app, name);
        let head = app.world().get::<ChildOf>(label).expect("a head").parent();
        app.world().get::<ChildOf>(head).expect("an entry").parent()
    });
    assert_eq!(entries.map(|entry| has_border(&app, entry)), [false, true]);
}

#[test]
fn only_the_inspected_step_of_the_trace_has_a_border() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::ShowTab(GalleryTab::Trace));
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 500, finished);
    app.update();
    ask(&mut app, GalleryAction::InspectStep(1));
    app.update();
    // The panel's heading repeats the inspected step, outside any button.
    let shown_on = |app: &mut App, step: &str| {
        let world = app.world_mut();
        let parents: Vec<Entity> = world
            .query::<(&Text, &ChildOf)>()
            .iter(world)
            .filter(|(text, _)| text.0 == step)
            .map(|(_, child)| child.parent())
            .collect();
        parents.into_iter().any(|parent| has_border(app, parent))
    };
    assert!(shown_on(&mut app, "PASS 2. Click: Add"));
    assert!(!shown_on(&mut app, "PASS 1. Glide to Add"));
}
