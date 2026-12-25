#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

use bevy::{
    camera::NormalizedRenderTarget,
    input::{
        ButtonInput,
        keyboard::{Key, KeyCode, KeyboardFocusLost, KeyboardInput},
        mouse::{MouseButton, MouseScrollUnit},
    },
    picking::{
        hover::{HoverMap, PointerCaptureMap},
        pointer::{Location, PointerAction, PointerId, PointerInput, PointerLocation},
    },
    prelude::*,
    ui::{Pressed, ScrollPosition, px},
    ui_widgets::{Activate, Button, ScrollArea},
    window::{PrimaryWindow, WindowRef},
};
use bevy_stagecraft::{HeadlessPlugins, SyntheticInput, SyntheticInputSystems};

#[derive(Resource, Default)]
struct Activations(u32);

const BUTTON_CENTER: Vec2 = Vec2::new(150.0, 50.0);
const SCROLL_CENTER: Vec2 = Vec2::new(150.0, 300.0);

fn ui_app() -> App {
    let mut app = App::new();
    app.add_plugins(HeadlessPlugins::default())
        .init_resource::<Activations>();
    app.finish();
    app.cleanup();

    app.world_mut().spawn(Camera2d);
    app.world_mut().spawn((
        Button,
        Node {
            position_type: PositionType::Absolute,
            left: px(100),
            top: px(25),
            width: px(100),
            height: px(50),
            ..Node::default()
        },
        BackgroundColor(Color::WHITE),
    ));
    app.world_mut()
        .add_observer(|_: On<Activate>, mut count: ResMut<Activations>| count.0 += 1);

    let area = app
        .world_mut()
        .spawn((
            ScrollArea,
            Node {
                position_type: PositionType::Absolute,
                left: px(100),
                top: px(200),
                width: px(100),
                height: px(200),
                overflow: Overflow::scroll_y(),
                ..Node::default()
            },
        ))
        .id();
    app.world_mut().spawn((
        Node {
            width: px(100),
            height: px(1000),
            ..Node::default()
        },
        ChildOf(area),
    ));

    // One frame to lay out the UI, one more for picking to see it.
    app.update();
    app.update();
    app
}

fn settle(app: &mut App) {
    for _ in 0..3 {
        app.update();
    }
}

#[test]
fn a_synthetic_click_on_a_button_fires_activate() {
    let mut app = ui_app();
    {
        let mut input = app.world_mut().resource_mut::<SyntheticInput>();
        input.move_cursor(BUTTON_CENTER);
    }
    settle(&mut app);
    {
        let mut input = app.world_mut().resource_mut::<SyntheticInput>();
        input.press_button(MouseButton::Left);
    }
    settle(&mut app);
    {
        let mut input = app.world_mut().resource_mut::<SyntheticInput>();
        input.release_button(MouseButton::Left);
    }
    settle(&mut app);
    assert_eq!(
        app.world().resource::<Activations>().0,
        1,
        "the button should have been activated exactly once"
    );
}

#[test]
fn a_synthetic_click_beside_the_button_does_nothing() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(Vec2::new(600.0, 600.0));
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .release_button(MouseButton::Left);
    settle(&mut app);
    assert_eq!(app.world().resource::<Activations>().0, 0);
}

#[derive(Resource, Default)]
struct PointerPositions(Vec<Vec2>);

#[test]
fn a_press_and_a_scroll_after_forgetting_the_cursor_are_at_the_origin() {
    let mut app = ui_app();
    app.init_resource::<PointerPositions>().add_systems(
        Update,
        |mut inputs: MessageReader<PointerInput>, mut positions: ResMut<PointerPositions>| {
            positions
                .0
                .extend(inputs.read().map(|input| input.location.position));
        },
    );
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut().resource_mut::<PointerPositions>().0.clear();
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.forget_cursor();
    input.press_button(MouseButton::Left);
    input.scroll(MouseScrollUnit::Pixel, 0.0, -40.0);
    settle(&mut app);
    assert_eq!(
        app.world().resource::<PointerPositions>().0,
        [Vec2::ZERO, Vec2::ZERO]
    );
}

