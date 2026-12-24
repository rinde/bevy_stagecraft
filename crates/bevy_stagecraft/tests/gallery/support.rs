#![allow(unreachable_pub, reason = "shared by the sibling modules")]

use crate::common::*;
use bevy::{
    app::AppExit,
    input::{
        ButtonState,
        keyboard::{Key, KeyCode, KeyboardInput, NativeKey},
        mouse::{AccumulatedMouseMotion, MouseButtonInput, MouseScrollUnit, MouseWheel},
        touch::TouchPhase,
    },
    prelude::*,
    ui::InteractionDisabled,
    ui::px,
    ui_widgets::{Activate, Button},
    window::PrimaryWindow,
};
use bevy_stagecraft::{
    AppSetup, Check, FRAME_STEP, Gallery, GalleryAction, GalleryEntry, GalleryPlugin, GalleryState,
    HeadlessPlugins, Probe, ReflectAppSetup, Registry, Scenario, ScenariosWindow, Step, Target,
    Variant, gallery::PacedUpdate, player::ScenarioReport,
};

#[derive(Resource, Default, Reflect)]
#[reflect(Resource)]
pub struct Count(pub u32);

#[derive(Resource, Default)]
pub struct Resets(pub u32);

#[derive(Component)]
pub struct AppRoot;

#[derive(Resource, Default)]
pub struct SeenPresses(pub u32);

#[derive(Resource, Default)]
pub struct SeenCursor(pub Option<Vec2>);

pub fn spawn_app(world: &mut World) {
    for (label, left) in [("Add", 100), ("Restart", 300)] {
        world
            .spawn((
                AppRoot,
                Button,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(left),
                    top: px(100),
                    width: px(120),
                    height: px(60),
                    ..Node::default()
                },
                BackgroundColor(Color::WHITE),
                children![Text::new(label)],
            ))
            .observe(|_: On<Activate>, mut count: ResMut<Count>| count.0 += 1);
    }
}

pub fn reset_app(world: &mut World) {
    let roots: Vec<Entity> = world
        .query_filtered::<Entity, With<AppRoot>>()
        .iter(world)
        .collect();
    for root in roots {
        world.despawn(root);
    }
    world.insert_resource(Count(0));
    world.resource_mut::<Resets>().0 += 1;
}

pub fn adds(times: u32) -> Scenario {
    let mut steps = vec![Step::glide(Target::text("Add"), 10)];
    for _ in 0..times {
        steps.push(Step::click());
        steps.push(Step::wait(2));
    }
    steps.push(Step::check(Check::resource::<Count>(".0").eq(times)));
    Scenario::new(format!("add {times}"))
        .setup(spawn_app)
        .window_size(640, 480)
        .steps(steps)
        .expect_check(Check::resource::<Count>(".0").eq(times))
}

pub fn spawn_form(world: &mut World) {
    spawn_app(world);
    world.spawn((
        AppRoot,
        Button,
        InteractionDisabled,
        Node {
            position_type: PositionType::Absolute,
            left: px(100),
            top: px(250),
            width: px(120),
            height: px(60),
            ..Node::default()
        },
        BackgroundColor(Color::WHITE),
        children![Text::new("Save")],
    ));
}

#[derive(Reflect, Debug, Clone, PartialEq, Eq)]
#[reflect(AppSetup)]
pub enum GallerySetup {
    Counted { count: u32, form: bool },
    Lost,
}

#[derive(Resource)]
pub struct CaptureFails;

#[derive(Resource)]
pub struct CaptureNothing;

impl AppSetup for GallerySetup {
    fn build(&self, world: &mut World) -> Result<(), String> {
        let Self::Counted { count, form } = self else {
            return Err("the save is gone".into());
        };
        world.spawn(Camera2d);
        world.insert_resource(Count(*count));
        if *form {
            spawn_form(world);
        } else {
            spawn_app(world);
        }
        Ok(())
    }

    fn capture(
        world: &mut World,
        _dir: &std::path::Path,
        _stem: &str,
    ) -> Result<Option<Self>, String> {
        if world.contains_resource::<CaptureFails>() {
            return Err("no way to save this app".into());
        }
        if world.contains_resource::<CaptureNothing>() {
            return Ok(None);
        }
        Ok(Some(Self::Counted {
            count: world.get_resource::<Count>().map_or(0, |count| count.0),
            form: Probe::new(world).has_text("Save"),
        }))
    }
}

