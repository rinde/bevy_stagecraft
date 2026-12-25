#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

mod common;

use bevy::{
    camera::{Camera, RenderTarget, visibility::Visibility},
    ecs::{component::Component, query::Or},
    input::keyboard::KeyCode,
    prelude::*,
    ui::{
        UiTargetCamera,
        widget::{ImageNode, Text},
    },
    ui_widgets::Button,
    window::WindowRef,
};
use bevy_stagecraft::{
    AppCheck, AppTarget, Check, CheckResult, CheckpointTaken, HeadlessPlugins, Probe,
    ReflectAppCheck, ReflectAppTarget, ResolvedTarget, Scenario, ScenarioPlayer,
    ScenarioPlayerPlugin, Step, SyntheticInput, Target, TargetDescriptions, describe_step,
    last_pointer_target,
    overlay::{
        CursorOverlayPlugin, OverlayCamera, OverlayCaptionStrip, OverlayChecksText, OverlayCursor,
        OverlayFinger, OverlayHeld, OverlayPickTagText, OverlayRing, OverlayRoot, OverlayStepText,
        OverlayTheme, OverlayTouchMark, OverlayTrailDot, PickHighlight,
    },
};
use common::{Activations, logged_during, spawn_ui};

#[derive(Reflect, Debug, Clone, PartialEq, Eq)]
#[reflect(AppCheck)]
enum OverlayCheck {
    NotHovered,
    Never,
}

impl AppCheck for OverlayCheck {
    fn run(&self, probe: &Probe<'_>) -> CheckResult {
        match self {
            Self::NotHovered => {
                let overlay = overlay_entities(probe.world());
                if overlay.is_empty() {
                    return Err("the overlay should exist".to_owned());
                }
                let hovered = probe.hovered();
                if hovered.is_empty() {
                    return Err("the button should be hovered".to_owned());
                }
                if hovered.iter().any(|entity| overlay.contains(entity)) {
                    return Err("the overlay took a picking hit".to_owned());
                }
                Ok(())
            }
            Self::Never => Err("always fails".to_owned()),
        }
    }
}

fn overlay_app() -> App {
    let mut app = App::new();
    app.add_plugins((HeadlessPlugins::default(), CursorOverlayPlugin));
    app.finish();
    app.cleanup();
    app
}

fn cursor_position(app: &mut App) -> Option<Vec2> {
    let world = app.world_mut();
    let mut query = world.query_filtered::<&Node, With<OverlayCursor>>();
    let node = query.iter(world).next()?;
    match (node.left, node.top) {
        (Val::Px(left), Val::Px(top)) => Some(Vec2::new(left, top)),
        _ => None,
    }
}

fn overlay_entities(world: &World) -> Vec<Entity> {
    let Some(query) = world.try_query_filtered::<Entity, Or<(
        With<OverlayCursor>,
        With<OverlayHeld>,
        With<OverlayRing>,
        With<OverlayTrailDot>,
        With<OverlayCaptionStrip>,
    )>>() else {
        return Vec::new();
    };
    query.iter_manual(world).collect()
}

#[test]
fn the_overlay_cursor_follows_the_scripted_pointer() {
    let mut app = overlay_app();
    let scenario = Scenario::new("follow")
        .setup(spawn_ui)
        .step(Step::move_to(Target::screen(Vec2::new(300.0, 200.0))))
        .step(Step::wait(1));
    let report = scenario.run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(cursor_position(&mut app), Some(Vec2::new(300.0, 200.0)));

    let report = Scenario::new("again")
        .setup(spawn_ui)
        .step(Step::move_to(Target::screen(Vec2::new(640.0, 360.0))))
        .step(Step::wait(1))
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(cursor_position(&mut app), Some(Vec2::new(640.0, 360.0)));
}