#[test]
fn a_click_after_forgetting_the_cursor_misses_what_was_under_it() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .forget_cursor();
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .release_button(MouseButton::Left);
    settle(&mut app);
    assert_eq!(app.world().resource::<Activations>().0, 0);
}

#[derive(Resource, Default)]
struct Departures {
    out: u32,
    leave: u32,
    drag_leave: u32,
}

/// `Out` and `DragLeave` bubble, so count each only where it was sent.
fn count_departures(app: &mut App) {
    app.init_resource::<Departures>();
    app.world_mut()
        .add_observer(|event: On<PointerOut>, mut seen: ResMut<Departures>| {
            seen.out += u32::from(event.entity == event.original_event_target());
        });
    app.world_mut()
        .add_observer(|_: On<PointerLeave>, mut seen: ResMut<Departures>| seen.leave += 1);
    app.world_mut().add_observer(
        |event: On<PointerDragLeave>, mut seen: ResMut<Departures>| {
            seen.drag_leave += u32::from(event.entity == event.original_event_target());
        },
    );
}

fn mouse_location(app: &mut App) -> Option<Vec2> {
    let mut query = app.world_mut().query::<(&PointerId, &PointerLocation)>();
    query
        .iter(app.world())
        .find(|(id, _)| **id == PointerId::Mouse)
        .and_then(|(_, pointer)| pointer.location())
        .map(|location| location.position)
}

fn button(app: &mut App) -> Entity {
    let mut query = app.world_mut().query_filtered::<Entity, With<Button>>();
    query.iter(app.world()).next().expect("there is a button")
}

#[test]
fn forgetting_the_cursor_sends_out_and_leave_to_what_it_hovered() {
    let mut app = ui_app();
    count_departures(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .forget_cursor();
    settle(&mut app);
    let seen = app.world().resource::<Departures>();
    assert_eq!((seen.out, seen.leave), (1, 1));
    assert_eq!(mouse_location(&mut app), None);
}

fn window_cursor(app: &mut App) -> Option<Vec2> {
    let mut query = app
        .world_mut()
        .query_filtered::<&Window, With<PrimaryWindow>>();
    let window = query.iter(app.world()).next();
    window.expect("there is a primary window").cursor_position()
}

#[test]
fn forgetting_the_cursor_clears_the_windows_cursor_position() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    assert_eq!(window_cursor(&mut app), Some(BUTTON_CENTER));
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .forget_cursor();
    app.update();
    assert_eq!(window_cursor(&mut app), None);
}

