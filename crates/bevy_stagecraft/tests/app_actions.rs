#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "tests may panic on a broken setup, and the app under test panics on purpose"
)]

mod common;

use bevy::prelude::*;
use bevy_stagecraft::{
    AppAction, Check, Extension, LoadError, NoiseFilter, Outcome, ReflectAppAction, Registry,
    Scenario, Step, StepView, TargetDescriptions,
};
use common::{failure, load_steps, outcomes};

#[derive(Resource)]
struct Inbox(String);

#[derive(Reflect, Debug, Clone)]
#[reflect(AppAction)]
enum ServerAction {
    ServerSays(String),
    Unreachable,
    Crashes,
    QueuesCrash,
}

impl AppAction for ServerAction {
    fn apply(&self, world: &mut World) -> Result<(), String> {
        match self {
            Self::ServerSays(text) => world.insert_resource(Inbox(text.clone())),
            Self::Unreachable => return Err("the server is down".into()),
            Self::Crashes => panic!("the server blew up"),
            Self::QueuesCrash => world
                .commands()
                .queue(|_: &mut World| panic!("the reply blew up")),
        }
        Ok(())
    }
}

#[derive(Reflect, Debug, Clone)]
#[reflect(AppAction, no_auto_register)]
enum OtherAction {
    Nothing,
}

impl AppAction for OtherAction {
    fn apply(&self, _world: &mut World) -> Result<(), String> {
        Ok(())
    }
}

fn show_inbox(mut commands: Commands, inbox: Option<Res<Inbox>>) {
    if let Some(inbox) = inbox
        && inbox.is_changed()
    {
        commands.spawn(Text::new(inbox.0.clone()));
    }
}

fn run(scenario: &Scenario) -> bevy_stagecraft::ScenarioReport {
    let mut app = scenario.headless_app();
    app.add_systems(Update, show_inbox);
    scenario.run_in(&mut app)
}

#[test]
fn an_action_in_a_file_happens_between_two_steps_and_takes_one_frame() {
    let scenario = Scenario::from_ron(
        "(format_version: 3, name: \"x\", steps: [\
            Check(Not(Shows(\"full\"))),\
            App(ServerSays(\"full\")),\
            Check(Shows(\"full\")),\
        ])",
    )
    .unwrap()
    .setup(|world| {
        world.spawn(Camera2d);
    });
    let report = run(&scenario);
    assert!(report.passed(), "{:?}", report.failures());
    assert_eq!(scenario.script()[1].frames(), 1);
    let with_wait = run(&Scenario::new("x").step(Step::wait(1)));
    let with_action =
        run(&Scenario::new("x").step(Step::app(ServerAction::ServerSays("a".into()))));
    assert_eq!(with_action.frames, with_wait.frames);
}

#[test]
fn an_action_built_in_rust_is_written_inside_app_and_traced() {
    let scenario = Scenario::new("x").step(Step::app(ServerAction::ServerSays("full".into())));
    let ron = scenario.to_ron().unwrap();
    assert!(ron.contains("App(ServerSays(\"full\"))"), "{ron}");
    assert_eq!(
        Scenario::from_ron(&ron).unwrap().to_script(),
        scenario.to_script()
    );

    let (report, trace) = scenario.run_headless_traced();
    assert!(report.passed(), "{:?}", report.failures());
    let view = StepView::new(
        0,
        &report.steps,
        &trace,
        &TargetDescriptions::default(),
        &NoiseFilter::default(),
    )
    .expect("the step's view");
    assert_eq!(view.title, "1. App: ServerSays(\"full\")");
    let (before, after) = (view.before.unwrap(), view.after.unwrap());
    assert!(before.frame < after.frame, "{before:?} {after:?}");
}

#[test]
fn an_action_that_fails_or_panics_fails_its_step_and_stops_the_script() {
    for (action, expected) in [
        (
            ServerAction::Unreachable,
            "the app action `Unreachable` failed: the server is down",
        ),
        (
            ServerAction::Crashes,
            "the app action `Crashes` panicked: the server blew up",
        ),
        (ServerAction::QueuesCrash, "the reply blew up"),
    ] {
        let report = Scenario::new("x")
            .steps([Step::app(action), Step::wait(1)])
            .expect_check(Check::shows("full"))
            .run_headless();
        assert!(report.finished);
        let message = failure(&report, 0);
        assert!(message.contains(expected), "{message}");
        assert_eq!(outcomes(&report)[1], Outcome::Skipped);
        assert_eq!(report.checks[0].outcome, Outcome::Skipped);
    }
}

#[test]
fn an_action_the_app_does_not_have_is_a_load_error_listing_the_ones_it_has() {
    let error = load_steps("App(ServerShouts(\"full\"))", &Registry::default()).unwrap_err();
    let LoadError::BadAppValue {
        extension,
        used_by,
        value,
        variants,
        ..
    } = &error
    else {
        panic!("{error:?}");
    };
    assert_eq!(*extension, Extension::Action);
    assert_eq!(used_by, "step 2");
    assert_eq!(value, "ServerShouts(\"full\")");
    assert_eq!(
        variants,
        &[
            "ServerSays(String)",
            "Unreachable",
            "Crashes",
            "QueuesCrash"
        ]
    );
}

#[test]
fn an_app_has_one_action_type_and_needs_one_to_read_a_file() {
    let none = Registry {
        types: bevy::reflect::TypeRegistryArc::default(),
    };
    let error = load_steps("App(Nothing)", &none).unwrap_err();
    assert_eq!(
        error,
        LoadError::NoAppType {
            extension: Extension::Action,
            used_by: "step 2".into()
        }
    );
    assert!(
        error.to_string().contains("#[reflect(AppAction)]"),
        "{error}"
    );

    let two = Registry::default();
    two.types.write().register::<OtherAction>();
    let several = two.app_type(Extension::Action).unwrap_err();
    assert_eq!(
        several.types,
        ["app_actions::OtherAction", "app_actions::ServerAction"]
    );
}

#[test]
fn an_action_waits_for_no_target_so_it_cannot_be_wrapped() {
    let error = load_steps("Timeout(5, App(Unreachable))", &Registry::default()).unwrap_err();
    assert!(matches!(error, LoadError::Invalid { .. }), "{error:?}");
}
