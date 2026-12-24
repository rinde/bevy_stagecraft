#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    clippy::missing_assert_message,
    reason = "tests may panic on a broken setup"
)]

use bevy::{input::touch::Touches, prelude::*};
use bevy_stagecraft::{
    Modifiers, Scenario, ScenarioPlayer, ScenarioPlayerPlugin, ScenarioReport, Step, Target,
};

const LIMIT: usize = 500;

fn spawn_ui(world: &mut World) {
    world.spawn(Camera2d);
    world.spawn((
        Name::new("Pad"),
        Node {
            width: px(100),
            height: px(50),
            ..Node::default()
        },
    ));
}

fn holding() -> Scenario {
    Scenario::new("holding").setup(spawn_ui).steps([
        Step::move_to(Target::name("Pad")),
        Step::press(),
        Step::Key {
            key: KeyCode::KeyA,
            modifiers: Modifiers::CTRL,
        },
        Step::touch_down(Target::name("Pad")),
    ])
}

/// Stays between its last press and a release that never comes.
fn waiting() -> Scenario {
    holding().steps([Step::wait(u16::MAX)])
}

fn ready_app() -> App {
    let mut app = holding().headless_app();
    Plugin::build(&ScenarioPlayerPlugin, &mut app);
    holding()
        .run_setup(app.world_mut())
        .expect("the setup builds");
    app.update();
    app.update();
    app
}

fn player(app: &mut App) -> Mut<'_, ScenarioPlayer> {
    app.world_mut().resource_mut::<ScenarioPlayer>()
}

fn anything_down(app: &App) -> [bool; 3] {
    let world = app.world();
    [
        world
            .resource::<ButtonInput<MouseButton>>()
            .get_pressed()
            .next()
            .is_some(),
        world
            .resource::<ButtonInput<KeyCode>>()
            .get_pressed()
            .next()
            .is_some(),
        world.resource::<Touches>().iter().next().is_some(),
    ]
}

fn hold_everything(app: &mut App) {
    player(app).start(waiting());
    for _ in 0..LIMIT {
        app.update();
        if anything_down(app) == [true; 3] {
            return;
        }
    }
    panic!("the run never held everything");
}

fn finish(app: &mut App) -> ScenarioReport {
    for _ in 0..LIMIT {
        if !player(app).is_active() {
            return app.world().resource::<ScenarioReport>().clone();
        }
        app.update();
    }
    panic!("the run never finished");
}

#[test]
fn stopping_a_run_releases_what_it_holds() {
    let mut app = ready_app();
    hold_everything(&mut app);
    player(&mut app).stop();
    app.update();
    assert_eq!(anything_down(&app), [false; 3]);
    assert!(app.world().resource::<Touches>().any_just_canceled());
}

#[test]
fn a_replacing_run_begins_after_an_update_that_releases() {
    let mut app = ready_app();
    hold_everything(&mut app);
    player(&mut app).start(Scenario::new("next").setup(spawn_ui).steps([Step::press()]));
    app.update();
    assert_eq!(anything_down(&app), [false; 3]);
    assert_eq!(player(&mut app).steps_started(), 0);
    app.update();
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(buttons.just_pressed(MouseButton::Left));
    let report = finish(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn what_a_finished_run_holds_stays_down_until_the_next_one() {
    let mut app = ready_app();
    player(&mut app).start(holding());
    let report = finish(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    app.update();
    assert_eq!(anything_down(&app), [true; 3]);
    player(&mut app).start(Scenario::new("next").setup(spawn_ui));
    finish(&mut app);
    assert_eq!(anything_down(&app), [false; 3]);
}

#[test]
fn run_in_releases_what_an_earlier_run_held() {
    let mut app = ready_app();
    hold_everything(&mut app);
    let next = Scenario::new("next").setup(spawn_ui).step(Step::wait(1));
    let report = next.run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(anything_down(&app), [false; 3]);
}

#[derive(Resource, Default)]
struct Heard(Vec<&'static str>);

#[derive(Resource)]
struct Shortcut;

/// Acts in the update after the release, as a state change does.
fn hear_release(
    keys: Res<ButtonInput<KeyCode>>,
    pending: Option<Res<Shortcut>>,
    mut heard: ResMut<Heard>,
    mut commands: Commands,
) {
    if pending.is_some() {
        heard.0.push("shortcut");
        commands.remove_resource::<Shortcut>();
    }
    if keys.just_released(KeyCode::KeyA) {
        heard.0.push("released");
        commands.insert_resource(Shortcut);
    }
}

#[test]
fn run_in_releases_what_is_held_before_the_next_setup() {
    let mut app = ready_app();
    app.init_resource::<Heard>()
        .add_systems(Update, hear_release);
    hold_everything(&mut app);
    let next = Scenario::new("next")
        .setup(|world: &mut World| {
            world.resource_mut::<Heard>().0.push("setup");
        })
        .step(Step::wait(1));
    let report = next.run_in(&mut app);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(
        app.world().resource::<Heard>().0,
        ["released", "shortcut", "setup"]
    );
}

#[test]
fn a_panic_on_the_release_fails_run_in() {
    let mut app = ready_app();
    app.add_systems(Update, |keys: Res<ButtonInput<KeyCode>>| {
        assert!(!keys.just_released(KeyCode::KeyA), "the release broke");
    });
    hold_everything(&mut app);
    let report = Scenario::new("next").setup(spawn_ui).run_in(&mut app);
    assert!(
        report
            .setup_failure
            .as_ref()
            .is_some_and(|failure| failure.contains("the release broke")),
        "{report:?}"
    );
}

#[test]
fn a_panic_on_the_release_fails_the_replacing_run() {
    let mut app = ready_app();
    app.add_systems(Update, |buttons: Res<ButtonInput<MouseButton>>| {
        assert!(
            !buttons.just_released(MouseButton::Left),
            "the release broke"
        );
    });
    hold_everything(&mut app);
    player(&mut app).start(Scenario::new("next").setup(spawn_ui));
    let report = finish(&mut app);
    assert!(
        report
            .setup_failure
            .as_ref()
            .is_some_and(|failure| failure.contains("the release broke")),
        "{report:?}"
    );
}
