#![allow(
    dead_code,
    unreachable_pub,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    reason = "each test target uses some of this, and may panic on a broken setup"
)]

#[path = "../../src/test_dir.rs"]
mod test_dir;

use std::{
    fs, io,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use bevy::{
    ecs::{
        intern::Interned,
        schedule::{ScheduleLabel, SingleThreadedExecutor},
    },
    input::{
        ButtonState,
        keyboard::{Key, KeyCode, KeyboardInput},
        mouse::MouseButtonInput,
        touch::{TouchInput, TouchPhase},
    },
    log::{tracing, tracing_subscriber},
    prelude::*,
    ui::{ComputedNode, UiGlobalTransform, px},
    ui_widgets::{Activate, Button},
    window::{CursorMoved, PrimaryWindow, WindowEvent, WindowResized},
};
use bevy_stagecraft::{
    HeadlessPlugins, LoadError, Outcome, Registry, Scenario, ScenarioReport, Script, Step, Target,
    Variant,
};
#[allow(
    unused_imports,
    clippy::allow_attributes,
    reason = "not every test target uses TestDir, so `expect` would be unfulfilled in those that do"
)]
pub use test_dir::TestDir;

#[derive(Resource, Default, Reflect)]
#[reflect(Resource)]
pub struct Activations(pub u32);

pub fn spawn_ui(world: &mut World) {
    world.init_resource::<Activations>();
    world.spawn(Camera2d);
    world
        .spawn((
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
            children![Text::new("Pause")],
        ))
        .observe(|_: On<Activate>, mut count: ResMut<Activations>| count.0 += 1);
}

pub const SHUFFLE_SEEDS: [u64; 4] = [1, 2, 3, 0x5eed_cafe];

pub fn shuffled_schedules() -> [(&'static str, Interned<dyn ScheduleLabel>); 4] {
    [
        ("PreUpdate", PreUpdate.intern()),
        ("Update", Update.intern()),
        ("PostUpdate", PostUpdate.intern()),
        ("Last", Last.intern()),
    ]
}

pub fn shuffle(app: &mut App, schedule: Interned<dyn ScheduleLabel>, seed: u64) {
    app.edit_schedule(schedule, |schedule| {
        let mut settings = schedule.get_build_settings();
        settings.shuffle_seed = Some(seed);
        schedule.set_build_settings(settings);
        schedule.set_executor(SingleThreadedExecutor::new());
    });
}

pub fn count_activation(_: On<Activate>, mut activations: ResMut<Activations>) {
    activations.0 += 1;
}

pub fn headless_app() -> App {
    let mut app = App::new();
    app.add_plugins(HeadlessPlugins::default());
    app.finish();
    app.cleanup();
    app
}

pub fn dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    // A test that failed may have left a file here, and `remove_dir_all` leaves a file.
    drop(fs::remove_file(&dir));
    drop(fs::remove_dir_all(&dir));
    dir
}

pub fn only_scenario_in(dir: &std::path::Path) -> PathBuf {
    let mut files = bevy_stagecraft::ron_files(dir).expect("the directory is read");
    assert_eq!(files.len(), 1, "{files:?}");
    files.remove(0)
}

pub fn play(scenario: &Scenario) -> (ScenarioReport, u32) {
    let mut app = scenario.headless_app();
    let report = scenario.run_in(&mut app);
    let activations = app.world().get_resource::<Activations>().map_or(0, |a| a.0);
    (report, activations)
}

pub fn play_file(path: &std::path::Path, setup: fn(&mut World), mut app: App) -> ScenarioReport {
    let text = fs::read_to_string(path).expect("the file was written");
    let script = Script::from_ron(&text).expect("the file reads back");
    let scenario = Scenario::from_script(script, &Registry::default())
        .expect("every suggested check loads")
        .setup(setup);
    app.finish();
    app.cleanup();
    scenario.run_in(&mut app)
}

pub fn play_in_variant(scenario: &Scenario, variant: &Variant) -> ScenarioReport {
    variant
        .apply(scenario)
        .expect("the variant applies")
        .run_headless()
}

/// A version 3 script of `steps`, after one wait.
pub fn load_steps(steps: &str, registry: &Registry) -> Result<Scenario, LoadError> {
    Scenario::from_ron_with(
        &format!("(format_version: 3, name: \"x\", steps: [Wait(1), {steps}])"),
        registry,
    )
}

pub fn registry_of(app: &App) -> Registry {
    Registry::default().with_types_of(app.world())
}

pub fn outcomes(report: &ScenarioReport) -> Vec<Outcome> {
    report
        .steps
        .iter()
        .map(|record| record.outcome.clone())
        .collect()
}

pub fn failure(report: &ScenarioReport, index: usize) -> String {
    match &report.steps[index].outcome {
        Outcome::Fail(message) => message.clone(),
        other => panic!("step {index} should fail, but: {other:?}"),
    }
}