#[test]
fn forgetting_the_cursor_during_a_drag_sends_drag_leave() {
    let mut app = ui_app();
    count_departures(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(SCROLL_CENTER);
    settle(&mut app);
    app.world_mut().resource_mut::<Departures>().drag_leave = 0;
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .forget_cursor();
    settle(&mut app);
    assert_eq!(app.world().resource::<Departures>().drag_leave, 1);
}

#[test]
fn forgetting_the_cursor_ends_a_capture() {
    let mut app = ui_app();
    count_departures(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    let captured = button(&mut app);
    let hit = app.world().resource::<HoverMap>()[&PointerId::Mouse][&captured].clone();
    app.world_mut()
        .resource_mut::<PointerCaptureMap>()
        .capture(PointerId::Mouse, captured, hit);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .forget_cursor();
    settle(&mut app);
    assert_eq!(app.world().resource::<Departures>().out, 1);
}

#[derive(Resource, Default)]
struct Cancels(u32);

fn count_cancels(app: &mut App) -> Entity {
    app.init_resource::<Cancels>();
    let button = button(app);
    app.world_mut()
        .entity_mut(button)
        .observe(|_: On<PointerCancel>, mut cancels: ResMut<Cancels>| cancels.0 += 1);
    button
}

#[test]
fn releasing_a_button_after_forgetting_the_cursor_cancels_the_press() {
    let mut app = ui_app();
    let pressed = count_cancels(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .forget_cursor();
    app.update();
    assert!(app.world().get::<Pressed>(pressed).is_some());
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .release_button(MouseButton::Left);
    app.update();
    assert!(app.world().get::<Pressed>(pressed).is_none());
    assert_eq!(app.world().resource::<Cancels>().0, 1);
    assert_eq!(app.world().resource::<Activations>().0, 0);
}

#[derive(Resource, Default)]
struct DragEnds(u32);

#[test]
fn releasing_a_dragged_button_after_forgetting_the_cursor_ends_the_drag_without_a_cancel() {
    let mut app = ui_app();
    let pressed = count_cancels(&mut app);
    app.init_resource::<DragEnds>();
    app.world_mut()
        .entity_mut(pressed)
        .observe(|_: On<PointerDragEnd>, mut ends: ResMut<DragEnds>| ends.0 += 1);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(SCROLL_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .forget_cursor();
    app.update();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .release_button(MouseButton::Left);
    app.update();
    assert_eq!(app.world().resource::<DragEnds>().0, 1);
    assert_eq!(app.world().resource::<Cancels>().0, 0);
}

#[derive(Resource, Default)]
struct Releases(u32);

#[test]
fn a_release_queued_right_after_forgetting_the_cursor_cancels_the_press() {
    let mut app = ui_app();
    app.init_resource::<Cancels>().init_resource::<Releases>();
    let pressed = button(&mut app);
    app.world_mut()
        .entity_mut(pressed)
        .observe(|_: On<PointerCancel>, mut cancels: ResMut<Cancels>| cancels.0 += 1)
        .observe(|_: On<PointerRelease>, mut releases: ResMut<Releases>| releases.0 += 1);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.forget_cursor();
    input.release_button(MouseButton::Left);
    settle(&mut app);
    assert!(app.world().get::<Pressed>(pressed).is_none());
    assert_eq!(app.world().resource::<Cancels>().0, 1);
    assert_eq!(app.world().resource::<Releases>().0, 0);
    assert_eq!(app.world().resource::<Activations>().0, 0);
    assert!(app.world().resource::<SyntheticInput>().is_empty());
}

#[test]
fn a_release_queued_after_a_move_that_was_forgotten_clicks_nothing() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(SCROLL_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.move_cursor(BUTTON_CENTER);
    input.forget_cursor();
    input.release_button(MouseButton::Left);
    app.init_resource::<Releases>()
        .world_mut()
        .add_observer(|_: On<PointerRelease>, mut releases: ResMut<Releases>| releases.0 += 1);
    settle(&mut app);
    assert_eq!(app.world().resource::<Releases>().0, 0);
    assert!(app.world().resource::<SyntheticInput>().is_empty());
}

fn place_mouse_pointer(app: &mut App, position: Vec2) {
    let mut windows = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>();
    let window = windows.iter(app.world()).next();
    let target = WindowRef::Primary
        .normalize(window)
        .map(NormalizedRenderTarget::Window)
        .expect("there is a primary window");
    app.world_mut().write_message(PointerInput::new(
        PointerId::Mouse,
        Location { target, position },
        PointerAction::Move { delta: position },
    ));
}

#[test]
fn a_release_queued_before_forgetting_a_cursor_it_did_not_move_still_clicks() {
    let mut app = ui_app();
    app.init_resource::<Cancels>();
    let pressed = button(&mut app);
    app.world_mut()
        .entity_mut(pressed)
        .observe(|_: On<PointerCancel>, mut cancels: ResMut<Cancels>| cancels.0 += 1);
    place_mouse_pointer(&mut app, BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    assert!(app.world().get::<Pressed>(pressed).is_some());
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.release_button(MouseButton::Left);
    input.forget_cursor();
    app.update();
    assert_eq!(app.world().resource::<Activations>().0, 1);
    settle(&mut app);
    assert_eq!(app.world().resource::<Cancels>().0, 0);
}

#[test]
fn a_release_queued_after_other_input_after_forgetting_the_cursor_clicks_nothing() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.forget_cursor();
    input.tap_key(KeyCode::KeyA);
    input.release_button(MouseButton::Left);
    input.forget_cursor();
    settle(&mut app);
    assert_eq!(app.world().resource::<Activations>().0, 0);
    assert!(app.world().resource::<SyntheticInput>().is_empty());
}

#[test]
fn a_release_queued_after_a_move_back_clicks_in_the_same_update() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.forget_cursor();
    input.move_cursor(BUTTON_CENTER);
    input.release_button(MouseButton::Left);
    app.update();
    assert_eq!(app.world().resource::<Activations>().0, 1);
}

#[test]
fn moving_back_after_forgetting_the_cursor_still_clicks_on_release() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .forget_cursor();
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .release_button(MouseButton::Left);
    settle(&mut app);
    assert_eq!(app.world().resource::<Activations>().0, 1);
}

#[test]
fn a_move_queued_right_after_forgetting_the_cursor_is_hovered() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(SCROLL_CENTER);
    settle(&mut app);
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.forget_cursor();
    input.move_cursor(BUTTON_CENTER);
    settle(&mut app);
    assert_eq!(window_cursor(&mut app), Some(BUTTON_CENTER));
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .click(MouseButton::Left);
    settle(&mut app);
    assert_eq!(app.world().resource::<Activations>().0, 1);
}

#[test]
fn a_click_queued_right_before_forgetting_the_cursor_reaches_what_is_there() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.click(MouseButton::Left);
    input.forget_cursor();
    input.click(MouseButton::Left);
    settle(&mut app);
    assert_eq!(app.world().resource::<Activations>().0, 1);
    assert_eq!(window_cursor(&mut app), None);
    assert_eq!(mouse_location(&mut app), None);
}

