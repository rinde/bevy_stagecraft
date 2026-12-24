use crate::common::*;
use crate::support::*;
use bevy::{
    input::{
        ButtonInput,
        keyboard::KeyCode,
        mouse::{MouseButton, MouseMotion},
        touch::{TouchInput, TouchPhase, Touches},
    },
    picking::input::PointerInputSettings,
    prelude::*,
    ui::ScrollPosition,
};
use bevy_stagecraft::{
    Check, Gallery, GalleryAction, GalleryEntry, GalleryPlugin, GalleryState, Scenario, Step,
    Target,
    overlay::{OverlayFinger, OverlayTouchMark},
    player::ScenarioReport,
};

fn catalogue_scroll(app: &mut App) -> f32 {
    app.world_mut()
        .query::<&ScrollPosition>()
        .iter(app.world())
        .map(|position| position.0.y)
        .fold(0.0, f32::max)
}

fn touch_gallery_app() -> App {
    let scenario = Scenario::new("touch")
        .setup(spawn_app)
        .steps([
            Step::touch_down(Target::text("Add")),
            Step::wait(30),
            Step::touch_up(),
            Step::wait(2),
            Step::touch_tap(Target::text("Add")),
        ])
        .expect_check(Check::resource::<Count>(".0").eq(2_u32));
    app_with(
        GalleryPlugin::new(Gallery::new().group("Touch", [scenario]))
            .with_reset(reset_app)
            .with_loop_pause(2),
    )
}

fn fingers_drawn(app: &mut App) -> usize {
    let world = app.world_mut();
    world.query::<&OverlayFinger>().iter(world).count()
}

#[test]
fn moving_and_clicking_the_real_mouse_over_the_app_changes_nothing_during_playback() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    assert!(
        !app.world()
            .resource::<PointerInputSettings>()
            .is_mouse_enabled,
        "Bevy's own mouse picking is off while the script plays"
    );
    let window = primary(&mut app);
    let script_cursor = app
        .world()
        .get::<Window>(window)
        .and_then(Window::cursor_position);
    let _ = script_cursor;
    let add = button_center(&mut app, "Add");
    move_in(&mut app, window, add);
    click_in(&mut app, window);
    press_key_in(&mut app, window, KeyCode::KeyA);
    app.update();
    assert_eq!(
        count(app.world()),
        0,
        "the real click did not reach the app"
    );
    assert!(
        !app.world()
            .resource::<ButtonInput<KeyCode>>()
            .pressed(KeyCode::KeyA)
    );
    assert!(
        !app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left),
    );
    let seen = app.world().resource::<SeenCursor>().0.expect("a cursor");
    assert!(
        seen.distance(add) > 1.0 || frames(app.world()) > 10,
        "the script's, not the mouse's: {seen} vs {add}"
    );
    run_until(&mut app, 400, finished);
    assert!(
        app.world().resource::<ScenarioReport>().passed(),
        "{:?}",
        app.world().resource::<ScenarioReport>().failures()
    );
    assert_eq!(count(app.world()), 2);
}

#[test]
fn the_real_cursor_position_is_put_back_after_the_script_cursor_was_shown() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 6);
    let window = primary(&mut app);
    move_in(&mut app, window, Vec2::new(500.0, 400.0));
    app.update();
    // The window holds the real position again after the update, so
    // `bevy_winit` never moves the operating system's pointer.
    let after = app
        .world()
        .get::<Window>(window)
        .and_then(Window::cursor_position);
    assert_eq!(after, Some(Vec2::new(500.0, 400.0)));
    let seen = app.world().resource::<SeenCursor>().0.expect("a cursor");
    assert!(seen.distance(Vec2::new(500.0, 400.0)) > 1.0, "{seen}");
}

#[test]
fn take_over_pauses_the_script_and_gives_the_app_back_to_the_real_mouse() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::TakeOver);
    assert!(app.world().resource::<GalleryState>().is_taken_over());
    app.update();
    assert!(
        app.world()
            .resource::<PointerInputSettings>()
            .is_mouse_enabled
    );
    let held = frames(app.world());
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(frames(app.world()), held, "the script is paused");
    let window = primary(&mut app);
    let add = button_center(&mut app, "Add");
    move_in(&mut app, window, add);
    app.update();
    app.update();
    click_in(&mut app, window);
    app.update();
    assert_eq!(count(app.world()), 1, "the real click reached the app");
    let seen = app.world().resource::<SeenCursor>().0.expect("a cursor");
    assert!(seen.distance(add) < 1.0, "the real cursor is back: {seen}");

    ask(&mut app, GalleryAction::Resume);
    app.update();
    assert!(
        !app.world()
            .resource::<PointerInputSettings>()
            .is_mouse_enabled
    );
    assert!(app.world().resource::<GalleryState>().is_playing());
    run_until(&mut app, 400, |world| frames(world) > held);
}