pub fn form() -> Scenario {
    Scenario::new("form")
        .setup(spawn_form)
        .window_size(640, 480)
        .steps([Step::wait(5)])
}

pub fn restart_the_app_button() -> Scenario {
    Scenario::new("restart button")
        .setup(spawn_app)
        .steps([Step::glide(Target::text("Restart"), 5), Step::click()])
        .expect_check(Check::resource::<Count>(".0").eq(1_u32))
}

pub const FORM: usize = 3;

pub fn gallery() -> Gallery {
    Gallery::new()
        .group(
            "Counting",
            [
                GalleryEntry::new(adds(2)).described("Two clicks"),
                GalleryEntry::new(adds(3)),
            ],
        )
        .group("Names", [restart_the_app_button()])
        .group("Forms", [form()])
}

pub fn app_with(plugin: GalleryPlugin) -> App {
    app_on(HeadlessPlugins::default(), plugin)
}

pub fn app_on(headless: HeadlessPlugins, plugin: GalleryPlugin) -> App {
    let mut app = App::new();
    app.add_plugins((headless, plugin))
        // One script frame per update, however fast the machine updates.
        .insert_resource(PacedUpdate(FRAME_STEP))
        .init_resource::<Count>()
        .init_resource::<Resets>()
        .init_resource::<SeenCursor>()
        // Headless apps have no render world to sync a despawned camera to:
        // the reset hook must not despawn cameras.
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .add_systems(
            Update,
            |windows: Query<&Window, With<PrimaryWindow>>, mut seen: ResMut<SeenCursor>| {
                seen.0 = windows.iter().next().and_then(Window::cursor_position);
            },
        );
    app.finish();
    app.cleanup();
    app.update();
    app
}

pub fn gallery_app() -> App {
    app_with(
        GalleryPlugin::new(gallery())
            .with_reset(reset_app)
            .with_loop_pause(2),
    )
}

pub fn ask(app: &mut App, action: GalleryAction) {
    app.world_mut()
        .resource_mut::<GalleryState>()
        .request(action);
    app.update();
}

pub fn pick_button(app: &mut App, text: &str) {
    ask(app, GalleryAction::TogglePick);
    assert!(
        app.world().resource::<GalleryState>().is_picking(),
        "pick mode is on"
    );
    let window = primary(app);
    let at = button_center(app, text);
    move_in(app, window, at);
    app.update();
    app.update();
    click_in(app, window);
    app.update();
}

pub fn run_until(app: &mut App, limit: usize, done: impl Fn(&World) -> bool) {
    for _ in 0..limit {
        if done(app.world()) {
            return;
        }
        app.update();
    }
    assert!(done(app.world()), "gave up after {limit} updates");
}

/// Whether the button that says `text` has the border of one that is on.
pub fn bordered(app: &mut App, text: &str) -> bool {
    let button = button_entity(app, text);
    has_border(app, button)
}

pub fn has_border(app: &App, button: Entity) -> bool {
    let world = app.world();
    let node = world.get::<Node>(button).expect("a button");
    let color = world.get::<BorderColor>(button);
    node.border != UiRect::ZERO && color.is_some_and(|color| !color.is_fully_transparent())
}

pub fn finished(world: &World) -> bool {
    world.resource::<ScenarioReport>().finished
}

pub fn count(world: &World) -> u32 {
    world.resource::<Count>().0
}

pub fn frames(world: &World) -> u32 {
    world.resource::<ScenarioReport>().frames
}

pub fn scenarios_window(app: &mut App) -> Entity {
    app.world_mut()
        .query_filtered::<Entity, With<ScenariosWindow>>()
        .single(app.world())
        .expect("a Scenarios window")
}

pub fn press_key_in(app: &mut App, window: Entity, key_code: KeyCode) {
    let input = KeyboardInput {
        key_code,
        logical_key: Key::Unidentified(NativeKey::Unidentified),
        state: ButtonState::Pressed,
        text: None,
        repeat: false,
        window,
    };
    write_window_input(app, input);
}

pub fn type_text(app: &mut App, window: Entity, text: &str) {
    for character in text.chars() {
        let input = KeyboardInput {
            key_code: KeyCode::KeyA,
            logical_key: Key::Character(character.to_string().into()),
            state: ButtonState::Pressed,
            text: Some(character.to_string().into()),
            repeat: false,
            window,
        };
        write_window_input(app, input);
        app.update();
    }
}

