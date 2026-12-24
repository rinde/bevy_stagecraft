use crate::common::*;
use crate::support::*;
use bevy::{
    prelude::*,
    ui::{ComputedNode, OverflowAxis, UiGlobalTransform},
};
use bevy_stagecraft::{
    Gallery, GalleryAction, GalleryPlugin, GalleryState, GalleryTab, Scenario, Step,
    player::ScenarioReport,
};

const STEPS: usize = 40;

fn long(name: &str) -> Scenario {
    let steps: Vec<Step> = (0..STEPS).map(|_| Step::wait(4)).collect();
    Scenario::new(name).setup(spawn_app).steps(steps)
}

fn short(index: usize) -> Scenario {
    Scenario::new(format!("short {index:02}"))
        .setup(spawn_app)
        .steps([Step::wait(1)])
}

fn app_of(scenarios: impl IntoIterator<Item = Scenario>) -> App {
    app_with(
        GalleryPlugin::new(Gallery::new().group("All", scenarios))
            .with_reset(reset_app)
            .with_loop_pause(2),
    )
}

/// The scrolling list around a text, and the text's ancestor that is in the list.
fn list_of(world: &World, mut row: Entity) -> Option<(Entity, Entity)> {
    loop {
        let parent = world.get::<ChildOf>(row)?.parent();
        let scrolls = world
            .get::<Node>(parent)
            .is_some_and(|node| node.overflow.y == OverflowAxis::Scroll);
        if scrolls {
            return Some((parent, row));
        }
        row = parent;
    }
}

/// The topmost list with a text that starts with `starts`: a scenario is named in both.
fn row_in_list(app: &mut App, starts: &str) -> (Entity, Entity) {
    let world = app.world_mut();
    let texts: Vec<Entity> = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .filter(|(_, text)| text.0.starts_with(starts))
        .map(|(entity, _)| entity)
        .collect();
    texts
        .into_iter()
        .filter_map(|text| list_of(app.world(), text))
        .min_by(|a, b| edges(app, a.0).0.total_cmp(&edges(app, b.0).0))
        .unwrap_or_else(|| panic!("no list has a text that starts with {starts:?}"))
}

/// Top and bottom, in physical pixels.
fn edges(app: &App, entity: Entity) -> (f32, f32) {
    let node = app.world().get::<ComputedNode>(entity).expect("laid out");
    let at = app
        .world()
        .get::<UiGlobalTransform>(entity)
        .expect("placed");
    let (middle, half) = (at.affine().translation.y, node.size().y / 2.0);
    (middle - half, middle + half)
}

fn in_view(app: &mut App, starts: &str) -> bool {
    let (list, row) = row_in_list(app, starts);
    let ((top, bottom), (row_top, row_bottom)) = (edges(app, list), edges(app, row));
    row_top >= top - 1.0 && row_bottom <= bottom + 1.0
}

fn step(number: usize) -> String {
    format!("PASS {number}. ")
}

fn passed_steps(world: &World) -> usize {
    world
        .resource::<ScenarioReport>()
        .steps
        .iter()
        .filter(|record| record.outcome != bevy_stagecraft::player::Outcome::Skipped)
        .count()
}

fn play_to_step(app: &mut App, number: usize) {
    run_until(app, 2_000, |world| passed_steps(world) >= number);
    app.update();
    app.update();
}

fn steps_scroll(app: &mut App) -> f32 {
    let (list, _) = row_in_list(app, "Steps (click");
    app.world()
        .get::<ScrollPosition>(list)
        .expect("scrolls")
        .0
        .y
}

fn wheel_over_steps(app: &mut App, lines: f32) {
    let window = scenarios_window(app);
    let (list, _) = row_in_list(app, "Steps (click");
    let node = app.world().get::<ComputedNode>(list).expect("laid out");
    let scale = node.inverse_scale_factor();
    let middle = app
        .world()
        .get::<UiGlobalTransform>(list)
        .expect("placed")
        .affine()
        .translation;
    move_in(app, window, middle * scale);
    app.update();
    app.update();
    real_wheel(app, window, lines);
    settle(app);
}

