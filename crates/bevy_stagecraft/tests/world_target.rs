#![allow(clippy::expect_used, reason = "tests may panic on a broken setup")]

use bevy::prelude::*;
use bevy_stagecraft::{HeadlessPlugins, NotUnderTest, Target, resolve};

const POINT: Vec3 = Vec3::new(100.0, 50.0, 0.0);
// Where `POINT` lands in a 1280x720 window through a camera at the origin.
const ON_SCREEN: Vec2 = Vec2::new(740.0, 310.0);

fn app() -> App {
    let mut app = App::new();
    app.add_plugins(HeadlessPlugins::default());
    app.finish();
    app.cleanup();
    app
}

fn camera(app: &mut App, order: isize, x: f32) -> Entity {
    app.world_mut()
        .spawn((
            Camera2d,
            Camera {
                order,
                ..Camera::default()
            },
            Transform::from_xyz(x, 0.0, 0.0),
        ))
        .id()
}

fn projected(app: &mut App) -> Result<Vec2, String> {
    app.update();
    app.update();
    resolve(app.world(), &Target::world(POINT)).map(|resolved| resolved.position)
}

fn assert_at(app: &mut App, expected: Vec2) {
    let found = projected(app).expect("the point projects");
    assert!(
        found.distance(expected) < 0.01,
        "projected to {found}, not {expected}"
    );
}

#[test]
fn a_world_target_is_projected_through_the_camera() {
    let mut app = app();
    camera(&mut app, 0, 40.0);
    assert_at(&mut app, ON_SCREEN - Vec2::new(40.0, 0.0));
}

#[test]
fn a_world_target_goes_through_the_camera_with_the_lowest_order() {
    let mut app = app();
    camera(&mut app, 2, 10.0);
    camera(&mut app, -1, 20.0);
    camera(&mut app, 1, 30.0);
    assert_at(&mut app, ON_SCREEN - Vec2::new(20.0, 0.0));
}

#[test]
fn cameras_of_equal_order_are_told_apart_by_entity_and_not_by_query_order() {
    let mut app = app();
    let first = camera(&mut app, 0, 10.0);
    let second = camera(&mut app, 0, 20.0);
    let (lower, x) = if first < second {
        (first, 10.0)
    } else {
        (second, 20.0)
    };
    // Moves the winner to a later archetype, so the query yields it last.
    app.world_mut().entity_mut(lower).insert(Name::new("lower"));
    assert_at(&mut app, ON_SCREEN - Vec2::new(x, 0.0));
}

#[test]
fn a_world_target_skips_tooling_and_inactive_cameras() {
    let mut app = app();
    camera(&mut app, 0, 0.0);
    let tooling = camera(&mut app, -2, 100.0);
    app.world_mut().entity_mut(tooling).insert(NotUnderTest);
    let off = camera(&mut app, -1, 200.0);
    app.world_mut()
        .get_mut::<Camera>(off)
        .expect("a camera")
        .is_active = false;
    assert_at(&mut app, ON_SCREEN);
}

#[test]
fn a_world_target_with_no_active_camera_says_so() {
    let mut app = app();
    let off = camera(&mut app, 0, 0.0);
    app.world_mut()
        .get_mut::<Camera>(off)
        .expect("a camera")
        .is_active = false;
    let message = projected(&mut app).expect_err("nothing to project through");
    assert!(message.contains("no active camera"), "{message}");
}
