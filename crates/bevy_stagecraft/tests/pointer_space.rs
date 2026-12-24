#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

mod common;

use bevy::{
    camera::Viewport,
    input::{ButtonState, touch::TouchPhase},
    prelude::*,
    ui::{ComputedNode, UiGlobalTransform, UiScale, UiTargetCamera, px},
    ui_widgets::Button,
    window::PrimaryWindow,
};
use bevy_stagecraft::{
    Check, HeadlessPlugins, Scenario, ScenarioReport, SessionPlugin, Step, Target, WidgetRole,
    check::pick::{node_at, subject_of, target_alternatives},
    overlay::{
        CursorOverlayPlugin, OverlayCamera, OverlayCursor, OverlayFinger, OverlayHeld,
        OverlayPickOutline, OverlayRing, OverlayTouchMark, OverlayTrailDot, PickHighlight,
        PickOutlineKind,
    },
    session,
};
use common::{
    Activations, button_entity, count_activation, dir, labeled_button, real_button, real_click,
    real_move, real_touch,
};

fn spawn_go(world: &mut World) {
    world.init_resource::<Activations>();
    world.spawn(Camera2d);
    world
        .spawn((
            Button,
            Node {
                position_type: PositionType::Absolute,
                left: px(100),
                top: px(40),
                width: px(100),
                height: px(50),
                ..Node::default()
            },
            BackgroundColor(Color::WHITE),
            children![Text::new("Go")],
        ))
        .observe(count_activation);
}

const FRACTIONAL_AND_DOUBLE: [f32; 2] = [1.5, 2.0];

/// The middle of the button of [`spawn_far`], in logical pixels. Read as physical pixels it
/// misses the button at both scales.
const FAR_MIDDLE: Vec2 = Vec2::new(260.0, 115.0);

fn spawn_far(world: &mut World) {
    world.spawn(Camera2d);
    world.spawn(labeled_button("Far")).insert(Node {
        position_type: PositionType::Absolute,
        left: px(200),
        top: px(100),
        width: px(120),
        height: px(30),
        ..Node::default()
    });
}

/// The viewport's corner is in physical pixels.
fn set_up(mut app: App, ui_scale: f32, viewport_at: Option<UVec2>) -> App {
    app.insert_resource(UiScale(ui_scale));
    if let Some(corner) = viewport_at {
        app.add_systems(
            PostUpdate,
            (move |window: Single<&Window, With<PrimaryWindow>>,
                   mut cameras: Query<&mut Camera>| {
                for mut camera in &mut cameras {
                    if camera.viewport.is_none() {
                        camera.viewport = Some(Viewport {
                            physical_position: corner,
                            physical_size: window.physical_size() - corner,
                            ..Viewport::default()
                        });
                    }
                }
            })
            .before(bevy::camera::CameraUpdateSystems),
        );
    }
    app
}

fn click_go() -> [Step; 3] {
    [
        Step::move_to(Target::text("Go")),
        Step::click(),
        Step::wait(1),
    ]
}

fn tap_go() -> [Step; 2] {
    [Step::touch_tap(Target::text("Go")), Step::wait(2)]
}

fn activations(app: &App, report: &ScenarioReport) -> u32 {
    assert!(report.passed(), "{:?}", report.failures());
    app.world().resource::<Activations>().0
}

fn assert_clicked_and_tapped_once(ui_scale: f32, viewport_at: Option<UVec2>) {
    for window_scale in [1.0, 1.5, 2.0] {
        for steps in [click_go().to_vec(), tap_go().to_vec()] {
            let scenario = Scenario::new("go")
                .scale_factor(window_scale)
                .setup(spawn_go)
                .steps(steps.clone())
                .step(Step::check(Check::visible(Target::text("Go"))));
            let mut app = set_up(scenario.headless_app(), ui_scale, viewport_at);
            let report = scenario.run_in(&mut app);
            assert_eq!(
                activations(&app, &report),
                1,
                "UiScale {ui_scale}, window scale {window_scale}, viewport {viewport_at:?}, {steps:?}"
            );
        }
    }
}