#[test]
fn a_release_queued_after_forgetting_a_cursor_with_input_before_it_clicks_nothing() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.tap_key(KeyCode::KeyA);
    input.forget_cursor();
    input.release_button(MouseButton::Left);
    settle(&mut app);
    assert_eq!(app.world().resource::<Activations>().0, 0);
    assert!(app.world().resource::<SyntheticInput>().is_empty());
}

#[test]
fn events_queued_before_forgetting_the_cursor_keep_its_position() {
    let mut app = ui_app();
    app.init_resource::<PointerPositions>().add_systems(
        Update,
        |mut inputs: MessageReader<PointerInput>, mut positions: ResMut<PointerPositions>| {
            positions
                .0
                .extend(inputs.read().map(|input| input.location.position));
        },
    );
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_button(MouseButton::Left);
    settle(&mut app);
    app.world_mut().resource_mut::<PointerPositions>().0.clear();
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.release_button(MouseButton::Left);
    input.forget_cursor();
    assert_eq!(input.cursor(), None);
    app.update();
    assert_eq!(window_cursor(&mut app), Some(BUTTON_CENTER));
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_key(KeyCode::KeyA);
    app.update();
    assert_eq!(window_cursor(&mut app), None);
    settle(&mut app);
    assert_eq!(
        app.world().resource::<PointerPositions>().0,
        [BUTTON_CENTER]
    );
    assert_eq!(app.world().resource::<SyntheticInput>().cursor(), None);
}

#[test]
fn a_move_queued_before_forgetting_the_cursor_is_forgotten_too() {
    let mut app = ui_app();
    count_departures(&mut app);
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.move_cursor(BUTTON_CENTER);
    input.forget_cursor();
    settle(&mut app);
    assert_eq!(app.world().resource::<SyntheticInput>().cursor(), None);
    let seen = app.world().resource::<Departures>();
    assert_eq!((seen.out, seen.leave), (1, 1));
    assert_eq!(mouse_location(&mut app), None);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .click(MouseButton::Left);
    settle(&mut app);
    assert_eq!(app.world().resource::<Activations>().0, 0);
}