#[test]
fn the_overlay_takes_no_picking_hits_and_clicks_reach_the_app() {
    let scenario = Scenario::new("no hits").setup(spawn_ui).steps([
        Step::move_to(Target::text("Pause")),
        Step::click(),
        Step::wait(1),
        Step::check(Check::app(OverlayCheck::NotHovered)),
        Step::check(Check::resource::<Activations>(".0").eq(1_u32)),
    ]);
    let report = scenario.run_in(&mut overlay_app());
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn a_press_ring_appears_on_a_click_and_fades_away() {
    let mut app = overlay_app();
    let report = Scenario::new("ring")
        .setup(spawn_ui)
        .steps([Step::move_to(Target::text("Pause")), Step::click()])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    let rings = |app: &mut App| {
        let world = app.world_mut();
        world.query::<&OverlayRing>().iter(world).count()
    };
    assert_eq!(rings(&mut app), 1, "the click should start a ring");
    for _ in 0..bevy_stagecraft::overlay::RING_FRAMES {
        app.update();
    }
    assert_eq!(rings(&mut app), 0, "the ring should fade away");
}

#[test]
fn the_held_marker_shows_only_while_a_button_is_down() {
    let mut app = overlay_app();
    let held_visible = |app: &mut App| {
        let world = app.world_mut();
        world
            .query_filtered::<&Visibility, With<OverlayHeld>>()
            .iter(world)
            .next()
            .is_some_and(|visibility| *visibility != Visibility::Hidden)
    };
    let report = Scenario::new("held")
        .setup(spawn_ui)
        .steps([
            Step::move_to(Target::text("Pause")),
            Step::press(),
            Step::wait(1),
        ])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert!(held_visible(&mut app), "held while the button is down");
    let report = Scenario::new("released")
        .setup(spawn_ui)
        .steps([Step::release(), Step::wait(1)])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert!(!held_visible(&mut app), "hidden once it is released");
}

#[test]
fn the_caption_strip_names_the_step_and_marks_each_check() {
    let mut app = overlay_app();
    let report = Scenario::new("caption")
        .setup(spawn_ui)
        .steps([
            Step::move_to(Target::text("Pause")),
            Step::click(),
            Step::check(Check::resource::<Activations>(".0").eq(1_u32)),
            Step::check(Check::app(OverlayCheck::Never)),
        ])
        .run_in(&mut app);
    assert!(!report.passed());
    app.update();
    let world = app.world_mut();
    let step = world
        .query_filtered::<&Text, With<OverlayStepText>>()
        .iter(world)
        .map(|text| text.0.clone())
        .next()
        .expect("a step line");
    assert_eq!(step, "Check: Never", "the last step that ran");
    let checks = world
        .query_filtered::<&Text, With<OverlayChecksText>>()
        .iter(world)
        .map(|text| text.0.clone())
        .next()
        .expect("a checks line");
    assert_eq!(checks, "PASS `Activations.0` is 1  FAIL Never");
}

#[test]
fn steps_read_in_words() {
    let words = TargetDescriptions::default();
    let glide = Step::glide(Target::screen(Vec2::new(5.0, 0.0)), 10);
    assert_eq!(describe_step(&glide, None, &words), "Glide to (5, 0)");
    let tap = Step::tap(KeyCode::Equal);
    assert_eq!(describe_step(&tap, None, &words), "Tap =");
    let burst = Step::move_burst([Vec2::new(1.0, 2.0), Vec2::new(3.0, 4.0)]);
    assert_eq!(
        describe_step(&burst, None, &words),
        "Move burst of 2 positions"
    );
    assert_eq!(
        describe_step(&Step::click(), Some(&Target::text("Rail")), &words),
        "Click: Rail"
    );
}

#[test]
fn a_click_after_a_move_burst_names_where_the_burst_ended() {
    let steps = [
        Step::move_to(Target::text("Rail")),
        Step::move_burst([Vec2::new(1.0, 2.0), Vec2::new(3.0, 4.0)]),
        Step::move_burst([]),
    ];
    let last = last_pointer_target(&steps);
    assert_eq!(
        describe_step(
            &Step::click(),
            last.as_deref(),
            &TargetDescriptions::default()
        ),
        "Click: (3, 4)"
    );
}

#[derive(Reflect, Debug, Clone)]
#[reflect(AppTarget)]
enum LatticeTarget {
    Point(i32, i32),
}

impl AppTarget for LatticeTarget {
    fn resolve(&self, _world: &World) -> Result<ResolvedTarget, String> {
        Err("not on screen in this test".into())
    }
}

#[test]
fn an_apps_target_reads_as_its_ron_unless_the_app_words_it() {
    let step = Step::glide(Target::app(LatticeTarget::Point(3, 4)), 5);
    assert_eq!(
        describe_step(&step, None, &TargetDescriptions::default()),
        "Glide to Point(3,4)"
    );
    let mut words = TargetDescriptions::default();
    words.add(|target| match target {
        Target::App(value) => value
            .value()?
            .downcast_ref::<LatticeTarget>()
            .map(|LatticeTarget::Point(x, y)| format!("lattice point {x}, {y}")),
        _ => None,
    });
    assert_eq!(
        describe_step(&step, None, &words),
        "Glide to lattice point 3, 4"
    );
    let other = Step::glide(Target::text("Rail"), 5);
    assert_eq!(describe_step(&other, None, &words), "Glide to Rail");
    let point = || Target::app(LatticeTarget::Point(3, 4));
    let nth = Step::glide(Target::Nth(1, Box::new(point())), 5);
    assert_eq!(
        describe_step(&nth, None, &words),
        "Glide to lattice point 3, 4 #1"
    );
    let within = Target::Within(Box::new(Target::text("Rail")), Box::new(point()));
    assert_eq!(
        describe_step(&Step::glide(within, 5), None, &words),
        "Glide to lattice point 3, 4 in Rail"
    );
}

#[test]
#[expect(clippy::panic, reason = "the describer under test panics")]
fn a_panicking_describer_is_warned_about_only_once() {
    let mut words = TargetDescriptions::default();
    words.add(|_| panic!("the describer blew up"));
    let target = Target::name("save");
    let text = logged_during(|| {
        for _ in 0..3 {
            let _ = words.describe(&target);
        }
        let _ = words.clone().describe(&target);
    });
    let warnings = text.matches("a target describer panicked").count();
    assert_eq!(warnings, 1, "{text}");
}

#[test]
fn a_within_target_names_its_container() {
    let words = TargetDescriptions::default();
    let save = |side| Target::within(Target::name(side), Target::text("Save"));
    let drag = Step::drag(save("Left"), save("Right"), 5);
    assert_eq!(
        describe_step(&drag, None, &words),
        "Drag Save in Left to Save in Right"
    );
    let of_match = Target::nth(1, save("Row"));
    let of_container = Target::within(Target::nth(1, Target::name("Row")), Target::text("Save"));
    assert_eq!(words.describe(&of_match), "(Save in Row) #1");
    assert_eq!(words.describe(&of_container), "Save in Row #1");
}

#[test]
fn naming_an_overlay_camera_aims_every_overlay_node_at_it() {
    let mut app = overlay_app();
    let scenario = Scenario::new("aimed")
        .setup(|world| {
            spawn_ui(world);
            let second = world.spawn(Camera2d).id();
            world.insert_resource(OverlayCamera(Some(second)));
        })
        .steps([
            Step::move_to(Target::text("Pause")),
            Step::click(),
            Step::wait(2),
        ]);
    let report = scenario.run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());

    let world = app.world_mut();
    let wanted = world
        .resource::<OverlayCamera>()
        .0
        .expect("the camera was named");
    let mut roots = world.query_filtered::<(Entity, Option<&UiTargetCamera>), With<OverlayRoot>>();
    let roots: Vec<_> = roots.iter(world).collect();
    assert!(
        roots.len() > 10,
        "cursor, trail, strip and a ring: {}",
        roots.len()
    );
    assert!(
        roots
            .iter()
            .all(|(_, aimed)| aimed.is_some_and(|aimed| aimed.0 == wanted)),
        "every overlay root, rings included, targets the named camera"
    );
}

