#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

mod common;

use bevy::{
    prelude::*,
    ui_widgets::{Activate, Button, ScrollArea},
};
use bevy_stagecraft::{
    LoadError, Registry, Scenario, ScenarioReport, Step, Target, TargetDescriptions, step_title,
};
use common::{failure, labeled_button, load_steps};

const ROWS: u32 = 50;
const ROW_HEIGHT: f32 = 30.0;
const SHORT_TIMEOUT: u16 = 5;

#[derive(Resource, Default)]
struct Clicked(Vec<String>);

#[derive(Component)]
struct Page;

#[derive(Component)]
struct List;

fn scrolling(height: f32) -> impl Bundle {
    (
        Node {
            width: px(200),
            height: px(height),
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Column,
            overflow: Overflow::scroll_y(),
            ..Node::default()
        },
        ScrollPosition::default(),
    )
}

fn spawn_rows(world: &mut World, list: Entity, rows: u32) {
    for row in 0..rows {
        let label = format!("Row {row}");
        world
            .spawn((
                Button,
                Node {
                    height: px(ROW_HEIGHT),
                    flex_shrink: 0.0,
                    ..Node::default()
                },
                ChildOf(list),
                children![Text::new(label.clone())],
            ))
            .observe(move |_: On<Activate>, mut clicked: ResMut<Clicked>| {
                clicked.0.push(label.clone());
            });
    }
}

fn root(world: &mut World) {
    world.init_resource::<Clicked>();
    world.spawn(Camera2d);
}

fn a_list(world: &mut World) {
    root(world);
    let list = world.spawn((List, ScrollArea, scrolling(200.0))).id();
    spawn_rows(world, list, ROWS);
}

fn a_list_in_a_page(world: &mut World) {
    root(world);
    let page = world.spawn((Page, ScrollArea, scrolling(300.0))).id();
    world.spawn((
        Node {
            height: px(500),
            flex_shrink: 0.0,
            ..Node::default()
        },
        ChildOf(page),
    ));
    let list = world
        .spawn((List, ScrollArea, scrolling(200.0), ChildOf(page)))
        .id();
    spawn_rows(world, list, ROWS);
}

fn a_list_that_does_not_scroll(world: &mut World) {
    root(world);
    let list = world.spawn((List, scrolling(200.0))).id();
    spawn_rows(world, list, ROWS);
}

fn a_list_taller_than_the_window(world: &mut World) {
    root(world);
    let list = world.spawn((List, ScrollArea, scrolling(3000.0))).id();
    spawn_rows(world, list, 100);
}

#[derive(Component)]
struct Grown;

/// Puts rows above the others once the list has first scrolled, as content that loads late does.
fn grow_above_once_scrolled(
    mut commands: Commands,
    lists: Query<(Entity, &ScrollPosition), (With<List>, Without<Grown>)>,
) {
    for (list, position) in &lists {
        if position.0.y > 0.0 {
            let rows: Vec<Entity> = (0..10)
                .map(|_| {
                    commands
                        .spawn(Node {
                            height: px(ROW_HEIGHT),
                            flex_shrink: 0.0,
                            ..Node::default()
                        })
                        .id()
                })
                .collect();
            commands
                .entity(list)
                .insert(Grown)
                .insert_children(0, &rows);
        }
    }
}

fn a_button_outside_any_list(world: &mut World) {
    root(world);
    world.spawn(labeled_button("Alone"));
}

fn click_row(setup: fn(&mut World), row: &str) -> Scenario {
    Scenario::new("click a row").setup(setup).steps([
        Step::scroll_into_view(Target::text(row)),
        Step::move_to(Target::text(row)),
        Step::click(),
        Step::wait(2),
    ])
}

fn run(scenario: &Scenario) -> (ScenarioReport, App) {
    let mut app = scenario.headless_app();
    let report = scenario.run_in(&mut app);
    (report, app)
}

fn offset<Area: Component>(app: &mut App) -> f32 {
    let world = app.world_mut();
    let mut query = world.query_filtered::<&ScrollPosition, With<Area>>();
    query.iter(world).next().expect("the area").0.y
}

fn clicked(app: &App) -> Vec<String> {
    app.world()
        .get_resource::<Clicked>()
        .expect("clicks")
        .0
        .clone()
}

#[test]
fn a_row_far_down_a_list_is_scrolled_to_and_clicked() {
    let (report, mut app) = run(&click_row(a_list, "Row 40"));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicked(&app), ["Row 40"]);
    assert!(offset::<List>(&mut app) > 0.0);
}

#[test]
fn a_row_above_what_shows_is_scrolled_back_to() {
    let scenario = click_row(a_list, "Row 40").steps([
        Step::scroll_into_view(Target::text("Row 3")),
        Step::move_to(Target::text("Row 3")),
        Step::click(),
        Step::wait(2),
    ]);
    let (report, app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicked(&app), ["Row 40", "Row 3"]);
}