#[test]
fn a_mouse_click_and_a_tap_reach_a_button_at_every_ui_scale() {
    for ui_scale in [0.5, 1.0, 1.25, 1.5, 2.0] {
        assert_clicked_and_tapped_once(ui_scale, None);
    }
}

#[test]
fn a_mouse_click_and_a_tap_reach_a_button_under_an_offset_viewport() {
    for ui_scale in [1.0, 2.0] {
        assert_clicked_and_tapped_once(ui_scale, Some(UVec2::new(300, 60)));
    }
}

#[test]
fn a_node_is_picked_where_an_offset_viewport_draws_it() {
    let scenario = Scenario::new("pick").setup(spawn_go).step(Step::wait(2));
    let mut app = set_up(scenario.headless_app(), 2.0, Some(UVec2::new(300, 60)));
    assert!(scenario.run_in(&mut app).passed());
    let button = button_entity(&mut app, "Go");

    // Its middle in the window: (150, 65) in UI pixels, times two, past the viewport's corner.
    let picked = node_at(app.world(), Vec2::new(600.0, 190.0)).expect("a node");

    assert!(
        picked == button || app.world().get::<ChildOf>(picked).map(ChildOf::parent) == Some(button)
    );
    assert_eq!(node_at(app.world(), Vec2::new(300.0, 130.0)), None);
}

/// Center and size in the physical pixels of the camera's viewport.
fn physical_rect(world: &World, entity: Entity) -> (Vec2, Vec2) {
    let node = world.get::<ComputedNode>(entity).expect("laid out");
    let transform = world.get::<UiGlobalTransform>(entity).expect("positioned");
    (transform.affine().translation, node.size())
}

fn overlay_app(window_scale: f32) -> App {
    let mut app = App::new();
    app.add_plugins((
        HeadlessPlugins::default().with_scale_factor(window_scale),
        CursorOverlayPlugin,
    ));
    app.finish();
    app.cleanup();
    app
}

fn marks<T: Component>(app: &mut App) -> Vec<Entity> {
    app.world_mut()
        .query_filtered::<Entity, With<T>>()
        .iter(app.world())
        .collect()
}

/// `pointer` is in the window's logical pixels, `corner` and what is returned in the physical
/// pixels of the camera's viewport.
fn in_viewport_pixels(pointer: Vec2, window_scale: f32, corner: Option<UVec2>) -> Vec2 {
    pointer * window_scale - corner.unwrap_or_default().as_vec2()
}

fn assert_centered(app: &App, mark: Entity, expected: Vec2, what: &str) {
    let (center, _) = physical_rect(app.world(), mark);
    assert!(
        center.distance(expected) <= 1.5,
        "{what}: at {center}, not {expected}"
    );
}

#[test]
fn the_pointer_marks_are_drawn_at_the_pointer_under_a_ui_scale_and_an_offset_viewport() {
    let offset = Some(UVec2::new(300, 60));
    for (window_scale, ui_scale, viewport_at) in [
        (1.0, 2.0, None),
        (1.5, 2.0, None),
        (1.0, 1.0, offset),
        (2.0, 1.0, offset),
        (1.5, 2.0, offset),
    ] {
        let context =
            format!("window {window_scale}, UiScale {ui_scale}, viewport {viewport_at:?}");
        let mut app = set_up(overlay_app(window_scale), ui_scale, viewport_at);
        app.world_mut().spawn(Camera2d);
        for _ in 0..3 {
            app.update();
        }
        let [from, to, finger] = [
            Vec2::new(400.0, 200.0),
            Vec2::new(500.0, 300.0),
            Vec2::new(600.0, 250.0),
        ];
        let expected = |pointer| in_viewport_pixels(pointer, window_scale, viewport_at);

        real_move(&mut app, from);
        real_move(&mut app, to);
        // The first dot is where the pointer was before the last move.
        let dot = marks::<OverlayTrailDot>(&mut app)
            .into_iter()
            .find(|dot| {
                app.world()
                    .get::<OverlayTrailDot>(*dot)
                    .is_some_and(|dot| dot.0 == 0)
            })
            .expect("a first dot");
        assert_centered(&app, dot, expected(from), &format!("trail, {context}"));

        let cursor = marks::<OverlayCursor>(&mut app)[0];
        let (center, size) = physical_rect(app.world(), cursor);
        let tip = center - size / 2.0;
        assert!(
            tip.distance(expected(to)) <= 1.5,
            "cursor, {context}: tip at {tip}, not {}",
            expected(to)
        );

        real_button(&mut app, ButtonState::Pressed);
        app.update();
        for (mark, what) in [
            (marks::<OverlayHeld>(&mut app)[0], "held"),
            (marks::<OverlayRing>(&mut app)[0], "ring"),
        ] {
            assert_centered(&app, mark, expected(to), &format!("{what}, {context}"));
        }

        real_touch(&mut app, TouchPhase::Started, finger);
        for (mark, what) in [
            (marks::<OverlayFinger>(&mut app)[0], "finger"),
            (marks::<OverlayTouchMark>(&mut app)[0], "touch mark"),
        ] {
            assert_centered(&app, mark, expected(finger), &format!("{what}, {context}"));
        }

        real_touch(&mut app, TouchPhase::Moved, to);
        let held = marks::<OverlayFinger>(&mut app)[0];
        assert_centered(
            &app,
            held,
            expected(to),
            &format!("moved finger, {context}"),
        );
    }
}

