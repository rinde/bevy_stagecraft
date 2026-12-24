use crate::{common::*, responsive::*, support::*};
use bevy::prelude::*;
use bevy_stagecraft::{
    Gallery, GalleryAction, GalleryEntry, GalleryPlugin, GalleryState, Scenario, ScenarioResult,
    Step, Target,
};

const SECOND_IN_A_COLUMN: Vec2 = Vec2::new(100.0, 150.0);

fn resizing() -> Scenario {
    Scenario::new("resizing")
        .setup(spawn_toolbar_to_reset)
        .window_size(800, 600)
        .steps([
            Step::resize(400, 600),
            Step::rescale(2.0),
            Step::move_to(Target::screen(SECOND_IN_A_COLUMN)),
            Step::click(),
        ])
}

fn spawn_toolbar_to_reset(world: &mut World) {
    spawn_toolbar(world);
    let toolbars: Vec<Entity> = world
        .query_filtered::<Entity, With<Toolbar>>()
        .iter(world)
        .collect();
    for toolbar in toolbars {
        world.entity_mut(toolbar).insert(AppRoot);
    }
}

fn app() -> App {
    let gallery = Gallery::new().group(
        "Sizes",
        [
            GalleryEntry::new(resizing()),
            GalleryEntry::new(Scenario::new("untouched").setup(spawn_toolbar_to_reset)),
        ],
    );
    let mut app = app_with(GalleryPlugin::new(gallery).with_reset(reset_app));
    add_responsive_app(&mut app);
    app
}

fn play(app: &mut App, entry: usize) {
    ask(app, GalleryAction::Select(entry));
    run_until(app, 400, finished);
}

fn window_of(app: &mut App) -> (Vec2, f32) {
    let entity = primary(app);
    let window = app.world().get::<Window>(entity).expect("window");
    (window.size(), window.scale_factor())
}

fn direction(app: &mut App) -> FlexDirection {
    app.world_mut()
        .query_filtered::<&Node, With<Toolbar>>()
        .single(app.world())
        .expect("one toolbar")
        .flex_direction
}

#[test]
fn a_resized_app_takes_a_click_in_its_new_layout_in_the_gallery() {
    let mut app = app();

    play(&mut app, 0);

    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.result(0), Some(ScenarioResult::Passed));
    assert_eq!(app.world().resource::<Clicked>().0, ["Second"]);
    assert_eq!(window_of(&mut app), (Vec2::new(400.0, 600.0), 2.0));
    assert_eq!(direction(&mut app), FlexDirection::Column);
}

#[test]
fn the_gallery_puts_its_window_back_after_a_run_that_resized_it() {
    let mut app = app();
    let before = window_of(&mut app);
    play(&mut app, 0);

    play(&mut app, 1);

    assert_eq!(window_of(&mut app), before);
    assert_eq!(direction(&mut app), FlexDirection::Row, "the app was told");
}

fn physical_cursor(app: &mut App) -> Option<Vec2> {
    let entity = primary(app);
    let window = app.world().get::<Window>(entity).expect("window");
    window.physical_cursor_position()
}

/// What winit does when the person moves the pointer over the window.
fn put_real_cursor(app: &mut App, at: Vec2) {
    let entity = primary(app);
    let mut window = app.world_mut().get_mut::<Window>(entity).expect("window");
    window.set_physical_cursor_position(Some(at.as_dvec2()));
}

#[test]
fn a_run_that_rescales_and_the_next_pick_leave_the_real_pointer_where_it_is() {
    let mut app = app();
    let at = Vec2::new(300.0, 300.0);
    put_real_cursor(&mut app, at);

    play(&mut app, 0);
    app.update();
    let after_the_run = physical_cursor(&mut app);
    play(&mut app, 1);

    assert_eq!(app.world().resource::<Clicked>().0, ["Second"]);
    assert_eq!(after_the_run, Some(at));
    assert_eq!(physical_cursor(&mut app), Some(at), "after the next pick");
}

#[test]
fn a_pick_after_taking_over_a_rescaled_app_leaves_the_real_pointer_where_it_is() {
    let mut app = app();
    let at = Vec2::new(300.0, 300.0);
    play(&mut app, 0);
    ask(&mut app, GalleryAction::TakeOver);
    put_real_cursor(&mut app, at);

    play(&mut app, 1);

    assert_eq!(physical_cursor(&mut app), Some(at));
}