#[test]
fn taking_over_releases_what_the_script_was_holding() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 12);
    app.world_mut()
        .resource_mut::<bevy_stagecraft::SyntheticInput>()
        .press_button(MouseButton::Left);
    app.update();
    assert!(
        app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left)
    );
    ask(&mut app, GalleryAction::TakeOver);
    app.update();
    assert!(
        !app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left)
    );
}

#[derive(Resource, Default)]
struct ReleasedAt(Vec<Vec2>);

#[test]
fn restarting_releases_a_held_button_where_the_pointer_is() {
    let mut app = gallery_app();
    app.init_resource::<ReleasedAt>();
    ask(&mut app, GalleryAction::Select(FORM));
    run_until(&mut app, 100, finished);
    let at = Vec2::new(100.0, 80.0);
    // Outside `AppRoot`, so it survives the reset.
    app.world_mut()
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: px(200),
                height: px(160),
                ..Node::default()
            },
            BackgroundColor(Color::WHITE),
        ))
        .observe(
            |release: On<PointerRelease>, mut released: ResMut<ReleasedAt>| {
                released.0.push(release.pointer.position);
            },
        );
    ask(&mut app, GalleryAction::TakeOver);
    app.update();
    app.world_mut()
        .resource_mut::<bevy_stagecraft::SyntheticInput>()
        .move_cursor(at);
    app.update();
    app.update();
    app.world_mut()
        .resource_mut::<bevy_stagecraft::SyntheticInput>()
        .press_button(MouseButton::Left);
    app.update();
    ask(&mut app, GalleryAction::Restart);
    assert_eq!(app.world().resource::<ReleasedAt>().0, [at]);
}

#[test]
fn real_mouse_motion_reaches_the_app_only_while_the_script_lacks_the_mouse() {
    let mut app = summing_motion_app();
    let real = MouseMotion {
        delta: Vec2::new(5.0, 7.0),
    };
    app.world_mut().write_message(real);
    app.update();
    assert_eq!(summed_motion(&app), real.delta);

    let scripted = play_summing_motion(&mut app);
    ask(&mut app, GalleryAction::Select(0));
    app.world_mut().resource_mut::<SummedMotion>().0 = Vec2::ZERO;
    for _ in 0..400 {
        if finished(app.world()) {
            break;
        }
        app.world_mut().write_message(real);
        app.update();
    }
    assert_eq!(summed_motion(&app), scripted);
}

#[test]
fn a_script_clicking_a_label_the_gallery_also_uses_finds_only_the_apps() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(2));
    run_until(&mut app, 400, finished);
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(count(app.world()), 1);
}

#[test]
fn real_clicks_on_the_scenarios_windows_buttons_work_during_playback() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    app.update();
    app.update();
    let second = scenarios_window(&mut app);
    let pause = button_center(&mut app, "Pause");
    move_in(&mut app, second, pause);
    app.update();
    app.update();
    click_in(&mut app, second);
    app.update();
    assert!(
        !app.world().resource::<GalleryState>().is_playing(),
        "the Pause button was clicked with the real mouse"
    );
    assert!(
        !app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left),
        "and the app saw no mouse button"
    );
}

#[test]
fn the_wheel_scrolls_the_catalogue_before_any_scenario_is_selected() {
    let many = (0..40).map(|index| {
        GalleryEntry::new(Scenario::new(format!("scenario {index}")).setup(spawn_app))
    });
    let mut app =
        app_with(GalleryPlugin::new(Gallery::new().group("Many", many)).with_reset(reset_app));
    app.update();
    assert!(
        !app.world().resource::<GalleryState>().input_is_scripted(),
        "nothing is selected yet"
    );
    let second = scenarios_window(&mut app);
    real_wheel_down(&mut app, second);
    app.update();
    assert!(
        catalogue_scroll(&mut app) > 0.0,
        "the list moved down with the wheel"
    );
}

/// Where layout shows the furthest scrolled list, unlike the `ScrollPosition` asked for.
fn shown_scroll(app: &mut App) -> f32 {
    app.world_mut()
        .query::<&ComputedNode>()
        .iter(app.world())
        .map(|node| node.scroll_position.y)
        .fold(0.0, f32::max)
}

fn long_catalogue_scrolled_past_its_end() -> (App, Entity) {
    let many = ["kept", "other"].into_iter().flat_map(|kind| {
        (0..40).map(move |index| {
            GalleryEntry::new(Scenario::new(format!("{kind} {index}")).setup(spawn_app))
        })
    });
    let mut app =
        app_with(GalleryPlugin::new(Gallery::new().group("Many", many)).with_reset(reset_app));
    app.update();
    let second = scenarios_window(&mut app);
    for _ in 0..400 {
        real_wheel_down(&mut app, second);
    }
    settle(&mut app);
    (app, second)
}

