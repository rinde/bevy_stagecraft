#![allow(
    clippy::panic,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup"
)]

use core::time::Duration;
use std::thread;

use bevy::{
    diagnostic::FrameCount, input_focus::tab_navigation::TabIndex, prelude::*, text::EditableText,
    ui::px, ui_widgets::TextInput,
};
use bevy_stagecraft::{
    Check, FRAME_STEP, Registry, Scenario, ScenarioReport, Step, Target, TargetDescriptions,
    TextMatch, WidgetRole, step_title,
};

/// Longer than a frame, so that a paused run drifts far from the script if anything reads the
/// wall clock.
const PAUSE: Duration = Duration::from_millis(30);
const TOLERANCE: Duration = Duration::from_millis(10);

#[derive(Debug, Clone, Copy)]
struct Click {
    button: PointerButton,
    frame: u32,
    count: u8,
    duration: Duration,
}

#[derive(Resource, Default)]
struct Clicks(Vec<Click>);

fn spawn_pad(world: &mut World) {
    world.init_resource::<Clicks>();
    world.spawn(Camera2d);
    world
        .spawn(Node {
            width: px(100),
            height: px(100),
            ..Node::default()
        })
        .observe(
            |click: On<PointerClick>, frame: Res<FrameCount>, mut clicks: ResMut<Clicks>| {
                clicks.0.push(Click {
                    button: click.button,
                    frame: frame.0,
                    count: click.count,
                    duration: click.duration,
                });
            },
        );
}

fn spawn_field(world: &mut World) {
    world.spawn(Camera2d);
    world.spawn((
        TextInput,
        TabIndex(0),
        EditableText::new(""),
        Node {
            width: px(300),
            height: px(40),
            ..Node::default()
        },
        children![Text::new("Name")],
    ));
}

fn run(scenario: &Scenario, pause: Option<Duration>) -> (ScenarioReport, App) {
    let mut app = scenario.headless_app();
    if let Some(pause) = pause {
        app.add_systems(Last, move || thread::sleep(pause));
    }
    let report = scenario.run_in(&mut app);
    (report, app)
}

fn clicks_of(steps: impl IntoIterator<Item = Step>, pause: Option<Duration>) -> Vec<Click> {
    let scenario = Scenario::new("clicks")
        .setup(spawn_pad)
        .steps([Step::move_to(Target::screen(Vec2::splat(50.0)))])
        .steps(steps);
    let (report, app) = run(&scenario, pause);
    assert!(report.passed(), "{:?}", report.failures());
    app.world().resource::<Clicks>().0.clone()
}

#[test]
fn a_click_is_a_double_click_by_the_frames_since_the_last_one() {
    for (frames_apart, count) in [(28, 2), (30, 2), (31, 1), (32, 1)] {
        for pause in [None, Some(PAUSE)] {
            let clicks = clicks_of(
                [Step::click(), Step::wait(frames_apart - 1), Step::click()],
                pause,
            );
            let [first, second] = clicks[..] else {
                panic!("two clicks, not {clicks:?}");
            };
            assert_eq!(second.frame - first.frame, u32::from(frames_apart));
            assert_eq!(
                second.count, count,
                "{frames_apart} frames apart, pause {pause:?}"
            );
        }
    }
}

#[test]
fn a_press_lasts_as_many_frames_as_the_button_is_held() {
    const HELD: u16 = 60;
    for pause in [None, Some(PAUSE)] {
        let clicks = clicks_of(
            [Step::press(), Step::wait(HELD - 1), Step::release()],
            pause,
        );
        let [click] = clicks[..] else {
            panic!("one click, not {clicks:?}");
        };
        let expected = FRAME_STEP * u32::from(HELD);
        assert!(
            click.duration.abs_diff(expected) < TOLERANCE,
            "{:?} for {expected:?}, pause {pause:?}",
            click.duration
        );
    }
}

#[test]
fn a_double_click_is_two_clicks_the_second_counted_as_double() {
    for (button, pressed) in [
        (MouseButton::Left, PointerButton::Primary),
        (MouseButton::Right, PointerButton::Secondary),
    ] {
        for pause in [None, Some(PAUSE)] {
            let clicks = clicks_of([Step::DoubleClick(button)], pause);
            let seen: Vec<_> = clicks
                .iter()
                .map(|click| (click.button, click.count))
                .collect();
            assert_eq!(seen, [(pressed, 1), (pressed, 2)], "pause {pause:?}");
        }
    }
}

#[test]
fn a_long_press_is_one_click_that_lasts_the_frames_it_says() {
    const HELD: u16 = 40;
    for pause in [None, Some(PAUSE)] {
        let clicks = clicks_of(
            [Step::long_press(Target::screen(Vec2::splat(50.0)), HELD)],
            pause,
        );
        let [click] = clicks[..] else {
            panic!("one click, not {clicks:?}");
        };
        let expected = FRAME_STEP * u32::from(HELD);
        assert_eq!(click.count, 1);
        assert!(
            click.duration.abs_diff(expected) < TOLERANCE,
            "{:?} for {expected:?}, pause {pause:?}",
            click.duration
        );
    }
}

#[test]
fn both_steps_load_from_ron_and_the_trace_words_them() {
    let scenario = Scenario::from_ron_with(
        r#"(format_version: 3, name: "loaded", steps: [
            MoveTo(Screen((50.0, 50.0))),
            DoubleClick(Left),
            LongPress(target: Screen((50.0, 50.0)), frames: 40),
            Force(DoubleClick(Right)),
            Timeout(5, LongPress(target: Screen((50.0, 50.0)), frames: 2)),
        ])"#,
        &Registry::default(),
    )
    .unwrap_or_else(|error| panic!("{error}"))
    .setup(spawn_pad);

    let (report, trace) = scenario.run_headless_traced();

    assert!(report.passed(), "{:?}", report.failures());
    let title = |step| step_title(step, &report.steps, &TargetDescriptions::default());
    let [double, long] = [title(1), title(2)].map(Option::unwrap_or_default);
    assert!(double.contains("Double-click: "), "{double}");
    assert!(
        long.contains("Long press ") && long.contains("(40 frames)"),
        "{long}"
    );
    let found = trace.step(2).map(|step| step.targets.len());
    assert_eq!(found, Some(1));
}

#[test]
fn typing_into_a_field_again_a_second_later_does_not_select_what_it_holds() {
    let field = || Target::role(WidgetRole::TextInput, "Name");
    let scenario = Scenario::new("typed twice").setup(spawn_field).steps([
        Step::type_into("Alpha", field()),
        Step::wait(60),
        Step::type_into("Beta", field()),
        Step::wait(2),
        Step::check(Check::text_of(field(), TextMatch::exact("AlphaBeta"))),
    ]);
    for pause in [None, Some(PAUSE)] {
        let (report, _) = run(&scenario, pause);
        assert!(report.passed(), "pause {pause:?}: {:?}", report.failures());
    }
}