#[test]
fn forgetting_the_cursor_still_happens_when_the_events_before_it_are_dropped() {
    let mut app = ui_app();
    count_departures(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    let mut windows = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>();
    let window = windows.single(app.world()).expect("one primary window");
    app.world_mut().entity_mut(window).remove::<PrimaryWindow>();
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.tap_key(KeyCode::KeyA);
    input.forget_cursor();
    settle(&mut app);
    let seen = app.world().resource::<Departures>();
    assert_eq!((seen.out, seen.leave), (1, 1));
    assert_eq!(mouse_location(&mut app), None);
}

#[derive(Resource, Default)]
struct SeenLocations {
    while_lent: Vec<Option<Vec2>>,
    taken_back: Vec<Option<Vec2>>,
}

#[test]
fn a_system_can_be_ordered_against_the_lending_of_a_forgotten_location() {
    let mut app = ui_app();
    app.init_resource::<SeenLocations>().add_systems(
        PreUpdate,
        (
            (|pointers: Query<(&PointerId, &PointerLocation)>, mut seen: ResMut<SeenLocations>| {
                seen.while_lent.push(mouse_position(&pointers));
            })
            .after(SyntheticInputSystems::LendForgottenLocation)
            .before(SyntheticInputSystems::TakeBackForgottenLocation),
            (|pointers: Query<(&PointerId, &PointerLocation)>, mut seen: ResMut<SeenLocations>| {
                seen.taken_back.push(mouse_position(&pointers));
            })
            .after(SyntheticInputSystems::TakeBackForgottenLocation),
        ),
    );
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(BUTTON_CENTER);
    settle(&mut app);
    *app.world_mut().resource_mut::<SeenLocations>() = SeenLocations::default();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .forget_cursor();
    app.update();
    let seen = app.world().resource::<SeenLocations>();
    assert_eq!(seen.while_lent, [Some(BUTTON_CENTER)]);
    assert_eq!(seen.taken_back, [None]);
}

fn mouse_position(pointers: &Query<(&PointerId, &PointerLocation)>) -> Option<Vec2> {
    pointers
        .iter()
        .find(|(id, _)| **id == PointerId::Mouse)
        .and_then(|(_, pointer)| pointer.location.as_ref())
        .map(|location| location.position)
}

#[derive(Resource, Default)]
struct TouchPointerCounts {
    before: Vec<usize>,
    after: Vec<usize>,
}

fn touch_pointers(pointers: &Query<&PointerId>) -> usize {
    pointers
        .iter()
        .filter(|id| id.get_touch_id().is_some())
        .count()
}

#[test]
fn a_system_can_be_ordered_against_the_despawning_of_ended_touch_pointers() {
    let mut app = ui_app();
    app.init_resource::<TouchPointerCounts>().add_systems(
        Last,
        (
            (|pointers: Query<&PointerId>, mut counts: ResMut<TouchPointerCounts>| {
                counts.before.push(touch_pointers(&pointers));
            })
            .before(SyntheticInputSystems::DespawnEndedTouchPointers),
            (|pointers: Query<&PointerId>, mut counts: ResMut<TouchPointerCounts>| {
                counts.after.push(touch_pointers(&pointers));
            })
            .after(SyntheticInputSystems::DespawnEndedTouchPointers),
        ),
    );
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .touch_down(0, BUTTON_CENTER);
    settle(&mut app);
    *app.world_mut().resource_mut::<TouchPointerCounts>() = TouchPointerCounts::default();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .touch_up(0, BUTTON_CENTER);
    app.update();
    let counts = app.world().resource::<TouchPointerCounts>();
    assert_eq!(counts.before, [1]);
    assert_eq!(counts.after, [0]);
}

#[test]
fn a_wheel_turn_over_a_scroll_area_scrolls_it() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(SCROLL_CENTER);
    settle(&mut app);
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .scroll(MouseScrollUnit::Pixel, 0.0, -40.0);
    settle(&mut app);
    let mut query = app.world_mut().query::<(&ScrollArea, &ScrollPosition)>();
    let (_, position) = query
        .iter(app.world())
        .next()
        .expect("the scroll area exists");
    assert!(
        (position.y - 40.0).abs() < f32::EPSILON,
        "scrolled to {} instead of 40",
        position.y
    );
}