#[test]
fn the_first_notch_up_moves_a_list_that_was_scrolled_far_past_its_end() {
    let (mut app, second) = long_catalogue_scrolled_past_its_end();
    let end = shown_scroll(&mut app);
    assert!(end > 0.0, "the list is long enough to scroll");
    real_wheel(&mut app, second, 1.0);
    settle(&mut app);
    let after = shown_scroll(&mut app);
    assert!(after < end, "{after} is not above {end}");
}

#[test]
fn the_first_notch_up_moves_a_list_that_a_filter_made_shorter() {
    let (mut app, second) = long_catalogue_scrolled_past_its_end();
    let long_end = shown_scroll(&mut app);
    ask(&mut app, GalleryAction::FocusFilter);
    type_text(&mut app, second, "kept");
    settle(&mut app);
    assert_eq!(app.world().resource::<GalleryState>().filter(), "kept");
    let end = shown_scroll(&mut app);
    assert!(
        end > 0.0 && end < long_end,
        "shorter, yet still scrolls: {end} of {long_end}"
    );
    real_wheel(&mut app, second, 1.0);
    settle(&mut app);
    let after = shown_scroll(&mut app);
    assert!(after < end, "{after} is not above {end}");
}

#[test]
fn space_and_arrow_keys_in_the_scenarios_window_drive_the_gallery_but_never_reach_the_app() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    let second = scenarios_window(&mut app);
    press_key_in(&mut app, second, KeyCode::Space);
    app.update();
    assert!(
        !app.world().resource::<GalleryState>().is_playing(),
        "Space pauses"
    );
    assert!(
        !app.world()
            .resource::<ButtonInput<KeyCode>>()
            .pressed(KeyCode::Space)
    );
    let held = frames(app.world());
    press_key_in(&mut app, second, KeyCode::ArrowRight);
    app.update();
    assert_eq!(frames(app.world()), held + 1, "Right steps a frame");
    press_key_in(&mut app, second, KeyCode::Space);
    app.update();
    assert!(
        app.world().resource::<GalleryState>().is_playing(),
        "Space plays"
    );

    let first = primary(&mut app);
    press_key_in(&mut app, first, KeyCode::Space);
    app.update();
    assert!(app.world().resource::<GalleryState>().is_playing());
}

#[test]
fn a_real_click_reaches_the_app_once_and_is_not_replayed_every_update() {
    let mut app = gallery_app();
    app.init_resource::<SeenPresses>()
        .add_systems(Update, count_presses);
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| frames(world) >= 4);
    ask(&mut app, GalleryAction::TakeOver);
    app.update();
    let window = primary(&mut app);
    let add = button_center(&mut app, "Add");
    move_in(&mut app, window, add);
    app.update();
    click_in(&mut app, window);
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(
        app.world().resource::<SeenPresses>().0,
        2,
        "one press and one release, each seen once"
    );
}

#[test]
fn a_touch_scenario_plays_in_the_gallery_and_real_touch_to_the_app_is_removed() {
    let mut app = touch_gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| {
        world.resource::<Touches>().iter().count() == 1
    });
    app.update();
    assert_eq!(fingers_drawn(&mut app), 1, "the finger is drawn while down");
    assert!(
        !app.world()
            .resource::<PointerInputSettings>()
            .is_touch_enabled,
        "Bevy's own touch picking is off while the script plays"
    );
    let window = primary(&mut app);
    app.world_mut().write_message(TouchInput {
        phase: TouchPhase::Started,
        position: Vec2::new(500.0, 500.0),
        window,
        force: None,
        id: 7,
    });
    app.update();
    assert_eq!(
        app.world().resource::<Touches>().iter().count(),
        1,
        "only the script's finger is down"
    );
    run_until(&mut app, 400, finished);
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(count(app.world()), 2, "the tap was an activation too");
}

#[test]
fn taking_over_cancels_a_finger_the_script_holds_and_hands_touch_back() {
    let mut app = touch_gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 100, |world| {
        world.resource::<Touches>().iter().count() == 1
    });
    ask(&mut app, GalleryAction::TakeOver);
    app.update();
    app.update();
    assert_eq!(app.world().resource::<Touches>().iter().count(), 0);
    assert_eq!(fingers_drawn(&mut app), 0);
    assert!(
        app.world()
            .resource::<PointerInputSettings>()
            .is_touch_enabled
    );
    let marks = {
        let world = app.world_mut();
        world.query::<&OverlayTouchMark>().iter(world).count()
    };
    assert!(marks <= 2, "{marks}");
}
