#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

mod common;

use bevy::{
    prelude::*,
    ui::{FixedNode, IgnoreScroll},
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

fn sway(mut list: Single<&mut Node, With<List>>, mut right: Local<bool>) {
    *right = !*right;
    list.left = px(i32::from(*right));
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

/// A 200 px page holding a 100 px spacer and a list taller than the page's view.
fn a_tall_list_in_a_page(world: &mut World, height: f32, rows: u32) {
    root(world);
    let page = world.spawn((Page, ScrollArea, scrolling(200.0))).id();
    world.spawn((
        Node {
            height: px(100),
            flex_shrink: 0.0,
            ..Node::default()
        },
        ChildOf(page),
    ));
    let list = world
        .spawn((List, ScrollArea, scrolling(height), ChildOf(page)))
        .id();
    spawn_rows(world, list, rows);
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
        "Row 40 is not visible: its middle is clipped away; nothing scrolled: \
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
        "Row 80 is not visible: its middle lies outside the window; \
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
fn a_row_of_a_list_that_keeps_moving_is_not_scrolled_to() {
    let scenario = Scenario::new("moving")
        .setup(a_list)
        .step(Step::scroll_into_view(Target::text("Row 40")).with_timeout(SHORT_TIMEOUT));
    let mut app = scenario.headless_app();
    app.add_systems(Update, sway);
    let report = scenario.run_in(&mut app);
    assert_eq!(
        failure(&report, 0),
        "Row 40 is not stable: it moved or changed size during the last frame \
         (still after 5 frames)"
    );
    assert!(offset::<List>(&mut app).abs() < f32::EPSILON);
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

#[test]
fn every_row_is_reached_in_a_list_taller_than_the_page_around_it() {
    for (height, rows) in [(400.0, 50), (600.0, 50), (1000.0, 80)] {
        for row in 0..rows {
            let row = format!("Row {row}");
            let scenario = click_row(a_list, &row)
                .setup(move |world: &mut World| a_tall_list_in_a_page(world, height, rows));
            let (report, app) = run(&scenario);
            assert!(report.passed(), "{height} {row}: {:?}", report.failures());
            assert_eq!(clicked(&app), [row]);
        }
    }
}

#[test]
fn rows_of_a_tall_list_are_reached_one_after_the_other() {
    let rows = ["Row 79", "Row 7", "Row 26", "Row 0"];
    let scenario = Scenario::new("back and forth")
        .setup(|world: &mut World| a_tall_list_in_a_page(world, 1000.0, 80))
        .steps(rows.into_iter().flat_map(|row| {
            [
                Step::scroll_into_view(Target::text(row)),
                Step::move_to(Target::text(row)),
                Step::click(),
                Step::wait(2),
            ]
        }));
    let (report, app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicked(&app), rows);
}

/// Pages one in another, each with a spacer above an area that is taller than it.
fn three_areas_each_taller_than_the_one_around(world: &mut World) {
    root(world);
    let mut outer = world.spawn((ScrollArea, scrolling(200.0))).id();
    for height in [400.0, 700.0] {
        world.spawn((
            Node {
                height: px(100),
                flex_shrink: 0.0,
                ..Node::default()
            },
            ChildOf(outer),
        ));
        outer = world
            .spawn((ScrollArea, scrolling(height), ChildOf(outer)))
            .id();
    }
    spawn_rows(world, outer, ROWS);
}

#[test]
fn rows_are_reached_through_three_tall_areas() {
    for row in ["Row 0", "Row 9", "Row 25", "Row 49"] {
        let (report, app) = run(&click_row(three_areas_each_taller_than_the_one_around, row));
        assert!(report.passed(), "{row}: {:?}", report.failures());
        assert_eq!(clicked(&app), [row]);
    }
}

fn scrolling_sideways(width: f32) -> impl Bundle {
    (
        Node {
            width: px(width),
            height: px(100),
            flex_shrink: 0.0,
            overflow: Overflow::scroll_x(),
            ..Node::default()
        },
        ScrollPosition::default(),
    )
}

fn a_wide_strip_in_a_page(world: &mut World) {
    root(world);
    let page = world.spawn((ScrollArea, scrolling_sideways(200.0))).id();
    world.spawn((
        Node {
            width: px(100),
            flex_shrink: 0.0,
            ..Node::default()
        },
        ChildOf(page),
    ));
    let strip = world
        .spawn((ScrollArea, scrolling_sideways(600.0), ChildOf(page)))
        .id();
    for item in 0..ROWS {
        world.spawn((
            Button,
            Node {
                width: px(ROW_HEIGHT),
                flex_shrink: 0.0,
                overflow: Overflow::clip(),
                ..Node::default()
            },
            ChildOf(strip),
            children![Text::new(format!("{item}"))],
        ));
    }
}

#[test]
fn items_of_a_strip_wider_than_the_page_around_it_are_scrolled_to() {
    for item in ["0", "8", "12", "30", "49"] {
        let scenario = Scenario::new("sideways")
            .setup(a_wide_strip_in_a_page)
            .step(Step::scroll_into_view(Target::text(item)).with_timeout(SHORT_TIMEOUT));
        let (report, _) = run(&scenario);
        assert!(report.passed(), "{item}: {:?}", report.failures());
    }
}

fn set_offset<Area: Component>(world: &mut World, y: f32) {
    let mut query = world.query_filtered::<&mut ScrollPosition, With<Area>>();
    query.single_mut(world).expect("the area").y = y;
}

fn force_scroll_and_click(setup: fn(&mut World), row: &str) -> Scenario {
    Scenario::new("forced").setup(setup).steps([
        Step::scroll_into_view(Target::text(row)).forced(),
        Step::move_to(Target::text(row)),
        Step::click(),
        Step::wait(2),
    ])
}

#[test]
fn a_forced_scroll_starts_from_what_shows_not_from_past_an_end() {
    let cases: [(fn(&mut World), &str, f32); 2] = [
        (
            |world| {
                a_list(world);
                set_offset::<List>(world, 9999.0);
            },
            "Row 3",
            90.0,
        ),
        (
            |world| {
                a_list(world);
                set_offset::<List>(world, -9999.0);
            },
            "Row 40",
            1030.0,
        ),
    ];
    for (setup, row, expected) in cases {
        let (report, mut app) = run(&force_scroll_and_click(setup, row));
        assert!(report.passed(), "{row}: {:?}", report.failures());
        assert_eq!(clicked(&app), [row]);
        assert!((offset::<List>(&mut app) - expected).abs() < 0.5, "{row}");
    }
}

#[test]
fn a_forced_scroll_past_the_end_of_both_areas_reaches_the_row() {
    let setup = |world: &mut World| {
        a_list_in_a_page(world);
        set_offset::<List>(world, 9999.0);
        set_offset::<Page>(world, 9999.0);
    };
    let (report, app) = run(&force_scroll_and_click(setup, "Row 3"));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicked(&app), ["Row 3"]);
}

/// The border and the scrollbar gutter both move the far end of the list.
fn a_bordered_list_with_a_gutter(world: &mut World) {
    a_list(world);
    let mut query = world.query_filtered::<&mut Node, With<List>>();
    let mut node = query.single_mut(world).expect("the list");
    node.border = px(10).all();
    node.scrollbar_width = 20.0;
    node.overflow = Overflow::scroll();
}

fn a_bordered_list_with_a_gutter_past_its_end(world: &mut World) {
    a_bordered_list_with_a_gutter(world);
    set_offset::<List>(world, 9999.0);
}

fn a_bordered_list_that_clips_at_its_border_box(world: &mut World) {
    a_bordered_list_with_a_gutter_past_its_end(world);
    let mut query = world.query_filtered::<&mut Node, With<List>>();
    let mut node = query.single_mut(world).expect("the list");
    node.overflow_clip_margin = OverflowClipMargin::border_box();
}

/// A clip at the content box hides what scrolls into the padding too.
fn a_list_that_clips_its_padding(world: &mut World) {
    a_list(world);
    let mut query = world.query_filtered::<&mut Node, With<List>>();
    let mut node = query.single_mut(world).expect("the list");
    node.padding = px(20).all();
    node.overflow_clip_margin = OverflowClipMargin::content_box();
}

#[test]
fn rows_at_both_ends_of_a_bordered_list_are_shown_clear_of_its_border_and_gutter() {
    // The view starts 10 px down and ends 30 px above the bottom of the 200 px list.
    let cases: [(fn(&mut World), &str, f32); 4] = [
        (a_bordered_list_with_a_gutter, "Row 49", 1340.0),
        (a_bordered_list_with_a_gutter_past_its_end, "Row 3", 90.0),
        (a_bordered_list_with_a_gutter, "Row 20", 470.0),
        (a_bordered_list_that_clips_at_its_border_box, "Row 3", 90.0),
    ];
    for (setup, row, expected) in cases {
        let (report, mut app) = run(&click_row(setup, row));
        assert!(report.passed(), "{row}: {:?}", report.failures());
        assert_eq!(clicked(&app), [row]);
        let offset = offset::<List>(&mut app);
        assert!((offset - expected).abs() < 0.5, "{row}: {offset}");
    }
}

/// Stands in for the horizontal scrollbar, over the bottom gutter.
fn a_bordered_list_with_a_scrollbar_over_its_gutter(world: &mut World) {
    a_bordered_list_with_a_gutter(world);
    world.spawn(Node {
        position_type: PositionType::Absolute,
        top: px(170),
        width: px(200),
        height: px(20),
        ..Node::default()
    });
}

#[test]
fn a_row_under_a_scrollbar_in_the_gutter_is_scrolled_out_of_it() {
    // Row 5 runs from 160 to 190 px down, so its middle is in the gutter but not clipped.
    let (report, mut app) = run(&click_row(
        a_bordered_list_with_a_scrollbar_over_its_gutter,
        "Row 5",
    ));
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicked(&app), ["Row 5"]);
    let offset = offset::<List>(&mut app);
    assert!((offset - 20.0).abs() < 0.5, "{offset}");
}

#[test]
fn a_row_in_the_gutter_of_a_list_that_keeps_moving_is_not_passed() {
    let scenario = Scenario::new("moving")
        .setup(a_bordered_list_with_a_gutter)
        .step(Step::scroll_into_view(Target::text("Row 5")).with_timeout(SHORT_TIMEOUT));
    let mut app = scenario.headless_app();
    app.add_systems(Update, sway);
    let report = scenario.run_in(&mut app);
    assert_eq!(
        failure(&report, 0),
        "Row 5 is not stable: it moved or changed size during the last frame \
         (still after 5 frames)"
    );
}

/// A button placed in the gutter beside the rows, which no scroll of this list moves out.
fn a_button_in_the_side_gutter(world: &mut World) {
    a_list(world);
    let mut query = world.query_filtered::<(Entity, &mut Node), With<List>>();
    let (list, mut node) = query.single_mut(world).expect("the list");
    node.scrollbar_width = 20.0;
    world.spawn((
        Button,
        Node {
            position_type: PositionType::Absolute,
            left: px(180),
            width: px(20),
            height: px(ROW_HEIGHT),
            ..Node::default()
        },
        ChildOf(list),
        children![Text::new("Aside")],
    ));
}

#[test]
fn a_widget_that_no_scroll_takes_out_of_the_gutter_stays_there() {
    let scenario = Scenario::new("aside")
        .setup(a_button_in_the_side_gutter)
        .step(Step::scroll_into_view(Target::text("Aside")).with_timeout(SHORT_TIMEOUT));
    let (report, mut app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    assert!(offset::<List>(&mut app).abs() < f32::EPSILON);
}

/// Placed over the bottom gutter of the bordered list.
fn in_the_bottom_gutter() -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(0),
        top: px(162),
        width: px(100),
        height: px(20),
        ..Node::default()
    }
}

fn the_list(world: &mut World) -> Entity {
    let mut query = world.query_filtered::<Entity, With<List>>();
    query.single(world).expect("the list")
}

fn a_pinned_button_in_the_gutter(world: &mut World) {
    a_bordered_list_with_a_gutter(world);
    let list = the_list(world);
    world.spawn((
        Button,
        IgnoreScroll(BVec2::TRUE),
        in_the_bottom_gutter(),
        ChildOf(list),
        children![Text::new("Pinned")],
    ));
}

fn a_button_in_a_pinned_footer_in_the_gutter(world: &mut World) {
    a_bordered_list_with_a_gutter(world);
    let list = the_list(world);
    world.spawn((
        IgnoreScroll(BVec2::TRUE),
        in_the_bottom_gutter(),
        ChildOf(list),
        children![(
            Button,
            Node {
                width: px(100),
                ..Node::default()
            },
            children![Text::new("Pinned")],
        )],
    ));
}

fn a_fixed_button_in_the_gutter(world: &mut World) {
    a_bordered_list_with_a_gutter(world);
    let list = the_list(world);
    world.spawn((
        Button,
        FixedNode,
        in_the_bottom_gutter(),
        ChildOf(list),
        children![Text::new("Pinned")],
    ));
}

#[test]
fn a_widget_that_stays_put_while_the_list_scrolls_leaves_the_list_where_it_is() {
    let setups: [fn(&mut World); 3] = [
        a_pinned_button_in_the_gutter,
        a_button_in_a_pinned_footer_in_the_gutter,
        a_fixed_button_in_the_gutter,
    ];
    for (case, setup) in setups.into_iter().enumerate() {
        let scenario = Scenario::new("pinned").setup(setup).steps([
            Step::scroll_into_view(Target::text("Pinned")).with_timeout(SHORT_TIMEOUT),
            Step::move_to(Target::text("Pinned")),
        ]);
        let (report, mut app) = run(&scenario);
        assert!(report.passed(), "{case}: {:?}", report.failures());
        assert!(offset::<List>(&mut app).abs() < f32::EPSILON, "{case}");
    }
}

#[test]
fn a_row_that_ignores_only_the_sideways_scroll_is_still_scrolled_out_of_the_gutter() {
    let setup = |world: &mut World| {
        a_bordered_list_with_a_gutter(world);
        let list = the_list(world);
        let row = world.get::<Children>(list).expect("rows")[5];
        world
            .entity_mut(row)
            .insert(IgnoreScroll(BVec2::new(true, false)));
    };
    let scenario = Scenario::new("sideways")
        .setup(setup)
        .step(Step::scroll_into_view(Target::text("Row 5")).with_timeout(SHORT_TIMEOUT));
    let (report, mut app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    let offset = offset::<List>(&mut app);
    assert!((offset - 20.0).abs() < 0.5, "{offset}");
}

#[test]
fn every_row_of_a_list_that_clips_its_padding_is_reached() {
    for row in ["Row 0", "Row 9", "Row 30", "Row 49"] {
        let (report, app) = run(&click_row(a_list_that_clips_its_padding, row));
        assert!(report.passed(), "{row}: {:?}", report.failures());
        assert_eq!(clicked(&app), [row]);
    }
}

#[test]
fn a_row_above_what_shows_is_scrolled_to_clear_of_the_clipped_padding() {
    let setup = |world: &mut World| {
        a_list_that_clips_its_padding(world);
        set_offset::<List>(world, 9999.0);
    };
    let scenario = Scenario::new("upward").setup(setup).steps([
        Step::scroll_into_view(Target::text("Row 3")),
        Step::move_to(Target::text("Row 3")),
        Step::click(),
        Step::wait(2),
    ]);
    let (report, mut app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicked(&app), ["Row 3"]);
    let offset = offset::<List>(&mut app);
    assert!((offset - 90.0).abs() < 0.5, "{offset}");
}

#[test]
fn a_forced_scroll_finds_the_end_past_a_border_and_a_gutter() {
    let (report, mut app) = run(&force_scroll_and_click(
        a_bordered_list_with_a_gutter_past_its_end,
        "Row 3",
    ));
    assert!(report.passed(), "{:?}", report.failures());
    let offset = offset::<List>(&mut app);
    assert!((offset - 90.0).abs() < 0.5, "{offset}");
}

#[test]
fn a_forced_scroll_keeps_the_position_of_a_list_that_is_not_displayed() {
    let scenario = Scenario::new("hidden")
        .setup(|world: &mut World| {
            a_list(world);
            set_offset::<List>(world, 600.0);
            let mut query = world.query_filtered::<&mut Node, With<List>>();
            query.single_mut(world).expect("the list").display = Display::None;
        })
        .step(Step::scroll_into_view(Target::text("Row 3")).forced());
    let (report, mut app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    assert!((offset::<List>(&mut app) - 600.0).abs() < 0.5);
}

#[test]
fn a_forced_scroll_to_a_widget_that_is_not_displayed_scrolls_nothing_around_it() {
    let scenario = Scenario::new("hidden in a page")
        .setup(|world: &mut World| {
            a_list_in_a_page(world);
            set_offset::<Page>(world, 300.0);
            let mut query = world.query_filtered::<&mut Node, With<List>>();
            query.single_mut(world).expect("the list").display = Display::None;
        })
        .step(Step::scroll_into_view(Target::text("Row 3")).forced());
    let (report, mut app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    assert!((offset::<Page>(&mut app) - 300.0).abs() < 0.5);
}

fn show_list(mut list: Single<&mut Node, With<List>>) {
    list.display = Display::Flex;
}

fn hide_list(mut list: Single<&mut Node, With<List>>) {
    list.display = Display::None;
}

fn hidden(setup: fn(&mut World)) -> impl Fn(&mut World) {
    move |world: &mut World| {
        setup(world);
        let mut query = world.query_filtered::<&mut Node, With<List>>();
        query.single_mut(world).expect("the list").display = Display::None;
    }
}

/// The player sees the list as displayed, but the layout does not show it.
fn force_scroll_a_list_shown_just_now(setup: fn(&mut World)) -> App {
    let scenario = Scenario::new("shown just now")
        .setup(hidden(setup))
        .step(Step::scroll_into_view(Target::text("Row 3")).forced());
    let mut app = scenario.headless_app();
    // Shown before the player plays and hidden again before layout.
    app.add_systems(First, show_list)
        .add_systems(Update, hide_list);
    let report = scenario.run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    app
}

#[test]
fn a_forced_scroll_keeps_the_position_of_a_list_that_is_not_laid_out_yet() {
    let mut app = force_scroll_a_list_shown_just_now(|world| {
        a_list(world);
        set_offset::<List>(world, 600.0);
    });
    assert!((offset::<List>(&mut app) - 600.0).abs() < 0.5);
}

fn a_bordered_list_of_long_rows(world: &mut World, height: f32) {
    a_bordered_list_with_a_gutter(world);
    let mut rows = world.query_filtered::<&mut Node, With<Button>>();
    for mut row in rows.iter_mut(world) {
        row.height = px(height);
    }
}

#[test]
fn a_forced_scroll_to_a_row_longer_than_the_view_shows_its_start_or_stays() {
    // The view is 160 px tall and starts 10 px down; row N starts at 10 + N * height.
    let cases = [
        // Fills the view from its start.
        (180.0, 0.0, "Row 0", 0.0),
        // Covers the view from further on.
        (180.0, 185.0, "Row 1", 185.0),
        // Longer than the whole list too.
        (500.0, 100.0, "Row 0", 100.0),
        (500.0, 600.0, "Row 1", 600.0),
        // Covers the view, but with its middle out of it.
        (500.0, 500.0, "Row 1", 670.0),
        // Twice the view: from its start, the middle is on the far edge.
        (320.0, 0.0, "Row 1", 400.0),
        // Starts further down, or ends further up.
        (180.0, 0.0, "Row 1", 180.0),
        (180.0, 9999.0, "Row 1", 180.0),
        // More than twice the view: the start would leave the middle out.
        (500.0, 0.0, "Row 1", 670.0),
        (500.0, 9999.0, "Row 1", 670.0),
    ];
    for (height, from, row, expected) in cases {
        let scenario = Scenario::new("long")
            .setup(move |world: &mut World| {
                a_bordered_list_of_long_rows(world, height);
                set_offset::<List>(world, from);
            })
            .steps([
                Step::scroll_into_view(Target::text(row)).forced(),
                Step::wait(2),
                Step::scroll_into_view(Target::text(row)).forced(),
                Step::wait(2),
            ]);
        let (report, mut app) = run(&scenario);
        assert!(report.passed(), "{:?}", report.failures());
        let offset = offset::<List>(&mut app);
        assert!(
            (offset - expected).abs() < 0.5,
            "{height} {from} {row}: {offset}"
        );
    }
}

#[test]
fn a_row_more_than_twice_as_long_as_the_view_is_scrolled_to_its_middle_and_clicked() {
    let scenario = Scenario::new("very long")
        .setup(|world: &mut World| a_bordered_list_of_long_rows(world, 500.0))
        .steps([
            Step::scroll_into_view(Target::text("Row 1")).with_timeout(SHORT_TIMEOUT),
            Step::move_to(Target::text("Row 1")),
            Step::click(),
        ]);
    let (report, mut app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(clicked(&app), ["Row 1"]);
    let offset = offset::<List>(&mut app);
    assert!((offset - 670.0).abs() < 0.5, "{offset}");
}

/// A bordered page whose view is shorter than the rows of the list in it.
fn long_rows_in_a_bordered_page(world: &mut World) {
    root(world);
    let page = world.spawn((Page, ScrollArea, scrolling(200.0))).id();
    let mut node = world.get_mut::<Node>(page).expect("the page");
    node.border = px(10).all();
    node.scrollbar_width = 20.0;
    node.overflow = Overflow::scroll();
    let list = world
        .spawn((List, ScrollArea, scrolling(180.0), ChildOf(page)))
        .id();
    spawn_rows(world, list, 3);
    let mut rows = world.query_filtered::<&mut Node, With<Button>>();
    for mut row in rows.iter_mut(world) {
        row.height = px(180);
    }
    // Lets the page scroll.
    world.spawn((
        Node {
            height: px(300),
            flex_shrink: 0.0,
            ..Node::default()
        },
        ChildOf(page),
    ));
}

#[test]
fn an_outer_area_leaves_a_row_that_fills_its_view_from_the_start() {
    let scenario = Scenario::new("long in a page")
        .setup(long_rows_in_a_bordered_page)
        .step(Step::scroll_into_view(Target::text("Row 0")).forced());
    let (report, mut app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    let offset = offset::<Page>(&mut app);
    assert!(offset.abs() < 0.5, "{offset}");
}

/// A 100 px page holding a spacer, a 200 px list of one long row and another spacer.
fn a_long_row_in_a_list_in_a_short_page(world: &mut World, above: f32, height: f32) {
    root(world);
    let page = world.spawn((Page, ScrollArea, scrolling(100.0))).id();
    let spacer = |height| {
        (
            Node {
                height: px(height),
                flex_shrink: 0.0,
                ..Node::default()
            },
            ChildOf(page),
        )
    };
    world.spawn(spacer(above));
    let list = world
        .spawn((List, ScrollArea, scrolling(200.0), ChildOf(page)))
        .id();
    spawn_rows(world, list, 1);
    world.spawn(spacer(600.0));
    let mut rows = world.query_filtered::<&mut Node, With<Button>>();
    for mut row in rows.iter_mut(world) {
        row.height = px(height);
    }
}

#[test]
fn an_outer_area_counts_only_what_the_list_inside_shows_of_a_long_row() {
    // Spacer above, row height, list offset, page offset, where the page ends up.
    let cases = [
        // The row's rect covers the page's view, but the list above it clips all of that.
        (0.0, 300.0, 0.0, 200.0, 100.0),
        // Scrolled within the list, the row shows from the list's top, not from its own start.
        (150.0, 500.0, 230.0, 500.0, 150.0),
        // What the list shows covers the page's view, with the row's middle in it.
        (150.0, 500.0, 100.0, 220.0, 220.0),
        // What the list shows is more than twice the page's view, so its start leaves the
        // middle out.
        (150.0, 500.0, 100.0, 500.0, 250.0),
    ];
    for (above, height, list, page, expected) in cases {
        let scenario = Scenario::new("long in a list in a page")
            .setup(move |world: &mut World| {
                a_long_row_in_a_list_in_a_short_page(world, above, height);
                set_offset::<List>(world, list);
                set_offset::<Page>(world, page);
            })
            .step(Step::scroll_into_view(Target::text("Row 0")).forced());
        let (report, mut app) = run(&scenario);
        assert!(report.passed(), "{:?}", report.failures());
        let (inner, outer) = (offset::<List>(&mut app), offset::<Page>(&mut app));
        assert!((inner - list).abs() < 0.5, "{above} {page}: list {inner}");
        assert!((outer - expected).abs() < 0.5, "{above} {page}: {outer}");
    }
}

#[test]
fn an_outer_area_goes_by_where_the_middle_lands_after_the_list_inside_scrolls() {
    let scenario = Scenario::new("long in a list in a page")
        .setup(|world: &mut World| a_long_row_in_a_list_in_a_short_page(world, 150.0, 500.0))
        .step(Step::scroll_into_view(Target::text("Row 0")).forced());
    let (report, mut app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    let (inner, outer) = (offset::<List>(&mut app), offset::<Page>(&mut app));
    assert!((inner - 150.0).abs() < 0.5, "list {inner}");
    assert!((outer - 200.0).abs() < 0.5, "{outer}");
}

#[test]
fn an_outer_area_does_not_center_a_middle_that_the_list_inside_clips_away() {
    let scenario = Scenario::new("clipped in a page")
        .setup(|world: &mut World| {
            a_long_row_in_a_list_in_a_short_page(world, 150.0, 500.0);
            let list = the_list(world);
            let mut node = world.get_mut::<Node>(list).expect("the list");
            node.overflow.y = OverflowAxis::Clip;
        })
        .step(Step::scroll_into_view(Target::text("Row 0")).forced());
    let (report, mut app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    let offset = offset::<Page>(&mut app);
    assert!((offset - 150.0).abs() < 0.5, "{offset}");
}

/// A bordered list with a pinned button that reaches into its bottom gutter, in a short page.
fn a_pinned_button_reaching_into_a_gutter_in_a_short_page(world: &mut World) {
    root(world);
    let page = world.spawn((Page, ScrollArea, scrolling(100.0))).id();
    let list = world
        .spawn((List, ScrollArea, scrolling(200.0), ChildOf(page)))
        .id();
    let mut node = world.get_mut::<Node>(list).expect("the list");
    node.border = px(10).all();
    node.scrollbar_width = 20.0;
    node.overflow = Overflow::scroll();
    let mut button = in_the_bottom_gutter();
    button.top = px(150);
    world.spawn((
        Button,
        IgnoreScroll(BVec2::TRUE),
        button,
        ChildOf(list),
        children![Text::new("Pinned")],
    ));
}

#[test]
fn an_outer_area_shows_all_of_a_pinned_widget_that_reaches_into_a_gutter() {
    let scenario = Scenario::new("pinned in a page")
        .setup(a_pinned_button_reaching_into_a_gutter_in_a_short_page)
        .step(Step::scroll_into_view(Target::text("Pinned")).with_timeout(SHORT_TIMEOUT));
    let (report, mut app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    let offset = offset::<Page>(&mut app);
    assert!((offset - 80.0).abs() < 0.5, "{offset}");
}

#[test]
fn a_forced_scroll_to_a_widget_that_is_not_laid_out_yet_scrolls_nothing_around_it() {
    let mut app = force_scroll_a_list_shown_just_now(|world| {
        a_list_in_a_page(world);
        set_offset::<Page>(world, 300.0);
    });
    assert!((offset::<Page>(&mut app) - 300.0).abs() < 0.5);
}

#[test]
fn a_forced_scroll_goes_by_the_layout_where_it_still_shows_a_hidden_widget() {
    let scenario = Scenario::new("hidden just now")
        .setup(a_list_in_a_page)
        .step(Step::scroll_into_view(Target::text("Row 3")).forced());
    let mut app = scenario.headless_app();
    // Hidden before the player plays and shown again before layout.
    app.add_systems(First, hide_list)
        .add_systems(Update, show_list);
    let report = scenario.run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    let offset = offset::<Page>(&mut app);
    assert!((offset - 400.0).abs() < 0.5, "{offset}");
}

#[test]
fn a_forced_scroll_to_a_widget_hidden_after_it_was_laid_out_scrolls_nothing() {
    let setup = |world: &mut World| {
        a_list_in_a_page(world);
        set_offset::<Page>(world, 300.0);
        let beside = Node {
            position_type: PositionType::Absolute,
            left: px(300),
            ..Node::default()
        };
        world
            .spawn((Button, beside, children![Text::new("Hide")]))
            .observe(|_: On<Activate>, mut list: Single<&mut Node, With<List>>| {
                list.display = Display::None;
            });
    };
    let scenario = Scenario::new("hidden by a click").setup(setup).steps([
        Step::move_to(Target::text("Hide")),
        Step::click(),
        Step::wait(2),
        Step::scroll_into_view(Target::text("Row 3")).forced(),
    ]);
    let (report, mut app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    let offset = offset::<Page>(&mut app);
    assert!((offset - 300.0).abs() < 0.5, "{offset}");
}

/// A button without height at the end of the list.
fn a_list_with_an_end_marker(world: &mut World) {
    a_list(world);
    let list = the_list(world);
    world.spawn((
        Name::new("End"),
        Node {
            width: px(100),
            height: px(0),
            flex_shrink: 0.0,
            ..Node::default()
        },
        ChildOf(list),
    ));
}

#[test]
fn a_forced_scroll_still_reaches_a_laid_out_widget_without_height() {
    let scenario = Scenario::new("end marker")
        .setup(a_list_with_an_end_marker)
        .step(Step::scroll_into_view(Target::name("End")).forced());
    let (report, mut app) = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    let offset = offset::<List>(&mut app);
    assert!((offset - 1300.0).abs() < 0.5, "{offset}");
}