#[test]
fn key_taps_show_up_in_button_input() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_key(KeyCode::KeyA);
    app.update();
    assert!(
        app.world()
            .resource::<ButtonInput<KeyCode>>()
            .just_pressed(KeyCode::KeyA),
        "A should be just pressed"
    );
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .release_key(KeyCode::KeyA);
    app.update();
    let keys = app.world().resource::<ButtonInput<KeyCode>>();
    assert!(keys.just_released(KeyCode::KeyA), "A should be released");
    assert!(!keys.pressed(KeyCode::KeyA), "A should no longer be held");
}

fn logical_keys_sent(app: &mut App) -> Vec<Key> {
    app.update();
    app.world_mut()
        .resource_mut::<Messages<KeyboardInput>>()
        .drain()
        .map(|input| {
            assert_eq!(input.text, None, "{input:?}");
            input.logical_key
        })
        .collect()
}

#[test]
fn keys_send_the_characters_of_a_us_keyboard_in_uppercase_while_shift_is_held() {
    let mut app = ui_app();
    let keys = [
        KeyCode::KeyA,
        KeyCode::Digit1,
        KeyCode::Slash,
        KeyCode::Space,
    ];
    let tap = |app: &mut App| {
        for key in keys {
            app.world_mut()
                .resource_mut::<SyntheticInput>()
                .tap_key(key);
        }
        logical_keys_sent(app)
    };
    let character = |text: &str| Key::Character(text.into());
    let plain = vec![character("a"), character("1"), character("/"), Key::Space];
    let shifted = vec![character("A"), character("!"), character("?"), Key::Space];
    let doubled = |keys: &[Key]| -> Vec<Key> {
        keys.iter()
            .flat_map(|key| [key.clone(), key.clone()])
            .collect()
    };
    assert_eq!(tap(&mut app), doubled(&plain));

    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_key(KeyCode::ShiftRight);
    assert_eq!(logical_keys_sent(&mut app), [Key::Shift]);
    assert_eq!(tap(&mut app), doubled(&shifted));

    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .release_key(KeyCode::ShiftRight);
    assert_eq!(logical_keys_sent(&mut app), [Key::Shift]);
    assert_eq!(tap(&mut app), doubled(&plain));
}

#[test]
fn numpad_keys_send_their_characters_whether_shift_is_held_or_not() {
    let mut app = ui_app();
    let keys = [
        (KeyCode::Numpad0, "0"),
        (KeyCode::Numpad1, "1"),
        (KeyCode::Numpad2, "2"),
        (KeyCode::Numpad3, "3"),
        (KeyCode::Numpad4, "4"),
        (KeyCode::Numpad5, "5"),
        (KeyCode::Numpad6, "6"),
        (KeyCode::Numpad7, "7"),
        (KeyCode::Numpad8, "8"),
        (KeyCode::Numpad9, "9"),
        (KeyCode::NumpadAdd, "+"),
        (KeyCode::NumpadSubtract, "-"),
        (KeyCode::NumpadMultiply, "*"),
        (KeyCode::NumpadStar, "*"),
        (KeyCode::NumpadDivide, "/"),
        (KeyCode::NumpadDecimal, "."),
        (KeyCode::NumpadComma, ","),
        (KeyCode::NumpadEqual, "="),
        (KeyCode::NumpadHash, "#"),
        (KeyCode::NumpadParenLeft, "("),
        (KeyCode::NumpadParenRight, ")"),
    ];
    let tap = |app: &mut App| {
        for (key, _) in keys {
            app.world_mut()
                .resource_mut::<SyntheticInput>()
                .tap_key(key);
        }
        logical_keys_sent(app)
    };
    let characters: Vec<Key> = keys
        .iter()
        .flat_map(|(_, text)| {
            let key = Key::Character((*text).into());
            [key.clone(), key]
        })
        .collect();
    assert_eq!(tap(&mut app), characters);

    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_key(KeyCode::ShiftLeft);
    assert_eq!(logical_keys_sent(&mut app), [Key::Shift]);
    assert_eq!(tap(&mut app), characters);
}