#[test]
fn a_row_of_a_list_inside_a_scrolling_page_scrolls_both() {
    let (report, mut app) = run(&click_row(a_list_in_a_page, "Row 40"));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicked(&app), ["Row 40"]);
    assert!(offset::<List>(&mut app) > 0.0);
    assert!(offset::<Page>(&mut app) > 0.0);
}

#[test]
fn a_widget_that_is_already_visible_scrolls_nothing() {
    let (report, mut app) = run(&click_row(a_list, "Row 1"));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicked(&app), ["Row 1"]);
    assert!(offset::<List>(&mut app).abs() < f32::EPSILON);
}

#[test]
fn a_widget_in_view_outside_any_list_needs_no_scroll_area() {
    let scenario = Scenario::new("alone")
        .setup(a_button_outside_any_list)
        .step(Step::scroll_into_view(Target::text("Alone")));
    let (report, _) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn an_area_that_does_not_scroll_fails_naming_scroll_area() {
    let scenario = Scenario::new("stuck")
        .setup(a_list_that_does_not_scroll)
        .step(Step::scroll_into_view(Target::text("Row 40")).with_timeout(SHORT_TIMEOUT));
    let (report, _) = run(&scenario);
    assert_eq!(
        failure(&report, 0),
        "Text(\"Row 40\") is not visible: its middle is clipped away; nothing scrolled: \
         the app does not use Bevy's `ScrollArea` there (still after 5 frames)"
    );
}

#[test]
fn a_scroll_area_that_cannot_show_the_widget_is_not_reported_as_missing() {
    let scenario = Scenario::new("too tall")
        .setup(a_list_taller_than_the_window)
        .step(Step::scroll_into_view(Target::text("Row 80")).with_timeout(SHORT_TIMEOUT));
    let (report, _) = run(&scenario);
    assert_eq!(
        failure(&report, 0),
        "Text(\"Row 80\") is not visible: its middle lies outside the window; \
         the `ScrollArea`s around it cannot bring it into view (still after 5 frames)"
    );
}

#[test]
fn content_that_shifts_after_the_first_scroll_is_scrolled_to_again() {
    let scenario = click_row(a_list, "Row 40");
    let mut app = scenario.headless_app();
    app.add_systems(Update, grow_above_once_scrolled);
    let report = scenario.run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicked(&app), ["Row 40"]);
}

#[test]
fn the_trace_keeps_why_a_scroll_failed() {
    let (_, trace) = Scenario::new("stuck")
        .setup(a_list_that_does_not_scroll)
        .step(Step::scroll_into_view(Target::text("Row 40")).with_timeout(SHORT_TIMEOUT))
        .run_headless_traced();
    let found = &trace.step(0).expect("what step 0 recorded").targets;
    assert!(
        matches!(&found[0].found, Err(why) if why.contains("clipped away")),
        "{found:?}"
    );
}

#[test]
fn moving_to_a_clipped_row_does_not_scroll_and_names_the_step_that_does() {
    let scenario = Scenario::new("clipped")
        .setup(a_list)
        .step(Step::move_to(Target::text("Row 40")).with_timeout(SHORT_TIMEOUT));
    let (report, mut app) = run(&scenario);
    assert!(
        failure(&report, 0).contains("clipped away (a `ScrollIntoView` step scrolls to it)"),
        "{}",
        failure(&report, 0)
    );
    assert!(offset::<List>(&mut app).abs() < f32::EPSILON);
}

#[test]
fn a_forced_scroll_does_not_wait_for_the_widget_to_show() {
    let scenario = Scenario::new("forced")
        .setup(a_list_that_does_not_scroll)
        .step(Step::scroll_into_view(Target::text("Row 40")).forced());
    let (report, _) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn a_position_is_refused_when_the_scenario_loads() {
    let error = load_steps("ScrollIntoView(Screen((1.0, 2.0)))", &Registry::default())
        .expect_err("a position names no widget");
    assert!(
        matches!(&error, LoadError::Invalid { message, .. } if message.contains("needs a widget")),
        "{error}"
    );
}

#[test]
fn the_step_loads_from_ron_and_plays() {
    let scenario = load_steps(
        "ScrollIntoView(Text(\"Row 40\")), Timeout(120, ScrollIntoView(Text(\"Row 3\")))",
        &Registry::default(),
    )
    .expect("the steps load")
    .setup(a_list);
    let (report, _) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn the_trace_words_the_step_and_keeps_where_the_widget_ended_up() {
    let (report, trace) = click_row(a_list, "Row 40").run_headless_traced();
    let title = step_title(0, &report.steps, &TargetDescriptions::default()).expect("the step");
    assert!(
        title.contains("Scroll") && title.contains("Row 40") && title.contains("into view"),
        "{title}"
    );
    let found = &trace.step(0).expect("what step 0 recorded").targets;
    assert!(found.len() == 1 && found[0].found.is_ok(), "{found:?}");
}