pub const fn click(target: Target) -> [Step; 3] {
    [Step::move_to(target), Step::click(), Step::wait(1)]
}

pub fn labeled_button(label: &str) -> impl Bundle {
    (
        Button,
        Node {
            width: px(120),
            height: px(30),
            ..Node::default()
        },
        children![Text::new(label)],
    )
}

pub fn center(app: &App, entity: Entity) -> Vec2 {
    let world = app.world();
    let node = world.get::<ComputedNode>(entity).expect("laid out");
    let transform = world.get::<UiGlobalTransform>(entity).expect("positioned");
    transform.affine().translation * node.inverse_scale_factor
}

pub fn text_node(app: &mut App, text: &str) -> Entity {
    let world = app.world_mut();
    world
        .query::<(Entity, &Text)>()
        .iter(world)
        .find(|(_, shown)| shown.0 == text)
        .expect("a node shows the text")
        .0
}

pub fn button_entity(app: &mut App, text: &str) -> Entity {
    let label = text_node(app, text);
    app.world()
        .get::<ChildOf>(label)
        .expect("a button")
        .parent()
}

pub fn button_center(app: &mut App, text: &str) -> Vec2 {
    let button = button_entity(app, text);
    center(app, button)
}

pub fn primary(app: &mut App) -> Entity {
    app.world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(app.world())
        .expect("a primary window")
}

/// Writes `message` both ways winit does: by itself and as a [`WindowEvent`].
pub fn write_window_input<M: Message + Clone>(app: &mut App, message: M)
where
    WindowEvent: From<M>,
{
    app.world_mut()
        .write_message(WindowEvent::from(message.clone()));
    app.world_mut().write_message(message);
}

/// Moves the real cursor over `window`, without updating the app.
pub fn move_in(app: &mut App, window: Entity, position: Vec2) {
    if let Some(mut window) = app.world_mut().get_mut::<Window>(window) {
        window.set_cursor_position(Some(position));
    }
    let moved = CursorMoved {
        window,
        position,
        delta: None,
    };
    write_window_input(app, moved);
}

pub fn button_in(app: &mut App, window: Entity, state: ButtonState) {
    let input = MouseButtonInput {
        button: MouseButton::Left,
        state,
        window,
    };
    write_window_input(app, input);
    app.update();
}

pub fn click_in(app: &mut App, window: Entity) {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        button_in(app, window, state);
    }
}

pub fn real_move(app: &mut App, position: Vec2) {
    let window = primary(app);
    move_in(app, window, position);
    app.update();
}

pub fn real_button(app: &mut App, state: ButtonState) {
    let window = primary(app);
    button_in(app, window, state);
}

pub fn real_click(app: &mut App) {
    let window = primary(app);
    click_in(app, window);
}

pub fn real_key(app: &mut App, key_code: KeyCode, logical_key: Key, state: ButtonState) {
    let window = primary(app);
    let text = match (&logical_key, state) {
        (Key::Character(text), ButtonState::Pressed) => Some(text.clone()),
        _ => None,
    };
    let input = KeyboardInput {
        key_code,
        logical_key,
        state,
        text,
        repeat: false,
        window,
    };
    write_window_input(app, input);
    app.update();
}

pub fn real_touch(app: &mut App, phase: TouchPhase, position: Vec2) {
    let window = primary(app);
    let input = TouchInput {
        phase,
        position,
        window,
        force: None,
        id: 7,
    };
    write_window_input(app, input);
    app.update();
}

pub fn srgb8(color: Color) -> [u8; 3] {
    let [red, green, blue, _] = color.to_srgba().to_u8_array();
    [red, green, blue]
}

pub fn near(pixel: [u8; 4], wanted: [u8; 3]) -> bool {
    pixel
        .iter()
        .zip(wanted)
        .all(|(have, want)| have.abs_diff(want) <= 6)
}

#[derive(Clone, Default)]
struct Logged(Arc<Mutex<Vec<u8>>>);

impl io::Write for Logged {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("the log").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What this thread logs while `run` runs.
pub fn logged_during(run: impl FnOnce()) -> String {
    let logged = Logged::default();
    let writer = logged.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, run);
    String::from_utf8_lossy(&logged.0.lock().expect("the log")).into_owned()
}

/// Gives the primary window a new logical size as winit does, without updating the app.
pub fn resize_window(app: &mut App, width: u32, height: u32) {
    let entity = primary(app);
    let mut window = app.world_mut().get_mut::<Window>(entity).expect("window");
    let scale = window.resolution.scale_factor();
    let physical = (UVec2::new(width, height).as_vec2() * scale)
        .round()
        .as_uvec2();
    window
        .resolution
        .set_physical_resolution(physical.x, physical.y);
    let (width, height) = (window.width(), window.height());
    write_window_input(
        app,
        WindowResized {
            window: entity,
            width,
            height,
        },
    );
}