#[test]
fn numpad_backspace_sends_backspace() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .tap_key(KeyCode::NumpadBackspace);
    assert_eq!(
        logical_keys_sent(&mut app),
        [Key::Backspace, Key::Backspace]
    );
}

#[test]
fn keys_that_type_nothing_send_their_named_keys() {
    let mut app = ui_app();
    let keys = [
        (KeyCode::F1, Key::F1),
        (KeyCode::F2, Key::F2),
        (KeyCode::F3, Key::F3),
        (KeyCode::F4, Key::F4),
        (KeyCode::F5, Key::F5),
        (KeyCode::F6, Key::F6),
        (KeyCode::F7, Key::F7),
        (KeyCode::F8, Key::F8),
        (KeyCode::F9, Key::F9),
        (KeyCode::F10, Key::F10),
        (KeyCode::F11, Key::F11),
        (KeyCode::F12, Key::F12),
        (KeyCode::F13, Key::F13),
        (KeyCode::F14, Key::F14),
        (KeyCode::F15, Key::F15),
        (KeyCode::F16, Key::F16),
        (KeyCode::F17, Key::F17),
        (KeyCode::F18, Key::F18),
        (KeyCode::F19, Key::F19),
        (KeyCode::F20, Key::F20),
        (KeyCode::F21, Key::F21),
        (KeyCode::F22, Key::F22),
        (KeyCode::F23, Key::F23),
        (KeyCode::F24, Key::F24),
        (KeyCode::F25, Key::F25),
        (KeyCode::F26, Key::F26),
        (KeyCode::F27, Key::F27),
        (KeyCode::F28, Key::F28),
        (KeyCode::F29, Key::F29),
        (KeyCode::F30, Key::F30),
        (KeyCode::F31, Key::F31),
        (KeyCode::F32, Key::F32),
        (KeyCode::F33, Key::F33),
        (KeyCode::F34, Key::F34),
        (KeyCode::F35, Key::F35),
        (KeyCode::Insert, Key::Insert),
        (KeyCode::CapsLock, Key::CapsLock),
        (KeyCode::NumLock, Key::NumLock),
        (KeyCode::ScrollLock, Key::ScrollLock),
        (KeyCode::PrintScreen, Key::PrintScreen),
        (KeyCode::Pause, Key::Pause),
        (KeyCode::ContextMenu, Key::ContextMenu),
        (KeyCode::Help, Key::Help),
        (KeyCode::Fn, Key::Fn),
        (KeyCode::FnLock, Key::FnLock),
        (KeyCode::Meta, Key::Meta),
        (KeyCode::Hyper, Key::Hyper),
        (KeyCode::Again, Key::Again),
        (KeyCode::Copy, Key::Copy),
        (KeyCode::Cut, Key::Cut),
        (KeyCode::Find, Key::Find),
        (KeyCode::Open, Key::Open),
        (KeyCode::Paste, Key::Paste),
        (KeyCode::Props, Key::Props),
        (KeyCode::Select, Key::Select),
        (KeyCode::Undo, Key::Undo),
        (KeyCode::Convert, Key::Convert),
        (KeyCode::NonConvert, Key::NonConvert),
        (KeyCode::KanaMode, Key::KanaMode),
        (KeyCode::Hiragana, Key::Hiragana),
        (KeyCode::Katakana, Key::Katakana),
        (KeyCode::BrowserBack, Key::BrowserBack),
        (KeyCode::BrowserFavorites, Key::BrowserFavorites),
        (KeyCode::BrowserForward, Key::BrowserForward),
        (KeyCode::BrowserHome, Key::BrowserHome),
        (KeyCode::BrowserRefresh, Key::BrowserRefresh),
        (KeyCode::BrowserSearch, Key::BrowserSearch),
        (KeyCode::BrowserStop, Key::BrowserStop),
        (KeyCode::Eject, Key::Eject),
        (KeyCode::Power, Key::Power),
        (KeyCode::WakeUp, Key::WakeUp),
        (KeyCode::LaunchMail, Key::LaunchMail),
        (KeyCode::MediaPlayPause, Key::MediaPlayPause),
        (KeyCode::MediaStop, Key::MediaStop),
        (KeyCode::MediaTrackNext, Key::MediaTrackNext),
        (KeyCode::MediaTrackPrevious, Key::MediaTrackPrevious),
        (KeyCode::AudioVolumeDown, Key::AudioVolumeDown),
        (KeyCode::AudioVolumeMute, Key::AudioVolumeMute),
        (KeyCode::AudioVolumeUp, Key::AudioVolumeUp),
        (KeyCode::NumpadClear, Key::Clear),
        (KeyCode::NumpadClearEntry, Key::Clear),
        (KeyCode::Sleep, Key::Standby),
        (KeyCode::LaunchApp1, Key::LaunchApplication1),
        (KeyCode::LaunchApp2, Key::LaunchApplication2),
        (KeyCode::MediaSelect, Key::LaunchMediaPlayer),
    ];
    for (key, _) in &keys {
        app.world_mut()
            .resource_mut::<SyntheticInput>()
            .tap_key(*key);
    }
    let named: Vec<Key> = keys
        .iter()
        .flat_map(|(_, key)| [key.clone(), key.clone()])
        .collect();
    assert_eq!(logical_keys_sent(&mut app), named);
}