/// The hovered outline and the button it was asked to surround.
fn outline_button(app: &mut App) -> (Entity, Entity) {
    let button = button_entity(app, "Go");
    app.world_mut().resource_mut::<PickHighlight>().hovered = Some(button);
    for _ in 0..3 {
        app.update();
    }
    let outline = app
        .world_mut()
        .query::<(Entity, &OverlayPickOutline)>()
        .iter(app.world())
        .find(|(_, outline)| outline.0 == PickOutlineKind::Hovered)
        .expect("an outline")
        .0;
    (outline, button)
}

#[test]
fn the_pick_outline_surrounds_the_widget_at_a_ui_scale_of_two() {
    for (window_scale, viewport_at) in [
        (1.0, None),
        (1.5, None),
        (2.0, None),
        (1.0, Some(UVec2::new(300, 60))),
    ] {
        let scenario = Scenario::new("outline")
            .scale_factor(window_scale)
            .setup(spawn_go)
            .step(Step::wait(1));
        let mut app = set_up(overlay_app(window_scale), 2.0, viewport_at);
        assert!(scenario.run_in(&mut app).passed());

        let (outline, button) = outline_button(&mut app);

        let (center, size) = physical_rect(app.world(), button);
        let (outline_center, outline_size) = physical_rect(app.world(), outline);
        assert!(
            outline_center.abs_diff_eq(center, 1.0),
            "{outline_center} around {center}"
        );
        // The border lies just outside the widget, scaled as the rest of the UI is.
        let border = Vec2::splat(2.0 * 2.0 * 2.0 * window_scale);
        assert!(
            outline_size.abs_diff_eq(size + border, 1.0),
            "{outline_size} around {size}"
        );
    }
}

#[test]
fn the_pick_outline_follows_a_widget_under_another_cameras_viewport() {
    let mut app = set_up(overlay_app(1.0), 2.0, None);
    let scenario = Scenario::new("two cameras")
        .setup(|world| {
            let corner = UVec2::new(300, 60);
            let size = world
                .query_filtered::<&Window, With<PrimaryWindow>>()
                .single(world)
                .expect("a window")
                .physical_size();
            spawn_go(world);
            let button = world
                .query_filtered::<Entity, With<Button>>()
                .single(world)
                .expect("a button");
            let mut camera = world.query::<&mut Camera>();
            camera.single_mut(world).expect("one camera").viewport = Some(Viewport {
                physical_position: corner,
                physical_size: size - corner,
                ..Viewport::default()
            });
            let ui_camera = world
                .query_filtered::<Entity, With<Camera>>()
                .single(world)
                .expect("one camera");
            world.entity_mut(button).insert(UiTargetCamera(ui_camera));
            let overlay = world
                .spawn((
                    Camera2d,
                    Camera {
                        order: 1,
                        ..Camera::default()
                    },
                ))
                .id();
            world.insert_resource(OverlayCamera(Some(overlay)));
        })
        .step(Step::wait(1));
    assert!(scenario.run_in(&mut app).passed());

    let (outline, button) = outline_button(&mut app);

    let (center, _) = physical_rect(app.world(), button);
    let (outline_center, _) = physical_rect(app.world(), outline);
    assert!(
        outline_center.abs_diff_eq(center + Vec2::new(300.0, 60.0), 1.0),
        "{outline_center} around {center}"
    );
}