#[test]
fn without_an_overlay_camera_the_overlay_aims_at_the_default_ui_camera() {
    let mut app = overlay_app();
    let report = Scenario::new("default")
        .setup(spawn_ui)
        .step(Step::wait(2))
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    let world = app.world_mut();
    let camera = world
        .query_filtered::<Entity, With<Camera2d>>()
        .single(world)
        .expect("the app's camera");
    let mut roots = world.query_filtered::<Option<&UiTargetCamera>, With<OverlayRoot>>();
    let roots: Vec<_> = roots.iter(world).collect();
    assert_ne!(roots.len(), 0);
    assert!(
        roots
            .iter()
            .all(|aimed| aimed.is_some_and(|aimed| aimed.0 == camera)),
        "every root aims at the default UI camera"
    );
}

#[derive(Resource, Default)]
struct AddedRoots(Vec<AddedRoot>);

struct AddedRoot {
    aimed: bool,
    overlay: bool,
}

fn note_root(
    added: On<Add<Node>>,
    nodes: Query<(Has<ChildOf>, Has<UiTargetCamera>, Has<OverlayRoot>)>,
    mut roots: ResMut<AddedRoots>,
) {
    if let Ok((child, aimed, overlay)) = nodes.get(added.entity)
        && !child
    {
        roots.0.push(AddedRoot { aimed, overlay });
    }
}

fn unaimed_overlay_roots(app: &App) -> usize {
    app.world()
        .resource::<AddedRoots>()
        .0
        .iter()
        .filter(|root| root.overlay && !root.aimed)
        .count()
}

