use crate::common::*;
use crate::support::*;
use bevy::{
    prelude::*,
    ui::{ComputedNode, ComputedUiTargetCamera, OverflowAxis, UiGlobalTransform},
};
use bevy_stagecraft::{
    Gallery, GalleryAction, GalleryEntry, GalleryPlugin, Scenario, ScenariosCamera, Step,
    overlay::OverlayRoot,
};

fn long_scenario() -> Scenario {
    let steps: Vec<Step> = (0..40).map(|_| Step::wait(1)).collect();
    Scenario::new("long").setup(spawn_app).steps(steps)
}

fn gallery_of(entries: u32) -> Gallery {
    let mut all = vec![GalleryEntry::new(long_scenario())];
    all.extend((1..entries).map(|at| GalleryEntry::new(adds(at))));
    Gallery::new().group("All", all)
}

fn panel_heights(app: &mut App) -> (f32, f32) {
    let world = app.world_mut();
    let mut lists: Vec<(f32, f32)> = world
        .query::<(&Node, &ComputedNode, &UiGlobalTransform)>()
        .iter(world)
        .filter(|(style, ..)| style.overflow.y == OverflowAxis::Scroll)
        .map(|(_, node, transform)| {
            (
                transform.affine().translation.y,
                node.size().y * node.inverse_scale_factor(),
            )
        })
        .collect();
    lists.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(lists.len(), 2, "the catalogue and the details panel");
    (lists[0].1, lists[1].1)
}

#[test]
fn the_scenarios_window_has_its_own_camera_and_the_overlay_stays_with_the_app() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 6);
    let world = app.world_mut();
    let scenarios_camera = world
        .query_filtered::<Entity, With<ScenariosCamera>>()
        .single(world)
        .expect("one Scenarios camera");
    let app_camera = world
        .query_filtered::<Entity, (With<Camera2d>, Without<ScenariosCamera>)>()
        .single(world)
        .expect("the app's camera");
    let overlay: Vec<_> = world
        .query_filtered::<&ComputedUiTargetCamera, With<OverlayRoot>>()
        .iter(world)
        .map(ComputedUiTargetCamera::get)
        .collect();
    assert_ne!(overlay.len(), 0);
    assert!(
        overlay.iter().all(|camera| *camera == Some(app_camera)),
        "the overlay is drawn by the app's camera, not the Scenarios one"
    );
    let on_scenarios_camera = world
        .query::<&ComputedUiTargetCamera>()
        .iter(world)
        .filter(|camera| camera.get() == Some(scenarios_camera))
        .count();
    assert!(
        on_scenarios_camera > 10,
        "the Scenarios UI is on its own camera"
    );
}

#[test]
fn the_scenarios_window_is_a_second_window_with_a_catalogue_of_results() {
    let mut app = gallery_app();
    let primary = primary(&mut app);
    let second = scenarios_window(&mut app);
    assert_ne!(primary, second);
    let title = &app.world().get::<Window>(second).expect("window").title;
    assert_eq!(title, "Scenarios");
    for name in [
        "add 2",
        "add 3",
        "restart button",
        "Counting",
        "Names",
        "Two clicks",
    ] {
        let shown = app
            .world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == name);
        assert!(shown, "the window lists {name}");
    }
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 400, finished);
    app.update();
    app.update();
    let marks: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    assert!(marks.iter().any(|text| text == "PASS"), "{marks:?}");
    assert!(
        marks.iter().any(|text| text == "PASS `Count.0` is 2"),
        "the live list shows each check with its mark: {marks:?}"
    );
}

#[test]
fn a_long_catalogue_and_a_long_list_of_steps_share_the_window_half_and_half() {
    let mut app = app_with(GalleryPlugin::new(gallery_of(60)).with_reset(reset_app));
    ask(&mut app, GalleryAction::Select(0));
    settle(&mut app);
    let (catalogue, details) = panel_heights(&mut app);
    assert!(
        catalogue > 100.0 && details > 100.0,
        "{catalogue} {details}"
    );
    assert!(
        (catalogue - details).abs() < 2.0,
        "{catalogue} vs {details}"
    );
}

#[test]
fn a_long_catalogue_leaves_a_selected_scenarios_details_a_fifth_at_least() {
    let mut app = app_with(GalleryPlugin::new(gallery_of(60)).with_reset(reset_app));
    settle(&mut app);
    let (catalogue, details) = panel_heights(&mut app);
    let share = details / (catalogue + details);
    assert!((share - 0.2).abs() < 0.01, "the details panel had {share}");
}

#[test]
fn a_short_catalogue_gives_the_rest_to_a_long_list_of_steps() {
    let mut app = app_with(GalleryPlugin::new(gallery_of(2)).with_reset(reset_app));
    ask(&mut app, GalleryAction::Select(0));
    settle(&mut app);
    let (catalogue, details) = panel_heights(&mut app);
    assert!(details > catalogue * 1.5, "{catalogue} vs {details}");
    let share = catalogue / (catalogue + details);
    assert!(share >= 0.19, "the catalogue had {share}");
}