#[test]
fn shift_pressed_or_released_in_the_same_frame_as_a_key_sets_its_case() {
    let mut app = ui_app();
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.press_key(KeyCode::ShiftLeft);
    input.tap_key(KeyCode::KeyA);
    input.release_key(KeyCode::ShiftLeft);
    input.tap_key(KeyCode::KeyA);
    let a = |text: &str| Key::Character(text.into());
    assert_eq!(
        logical_keys_sent(&mut app),
        [Key::Shift, a("A"), a("A"), Key::Shift, a("a"), a("a")]
    );
}

#[test]
fn the_cursor_position_is_readable_from_the_primary_window() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .move_cursor(Vec2::new(321.0, 123.0));
    app.update();
    let mut query = app
        .world_mut()
        .query_filtered::<&Window, With<PrimaryWindow>>();
    let window = query
        .iter(app.world())
        .next()
        .expect("there is a primary window");
    assert_eq!(window.cursor_position(), Some(Vec2::new(321.0, 123.0)));
}

#[test]
fn typing_a_capital_releases_only_the_shift_it_pressed() {
    let mut app = ui_app();
    let shift_held = |app: &App| {
        app.world()
            .resource::<ButtonInput<KeyCode>>()
            .pressed(KeyCode::ShiftLeft)
    };
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.press_key(KeyCode::ShiftLeft);
    input.type_character('B');
    app.update();
    assert!(shift_held(&app));

    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.release_key(KeyCode::ShiftLeft);
    input.type_character('B');
    app.update();
    assert!(!shift_held(&app));
}

#[test]
fn typing_a_capital_presses_a_shift_again_that_bevy_released() {
    let mut app = ui_app();
    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .press_key(KeyCode::ShiftLeft);
    app.update();
    app.world_mut().write_message(KeyboardFocusLost);
    app.update();
    let keys = app.world().resource::<ButtonInput<KeyCode>>();
    assert!(!keys.pressed(KeyCode::ShiftLeft));

    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .type_character('B');
    app.update();
    let keys = app.world().resource::<ButtonInput<KeyCode>>();
    assert!(keys.just_pressed(KeyCode::ShiftLeft));
    assert!(keys.just_released(KeyCode::ShiftLeft));
}

#[test]
fn typing_a_capital_leaves_a_shift_that_is_still_queued() {
    let mut app = ui_app();
    let mut input = app.world_mut().resource_mut::<SyntheticInput>();
    input.move_cursor(BUTTON_CENTER);
    input.forget_cursor();
    input.press_key(KeyCode::ShiftLeft);
    app.update();
    assert!(!app.world().resource::<SyntheticInput>().is_empty());

    app.world_mut()
        .resource_mut::<SyntheticInput>()
        .type_character('B');
    app.update();
    let keys = app.world().resource::<ButtonInput<KeyCode>>();
    assert!(keys.pressed(KeyCode::ShiftLeft));
}