fn overlay_aims(app: &mut App) -> Vec<Option<Entity>> {
    let world = app.world_mut();
    let mut roots = world.query_filtered::<Option<&UiTargetCamera>, With<OverlayRoot>>();
    roots
        .iter(world)
        .map(|aimed| aimed.map(|aimed| aimed.0))
        .collect()
}

#[test]
fn the_overlay_never_adds_a_root_without_a_target_camera() {
    let mut app = App::new();
    app.add_plugins((HeadlessPlugins::default(), CursorOverlayPlugin))
        .init_resource::<AddedRoots>()
        .add_observer(note_root);
    app.finish();
    app.cleanup();

    for _ in 0..3 {
        app.update();
    }
    assert!(
        overlay_aims(&mut app).is_empty(),
        "nothing without a camera"
    );
    assert_eq!(unaimed_overlay_roots(&app), 0);

    let first = app.world_mut().spawn(Camera2d).id();
    app.update();
    app.update();
    let aims = overlay_aims(&mut app);
    assert!(aims.len() > 10, "the overlay exists now: {}", aims.len());
    assert!(aims.iter().all(|aim| *aim == Some(first)));

    {
        let mut input = app.world_mut().resource_mut::<SyntheticInput>();
        input.move_cursor(Vec2::new(40.0, 30.0));
        input.press_button(MouseButton::Left);
    }
    app.update();
    let world = app.world_mut();
    let mut rings = world.query_filtered::<Option<&UiTargetCamera>, With<OverlayRing>>();
    let rings: Vec<_> = rings.iter(world).collect();
    assert_eq!(rings.len(), 1, "the press started a ring");
    assert!(rings[0].is_some_and(|aimed| aimed.0 == first));

    // Swap the default UI camera instead of despawning one: this app has no
    // render world to sync a despawn to.
    let second = app
        .world_mut()
        .spawn((
            Camera2d,
            Camera {
                order: 1,
                ..Camera::default()
            },
        ))
        .id();
    app.update();
    app.update();
    let aims = overlay_aims(&mut app);
    assert!(aims.len() > 10);
    assert!(aims.iter().all(|aim| *aim == Some(second)));

    for camera in [first, second] {
        app.world_mut()
            .entity_mut(camera)
            .insert(RenderTarget::None { size: UVec2::ONE });
    }
    app.update();
    app.update();
    assert_eq!(overlay_aims(&mut app).len(), 0);

    app.world_mut()
        .entity_mut(first)
        .insert(RenderTarget::Window(WindowRef::Primary));
    app.update();
    app.update();
    let aims = overlay_aims(&mut app);
    assert!(aims.len() > 10);
    assert!(aims.iter().all(|aim| *aim == Some(first)));

    let roots = &app.world().resource::<AddedRoots>().0;
    assert!(
        roots.iter().any(|root| root.overlay),
        "the overlay was seen"
    );
    assert_eq!(
        unaimed_overlay_roots(&app),
        0,
        "no overlay root was ever added without a UiTargetCamera"
    );
}

#[test]
fn the_default_check_marks_are_ascii_the_bundled_font_can_draw() {
    let theme = OverlayTheme::default();
    for mark in [&theme.pass_mark, &theme.fail_mark, &theme.skipped_mark] {
        assert!(mark.is_ascii(), "{mark:?} would render as an empty box");
    }
}

fn touch_overlay(app: &mut App) -> (Vec<Vec2>, usize) {
    let world = app.world_mut();
    let mut fingers = world.query_filtered::<&Node, With<OverlayFinger>>();
    let positions = fingers
        .iter(world)
        .filter_map(|node| match (node.left, node.top) {
            (Val::Px(left), Val::Px(top)) => Some(Vec2::new(left, top)),
            _ => None,
        })
        .collect();
    let marks = world.query::<&OverlayTouchMark>().iter(world).count();
    (positions, marks)
}

#[test]
fn a_finger_circle_and_marks_come_and_go_with_a_touch_down_and_up_and_the_arrow_stays() {
    let mut app = overlay_app();
    let report = Scenario::new("fingers")
        .setup(spawn_ui)
        .steps([
            Step::touch_down(Target::screen(Vec2::new(300.0, 200.0))),
            Step::wait(1),
        ])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    let (fingers, marks) = touch_overlay(&mut app);
    assert_eq!(fingers.len(), 1, "one finger is down");
    assert_eq!(marks, 1, "a mark where it went down");
    let hidden = {
        let world = app.world_mut();
        world
            .query_filtered::<&Visibility, With<OverlayCursor>>()
            .iter(world)
            .all(|visibility| *visibility == Visibility::Hidden)
    };
    assert!(hidden, "a touch step never shows the mouse arrow");

    let report = Scenario::new("lift")
        .setup(spawn_ui)
        .steps([
            Step::touch_down(Target::screen(Vec2::new(300.0, 200.0))),
            Step::touch_up(),
            Step::wait(1),
        ])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    let (fingers, marks) = touch_overlay(&mut app);
    assert!(
        fingers.is_empty(),
        "the finger circle is gone once it lifts"
    );
    assert!(marks >= 1, "a mark where it lifted");
    for _ in 0..bevy_stagecraft::overlay::TOUCH_MARK_FRAMES {
        app.update();
    }
    assert_eq!(touch_overlay(&mut app).1, 0, "the marks fade away");
}