#[test]
fn the_list_of_steps_follows_a_step_far_down() {
    let mut app = app_of([long("long")]);
    ask(&mut app, GalleryAction::Select(0));
    play_to_step(&mut app, 30);
    assert!(in_view(&mut app, &step(30)));
    assert!(steps_scroll(&mut app) > 0.0);
}

#[test]
fn a_list_of_steps_scrolled_by_hand_stays_until_the_scenario_starts_again() {
    let mut app = app_of([long("long")]);
    ask(&mut app, GalleryAction::Select(0));
    play_to_step(&mut app, 20);
    wheel_over_steps(&mut app, 3.0);
    let left_at = steps_scroll(&mut app);
    play_to_step(&mut app, 35);
    assert!((steps_scroll(&mut app) - left_at).abs() < 1.0);
    assert!(!in_view(&mut app, &step(35)));

    ask(&mut app, GalleryAction::Restart);
    settle(&mut app);
    assert!(steps_scroll(&mut app) < 1.0, "a new run starts at the top");
    play_to_step(&mut app, 30);
    assert!(in_view(&mut app, &step(30)));
}

#[test]
fn the_trace_tab_opens_at_its_top_and_the_list_of_steps_keeps_its_place() {
    let mut app = app_of([long("long")]);
    ask(&mut app, GalleryAction::Select(0));
    play_to_step(&mut app, 30);
    ask(&mut app, GalleryAction::TogglePlay);
    settle(&mut app);
    let followed_to = steps_scroll(&mut app);
    assert!(followed_to > 0.0);

    ask(&mut app, GalleryAction::ShowTab(GalleryTab::Trace));
    settle(&mut app);
    assert!(steps_scroll(&mut app) < 1.0);

    ask(&mut app, GalleryAction::ShowTab(GalleryTab::Scenario));
    settle(&mut app);
    assert!((steps_scroll(&mut app) - followed_to).abs() < 1.0);
    assert!(in_view(&mut app, &step(30)));
}

#[test]
fn a_place_scrolled_to_by_hand_is_kept_across_the_trace_tab() {
    let mut app = app_of([long("long")]);
    ask(&mut app, GalleryAction::Select(0));
    play_to_step(&mut app, 30);
    ask(&mut app, GalleryAction::TogglePlay);
    wheel_over_steps(&mut app, 3.0);
    let left_at = steps_scroll(&mut app);
    ask(&mut app, GalleryAction::ShowTab(GalleryTab::Trace));
    settle(&mut app);
    wheel_over_steps(&mut app, -3.0);
    ask(&mut app, GalleryAction::ShowTab(GalleryTab::Scenario));
    settle(&mut app);
    assert!((steps_scroll(&mut app) - left_at).abs() < 1.0);
}

#[test]
fn selecting_the_last_scenario_in_view_keeps_it_in_view() {
    let mut app = app_of((0..60).map(|index| long(&format!("long {index:02}"))));
    settle(&mut app);
    let last = (0..60)
        .take_while(|index| in_view(&mut app, &format!("long {index:02}")))
        .last()
        .expect("some are in view");
    let name = format!("long {last:02}");
    let (panel, _) = row_in_list(&mut app, &name);
    let before = edges(&app, panel);
    ask(&mut app, GalleryAction::Select(last));
    settle(&mut app);
    assert!(edges(&app, panel).1 < before.1, "the details took room");
    assert!(in_view(&mut app, &name));
    let (_, row) = row_in_list(&mut app, &name);
    let below = edges(&app, panel).1 - edges(&app, row).1;
    assert!(below.abs() < 2.0, "scrolled {below} further than needed");
}

#[test]
fn the_list_of_scenarios_follows_run_all() {
    let mut app = app_of((0..40).map(short));
    settle(&mut app);
    ask(&mut app, GalleryAction::RunAll);
    for index in [20, 39] {
        run_until(&mut app, 2_000, |world| {
            world.resource::<GalleryState>().selected() == Some(index)
        });
        app.update();
        app.update();
        app.update();
        assert!(in_view(&mut app, &format!("short {index:02}")));
    }
}
