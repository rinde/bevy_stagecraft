#![allow(
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

use bevy::{input::mouse::AccumulatedMouseMotion, prelude::*};
use bevy_stagecraft::{Scenario, Step, Target};

#[derive(Resource, Default)]
struct Summed(Vec2);

fn spawn_camera(world: &mut World) {
    world.spawn(Camera2d);
}

const fn at(x: f32, y: f32) -> Target {
    Target::Screen(Vec2::new(x, y))
}

fn sum(steps: impl IntoIterator<Item = Step>) -> Vec2 {
    let scenario = Scenario::new("motion").setup(spawn_camera).steps(steps);
    let mut app = scenario.headless_app();
    app.init_resource::<Summed>().add_systems(
        Update,
        |motion: Res<AccumulatedMouseMotion>, mut summed: ResMut<Summed>| summed.0 += motion.delta,
    );
    let report = scenario.run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    app.world().resource::<Summed>().0
}

fn assert_sum(steps: impl IntoIterator<Item = Step> + Clone, expected: Vec2) {
    let first = sum(steps.clone());
    assert!(
        first.abs_diff_eq(expected, 1e-3),
        "{first} is not {expected}"
    );
    assert_eq!(sum(steps), first, "a second run differs");
}

#[test]
fn a_move_counts_from_the_window_corner_then_from_the_last_position() {
    assert_sum([Step::move_to(at(100.0, 80.0))], Vec2::new(100.0, 80.0));
    assert_sum(
        [
            Step::move_to(at(100.0, 80.0)),
            Step::move_to(at(40.0, 90.0)),
        ],
        Vec2::new(40.0, 90.0),
    );
}

#[test]
fn a_glide_adds_up_to_its_distance() {
    assert_sum([Step::glide(at(130.0, 70.0), 7)], Vec2::new(130.0, 70.0));
}

#[test]
fn a_drag_adds_up_to_its_distance() {
    assert_sum(
        [Step::drag(at(100.0, 100.0), at(250.0, 40.0), 9)],
        Vec2::new(250.0, 40.0),
    );
}

#[test]
fn every_position_of_a_burst_counts() {
    assert_sum(
        [Step::move_burst([
            Vec2::new(50.0, 60.0),
            Vec2::new(90.0, 20.0),
            Vec2::new(70.0, 30.0),
        ])],
        Vec2::new(70.0, 30.0),
    );
}

#[test]
fn typing_into_a_target_counts_its_move_there() {
    assert_sum(
        [Step::type_into("a", at(60.0, 40.0))],
        Vec2::new(60.0, 40.0),
    );
}

#[test]
fn touch_steps_add_nothing() {
    assert_sum(
        [
            Step::touch_down(at(100.0, 100.0)),
            Step::touch_move(at(200.0, 150.0)),
            Step::touch_up(),
            Step::touch_tap(at(20.0, 20.0)),
            Step::touch_drag(at(30.0, 30.0), at(300.0, 200.0), 5),
        ],
        Vec2::ZERO,
    );
}