#[test]
fn each_finger_has_its_own_circle() {
    let mut app = overlay_app();
    let report = Scenario::new("two fingers")
        .setup(spawn_ui)
        .steps([
            Step::touch_down(Target::screen(Vec2::new(300.0, 200.0))),
            Step::touch_down_with(Target::screen(Vec2::new(500.0, 300.0)), 1),
            Step::wait(1),
        ])
        .run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(touch_overlay(&mut app).0.len(), 2);
}

#[derive(Resource, Default)]
struct Rewritten(Vec<(&'static str, Entity)>);

fn note_rewritten<T: Component>(
    changed: Query<Entity, Changed<T>>,
    parents: Query<&ChildOf>,
    roots: Query<(), With<OverlayRoot>>,
    mut rewritten: ResMut<Rewritten>,
) {
    for entity in &changed {
        if roots.contains(entity) || parents.iter_ancestors(entity).any(|up| roots.contains(up)) {
            rewritten.0.push((core::any::type_name::<T>(), entity));
        }
    }
}

fn rewritten_over_frames(app: &mut App, frames: u32) -> Vec<(&'static str, Entity)> {
    app.world_mut().resource_mut::<Rewritten>().0.clear();
    for _ in 0..frames {
        app.update();
    }
    app.world().resource::<Rewritten>().0.clone()
}

#[test]
fn a_paused_scenario_leaves_the_overlay_unchanged_from_frame_to_frame() {
    let mut app = App::new();
    app.add_plugins((
        HeadlessPlugins::default(),
        CursorOverlayPlugin,
        ScenarioPlayerPlugin,
    ))
    .init_resource::<Rewritten>()
    .add_systems(
        Last,
        (
            note_rewritten::<Node>,
            note_rewritten::<Text>,
            note_rewritten::<TextColor>,
            note_rewritten::<BackgroundColor>,
            note_rewritten::<BorderColor>,
            note_rewritten::<ImageNode>,
            note_rewritten::<Visibility>,
        ),
    );
    app.finish();
    app.cleanup();

    spawn_ui(app.world_mut());
    app.update();
    let scenario = Scenario::new("paused").steps([
        Step::caption("Paused"),
        Step::move_to(Target::text("Pause")),
        Step::press(),
        Step::touch_down(Target::screen(Vec2::new(300.0, 200.0))),
        Step::check(Check::resource::<Activations>(".0").eq(0_u32)),
        Step::wait(1),
    ]);
    let mut player = app.world_mut().resource_mut::<ScenarioPlayer>();
    player.pause_before(Some(5));
    player.start(scenario);
    for _ in 0..30 {
        app.update();
    }
    assert!(app.world().resource::<ScenarioPlayer>().halted());

    let button = app
        .world_mut()
        .query_filtered::<Entity, With<Button>>()
        .single(app.world())
        .expect("the app's button");
    app.insert_resource(PickHighlight {
        hovered: Some(button),
        selected: Some(button),
        tag: "the button".to_owned(),
    });
    app.world_mut().write_message(CheckpointTaken {
        number: 1,
        candidates: 2,
    });
    // Long enough for the rings, marks, flash and trail to finish.
    for _ in 0..60 {
        app.update();
    }
    let (fingers, marks) = touch_overlay(&mut app);
    assert_eq!((fingers.len(), marks), (1, 0), "a finger is still down");
    assert!(cursor_position(&mut app).is_some());

    assert_eq!(rewritten_over_frames(&mut app, 5), []);

    "another".clone_into(&mut app.world_mut().resource_mut::<PickHighlight>().tag);
    let tag = app
        .world_mut()
        .query_filtered::<Entity, With<OverlayPickTagText>>()
        .single(app.world())
        .expect("the pick tag");
    assert_eq!(
        rewritten_over_frames(&mut app, 5),
        [(core::any::type_name::<Text>(), tag)],
        "a real change is written once"
    );
}