#[test]
fn a_widget_outside_its_cameras_viewport_is_not_clicked() {
    for window_scale in [1.0, 2.0] {
        let scenario = Scenario::new("cut off")
            .scale_factor(window_scale)
            .setup(spawn_go)
            .steps(click_go());
        let mut app = set_up(scenario.headless_app(), 1.0, None);
        app.add_systems(
            PostUpdate,
            move |window: Single<&Window, With<PrimaryWindow>>, mut cameras: Query<&mut Camera>| {
                for mut camera in &mut cameras {
                    camera.viewport = Some(Viewport {
                        physical_size: (Vec2::splat(120.0) * window.scale_factor()).as_uvec2(),
                        ..Viewport::default()
                    });
                }
            },
        );

        let report = scenario.run_in(&mut app);

        let failures = format!("{:?}", report.failures());
        assert!(
            failures.contains("outside its camera's viewport"),
            "window scale {window_scale}: {failures}"
        );
    }
}

#[test]
fn a_clicked_button_is_hovered_and_on_top_at_a_window_scale_above_one() {
    for window_scale in FRACTIONAL_AND_DOUBLE {
        let report = Scenario::new("far")
            .scale_factor(window_scale)
            .setup(spawn_far)
            .steps([
                Step::move_to(Target::text("Far")),
                Step::click(),
                Step::wait(1),
                Step::check(Check::hovered(Target::text("Far"))),
                Step::check(Check::on_top(Target::text("Far"))),
            ])
            .run_headless();

        assert!(
            report.passed(),
            "window scale {window_scale}: {:?}",
            report.failures()
        );
    }
}

#[test]
fn picking_takes_and_gives_logical_positions_at_a_window_scale_above_one() {
    for window_scale in FRACTIONAL_AND_DOUBLE {
        let scenario = Scenario::new("pick")
            .scale_factor(window_scale)
            .setup(spawn_far)
            .step(Step::wait(2));
        let mut app = scenario.headless_app();
        assert!(scenario.run_in(&mut app).passed());
        let button = button_entity(&mut app, "Far");

        let hit = node_at(app.world(), FAR_MIDDLE).expect("a node under the middle");

        assert_eq!(
            subject_of(app.world(), hit),
            button,
            "window scale {window_scale}"
        );
        let targets = target_alternatives(app.world(), Some(button), None);
        assert!(
            targets.contains(&Target::screen(FAR_MIDDLE)),
            "window scale {window_scale}: {targets:?}"
        );
    }
}

#[test]
fn a_recorded_click_names_its_button_at_a_window_scale_above_one() {
    for window_scale in FRACTIONAL_AND_DOUBLE {
        let mut app = App::new();
        app.add_plugins((
            HeadlessPlugins::default().with_scale_factor(window_scale),
            SessionPlugin::new(dir(&format!("session-scale-{window_scale}"))),
        ));
        spawn_far(app.world_mut());
        app.finish();
        app.cleanup();
        for _ in 0..3 {
            app.update();
        }
        session::start(app.world_mut(), "far").expect("starts");
        real_move(&mut app, FAR_MIDDLE);
        real_move(&mut app, FAR_MIDDLE);
        real_click(&mut app);

        let saved = session::stop(app.world_mut()).expect("saved");

        let wanted = Target::role(WidgetRole::Button, "Far");
        assert!(
            saved.script.steps.iter().any(|step| matches!(
                step,
                Step::MoveTo(target) | Step::Glide { target, .. } if *target == wanted
            )),
            "window scale {window_scale}: {:?}",
            saved.script.steps
        );
    }
}