#[derive(Resource, Default)]
pub struct SummedMotion(pub Vec2);

pub fn summing_motion_app() -> App {
    let mut app = gallery_app();
    app.init_resource::<SummedMotion>().add_systems(
        Update,
        |motion: Res<AccumulatedMouseMotion>, mut summed: ResMut<SummedMotion>| {
            summed.0 += motion.delta;
        },
    );
    app
}

pub fn summed_motion(app: &App) -> Vec2 {
    app.world().resource::<SummedMotion>().0
}

pub fn play_summing_motion(app: &mut App) -> Vec2 {
    app.world_mut().resource_mut::<SummedMotion>().0 = Vec2::ZERO;
    ask(app, GalleryAction::Select(0));
    run_until(app, 400, finished);
    summed_motion(app)
}

pub fn real_wheel_down(app: &mut App, window: Entity) {
    real_wheel(app, window, -1.0);
}

pub fn real_wheel(app: &mut App, window: Entity, lines: f32) {
    let turn = MouseWheel {
        unit: MouseScrollUnit::Line,
        x: 0.0,
        y: lines,
        phase: TouchPhase::Moved,
        window,
    };
    write_window_input(app, turn);
    app.update();
}

pub fn count_presses(mut reader: MessageReader<MouseButtonInput>, mut seen: ResMut<SeenPresses>) {
    seen.0 += u32::try_from(reader.read().count()).unwrap_or(u32::MAX);
}

pub fn recording_app(dir: &std::path::Path) -> App {
    app_with(
        GalleryPlugin::new(gallery())
            .with_reset(reset_app)
            .with_export_dir(dir),
    )
}

pub fn exit_asked(app: &App) -> Option<AppExit> {
    app.world()
        .resource::<Messages<AppExit>>()
        .iter_current_update_messages()
        .next()
        .cloned()
}

pub fn update_until_exit(app: &mut App) -> Option<AppExit> {
    for _ in 0..4_000 {
        if let Some(exit) = exit_asked(app) {
            return Some(exit);
        }
        app.update();
    }
    None
}

pub fn run_all(scenarios: impl IntoIterator<Item = Scenario>) -> (App, AppExit) {
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", scenarios))
            .with_reset(reset_app)
            .with_run_all(),
    );
    let exit = update_until_exit(&mut app).expect("the run ends");
    (app, exit)
}

pub fn text_of(app: &App, entity: Entity) -> String {
    app.world()
        .get::<Text>(entity)
        .expect("still there")
        .0
        .clone()
}

pub fn texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect()
}

pub fn shows(app: &mut App, wanted: &str) -> bool {
    texts(app).iter().any(|text| text == wanted)
}

pub fn default_and_large() -> [Variant; 2] {
    [
        Variant::default(),
        Variant::new("large").window_size(800, 600),
    ]
}

pub fn variant_app(scenarios: impl IntoIterator<Item = Scenario>, variants: [Variant; 2]) -> App {
    app_with(
        GalleryPlugin::new(Gallery::new().group("All", scenarios).variants(variants))
            .with_reset(reset_app)
            .with_loop_pause(2),
    )
}

/// The exit and the status line of a run-all that is expected to end by itself.
pub fn run_to_exit(plugin: GalleryPlugin) -> (AppExit, String) {
    let mut app = app_with(plugin.with_reset(reset_app).with_run_all());
    let exit = update_until_exit(&mut app).expect("the run ends");
    let status = app.world().resource::<GalleryState>().status().to_owned();
    (exit, status)
}

pub fn settle(app: &mut App) {
    for _ in 0..6 {
        app.update();
    }
}

pub fn scenario_dir(name: &str) -> TestDir {
    TestDir::new(&format!("gallery-{name}"))
}

pub fn watching_app(dir: &std::path::Path) -> App {
    app_with(
        GalleryPlugin::new(Gallery::new().directory("Files", dir, &Registry::default()))
            .with_reset(reset_app)
            .with_loop_pause(2),
    )
}

pub fn let_the_gallery_look(app: &mut App) {
    for _ in 0..bevy_stagecraft::gallery::WATCH_INTERVAL {
        app.update();
    }
}
