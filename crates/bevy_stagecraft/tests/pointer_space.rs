#![allow(
    clippy::expect_used,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

mod common;

use bevy::{
    camera::Viewport,
    prelude::*,
    ui::{ComputedNode, UiGlobalTransform, UiScale, UiTargetCamera, px},
    ui_widgets::Button,
    window::PrimaryWindow,
};
use bevy_stagecraft::{
    Check, HeadlessPlugins, Scenario, ScenarioReport, Step, Target,
    check::pick::node_at,
    overlay::{
        CursorOverlayPlugin, OverlayCamera, OverlayPickOutline, PickHighlight, PickOutlineKind,
    },
};
use common::{Activations, button_entity, count_activation};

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
    for window_scale in [1.0, 2.0] {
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
    for (window_scale, viewport_at) in [(1.0, None), (2.0, None), (1.0, Some(UVec2::new(300, 60)))]
    {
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
    let scenario = Scenario::new("cut off").setup(spawn_go).steps(click_go());
    let mut app = set_up(scenario.headless_app(), 1.0, None);
    app.add_systems(PostUpdate, |mut cameras: Query<&mut Camera>| {
        for mut camera in &mut cameras {
            camera.viewport = Some(Viewport {
                physical_size: UVec2::new(120, 120),
                ..Viewport::default()
            });
        }
    });

    let report = scenario.run_in(&mut app);

    let failures = format!("{:?}", report.failures());
    assert!(
        failures.contains("outside its camera's viewport"),
        "{failures}"
    );
}
