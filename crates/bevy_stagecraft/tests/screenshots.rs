#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "tests may panic on a broken setup"
)]

mod common;

use core::time::Duration;
use std::{fs, path::Path};

use bevy::{camera::Viewport, prelude::*};
use bevy_stagecraft::{
    Check, FRAME_STEP, Recorder, RecorderPlugins, Scenario, ScreenshotSettings, Step, Target,
};
use common::{dir, near, srgb8};

fn solid_colors(dir: &Path, inner: Color) -> Scenario {
    Scenario::new("Solid colors")
        .window_size(320, 240)
        .with_base_dir(dir)
        .setup(move |world| {
            world.spawn(Camera2d);
            world
                .spawn((
                    Node {
                        width: percent(100),
                        height: percent(100),
                        ..Node::default()
                    },
                    BackgroundColor(Color::srgb_u8(200, 40, 40)),
                ))
                .with_child((
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(100),
                        top: px(25),
                        width: px(100),
                        height: px(50),
                        ..Node::default()
                    },
                    BackgroundColor(inner),
                ));
        })
        .steps([
            Step::move_to(Target::screen(Vec2::new(150.0, 50.0))),
            Step::check(Check::screenshot("home")),
        ])
}

fn recorder_app(update: bool) -> App {
    let mut app = App::new();
    app.add_plugins(RecorderPlugins::default().with_window_size(320, 240));
    app.insert_resource(ScreenshotSettings { update });
    app.finish();
    app.cleanup();
    app
}

#[test]
fn a_screenshot_check_is_skipped_in_a_plain_headless_run() {
    let dir = dir("screenshots-headless");
    let report = solid_colors(&dir, Color::WHITE).run_headless();
    assert!(report.passed(), "failures: {:?}", report.failures());
    assert_eq!(report.screenshots.len(), 0);
    assert!(!dir.exists(), "nothing is written without a renderer");
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_screenshot_check_compares_with_its_baseline_and_writes_a_diff_on_a_change() {
    let dir = dir("recorder-screenshot-check");
    let blue = Color::srgb_u8(30, 60, 220);
    let baseline = dir.join("solid-colors/home.png");

    let first = solid_colors(&dir, blue).run_in(&mut recorder_app(false));
    assert!(!first.passed(), "a missing baseline fails the first run");
    assert!(baseline.exists(), "the picture is kept as the baseline");

    // The overlay's cursor is out of the picture: its tip is on the inner node.
    let picture = image::open(&baseline).expect("the baseline").to_rgba8();
    assert_eq!(picture.dimensions(), (320, 240));
    assert!(
        near(picture.get_pixel(150, 50).0, srgb8(blue)),
        "the overlay is hidden from the picture: {:?}",
        picture.get_pixel(150, 50)
    );
    assert!(near(picture.get_pixel(5, 5).0, [200, 40, 40]));

    let second = solid_colors(&dir, blue).run_in(&mut recorder_app(false));
    assert!(second.passed(), "failures: {:?}", second.failures());

    let green = Color::srgb_u8(30, 200, 60);
    let changed = solid_colors(&dir, green).run_in(&mut recorder_app(false));
    assert!(!changed.passed());
    let actual = dir.join("solid-colors/.diagnostics/home.actual.png");
    let diff = dir.join("solid-colors/.diagnostics/home.diff.png");
    assert!(actual.exists() && diff.exists(), "{:?}", changed.failures());
    let diff_picture = image::open(&diff).expect("the diff").to_rgba8();
    assert_eq!(diff_picture.get_pixel(150, 50).0, [255, 0, 255, 255]);
    assert_ne!(diff_picture.get_pixel(5, 5).0, [255, 0, 255, 255]);

    let updated = solid_colors(&dir, green).run_in(&mut recorder_app(true));
    assert!(updated.passed(), "failures: {:?}", updated.failures());
    let after = solid_colors(&dir, green).run_in(&mut recorder_app(false));
    assert!(after.passed(), "failures: {:?}", after.failures());
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_screenshot_of_a_node_under_an_offset_viewport_is_cropped_where_it_is_drawn() {
    let dir = dir("recorder-screenshot-viewport");
    let blue = Color::srgb_u8(30, 60, 220);
    let scenario = Scenario::new("Viewport")
        .window_size(320, 240)
        .with_base_dir(&dir)
        .setup(move |world| {
            world.spawn((
                Camera2d,
                Camera {
                    viewport: Some(Viewport {
                        physical_position: UVec2::new(120, 80),
                        physical_size: UVec2::new(200, 160),
                        ..Viewport::default()
                    }),
                    ..Camera::default()
                },
            ));
            world.spawn((
                Name::new("Box"),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(20),
                    top: px(10),
                    width: px(60),
                    height: px(40),
                    ..Node::default()
                },
                BackgroundColor(blue),
            ));
        })
        .step(Step::check(Check::screenshot_of(
            "box",
            Target::name("Box"),
        )));

    let report = scenario.run_in(&mut recorder_app(false));

    let picture = image::open(dir.join("viewport/box.png"))
        .unwrap_or_else(|error| panic!("{error}: {:?}", report.failures()))
        .to_rgba8();
    assert_eq!(picture.dimensions(), (60, 40));
    assert!(
        picture.pixels().all(|pixel| near(pixel.0, srgb8(blue))),
        "the crop holds only the node"
    );
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_the_index_shows_the_pictures_of_a_screenshot_mismatch() {
    let dir = dir("recorder-screenshot-index");
    let baselines = dir.join("baselines");
    let blue = Color::srgb_u8(30, 60, 220);
    let _ = solid_colors(&baselines, blue).run_in(&mut recorder_app(false));
    let out = dir.join("out");
    Recorder::new(|_app| {})
        .scenario(solid_colors(&baselines, Color::srgb_u8(30, 200, 60)))
        .record(&out)
        .expect("recording works");
    let index = fs::read_to_string(out.join("index.html")).expect("the index");
    assert!(
        index.contains("<img src=\"solid-colors/snapshots/home.diff.png\""),
        "{index}"
    );
    assert!(
        index.contains("5000 of 76800 pixels differ (tolerance: color 2, 0% of pixels)"),
        "{index}"
    );
    assert!(out.join("solid-colors/snapshots/home.diff.png").exists());
    assert!(out.join("solid-colors/snapshots/home.actual.png").exists());
    assert!(
        out.join("solid-colors/snapshots/home.baseline.png")
            .exists()
    );
    let text = fs::read_to_string(out.join("report.json")).expect("the report");
    let report: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(
        report["scenarios"][0]["pictures"]["screenshots"],
        serde_json::json!([
            "solid-colors/snapshots/home.baseline.png",
            "solid-colors/snapshots/home.actual.png",
            "solid-colors/snapshots/home.diff.png",
        ])
    );
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_keeping_only_failures_keeps_a_new_baseline_and_drops_a_match() {
    let dir = dir("recorder-screenshot-keep-only-failed");
    let baselines = dir.join("baselines");
    let out = dir.join("out");
    let recorder = Recorder::new(|_app| {}).keep_only_failed().scenario(
        solid_colors(&baselines, Color::srgb_u8(30, 60, 220)).should_fail("no baseline yet"),
    );

    let first = recorder.record(&out).expect("recording works");
    assert!(!first.any_failed(), "the failure was expected");
    assert!(baselines.join("solid-colors/home.png").exists());
    assert!(
        out.join("solid-colors/snapshots/home.baseline.png")
            .exists()
    );

    let second = dir.join("second");
    let matched = recorder.record(&second).expect("recording works");
    assert!(matched.any_failed(), "it passed although it should fail");
    assert!(second.join("solid-colors").exists());

    let third = dir.join("third");
    let passed = Recorder::new(|_app| {})
        .keep_only_failed()
        .scenario(solid_colors(&baselines, Color::srgb_u8(30, 60, 220)))
        .record(&third)
        .expect("recording works");
    assert!(!passed.any_failed());
    assert!(!third.join("solid-colors").exists());

    fs::remove_file(baselines.join("solid-colors/home.png")).expect("the baseline is there");
    let fourth = dir.join("fourth");
    let updated = Recorder::new(|app| {
        app.insert_resource(ScreenshotSettings { update: true });
    })
    .keep_only_failed()
    .scenario(solid_colors(&baselines, Color::srgb_u8(30, 60, 220)))
    .record(&fourth)
    .expect("recording works");
    assert!(!updated.any_failed());
    assert!(
        fourth
            .join("solid-colors/snapshots/home.baseline.png")
            .exists()
    );
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_scenarios_with_one_name_neither_read_nor_write_a_baseline() {
    let dir = dir("recorder-screenshot-shared-name");
    for update in [false, true] {
        let recording = Recorder::new(move |app| {
            app.insert_resource(ScreenshotSettings { update });
        })
        .grouped("Blue", solid_colors(&dir, Color::srgb_u8(30, 60, 220)))
        .grouped("White", solid_colors(&dir, Color::WHITE))
        .record(dir.join("out"))
        .expect("recording works");

        for scenario in &recording.scenarios {
            let failures = scenario.failures().join("\n");
            assert!(
                failures.contains("2 scenarios are named `Solid colors`")
                    && failures.contains("in the groups `Blue`, `White`"),
                "update {update}: {failures}"
            );
        }
        assert!(
            !dir.join("solid-colors").exists(),
            "update {update}: nothing is written beside the recording"
        );
    }
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_scenarios_with_one_name_and_no_screenshot_pass() {
    let checked = Recorder::new(|_app| {})
        .scenario(Scenario::new("Recording").step(Step::Wait(1)))
        .scenario(Scenario::new("Recording").step(Step::Wait(1)))
        .check()
        .expect("checking works");

    assert!(!checked.any_failed(), "{:?}", checked.scenarios);
}

#[derive(Resource, Default)]
struct Clicks(Vec<(u8, Duration)>);

fn clicks_around_screenshots(dir: &Path) -> Scenario {
    Scenario::new("Clicks around screenshots")
        .window_size(320, 240)
        .with_base_dir(dir)
        .setup(|world| {
            world.init_resource::<Clicks>();
            world.spawn(Camera2d);
            world
                .spawn(Node {
                    width: px(100),
                    height: px(100),
                    ..Node::default()
                })
                .observe(
                    |click: On<PointerClick>, time: Res<Time>, mut clicks: ResMut<Clicks>| {
                        clicks.0.push((click.count, time.elapsed()));
                    },
                );
        })
        .steps([
            Step::move_to(Target::screen(Vec2::splat(50.0))),
            Step::click(),
            // With the click's and the checks' own frames, just inside the double-click interval.
            Step::wait(27),
            Step::check(Check::screenshot("first")),
            Step::check(Check::screenshot("second")),
            Step::click(),
        ])
}

fn second_click(app: &App) -> (u8, Duration) {
    match app
        .world()
        .get_resource::<Clicks>()
        .map(|clicks| clicks.0.as_slice())
    {
        Some([(_, first), (count, second)]) => (*count, second.saturating_sub(*first)),
        clicks => panic!("expected two clicks, got {clicks:?}"),
    }
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_waiting_for_a_picture_passes_no_app_time_and_ages_no_click() {
    let dir = dir("recorder-screenshot-clock");
    let scenario = clicks_around_screenshots(&dir);
    let mut headless = scenario.headless_app();
    let report = scenario.run_in(&mut headless);
    assert!(report.passed(), "failures: {:?}", report.failures());

    // The first run writes the baselines.
    let _ = scenario.run_in(&mut recorder_app(false));
    let mut recorded = recorder_app(false);
    let played = scenario.run_in(&mut recorded);
    assert!(played.passed(), "failures: {:?}", played.failures());
    assert!(
        played.frames > report.frames,
        "the recorder waited for the pictures"
    );
    assert_eq!(second_click(&headless).0, 2);
    assert_eq!(second_click(&recorded), second_click(&headless));
}

/// The app time of each update that saw the key down.
#[derive(Resource, Default)]
struct Held(Vec<Duration>);

fn held_after_a_screenshot(dir: &Path) -> Scenario {
    Scenario::new("Held after a screenshot")
        .window_size(320, 240)
        .with_base_dir(dir)
        .setup(|world| {
            world.init_resource::<Held>();
            world.spawn(Camera2d);
        })
        .steps([
            Step::wait(2),
            Step::check(Check::screenshot("before")),
            Step::Key {
                key: KeyCode::Space,
                modifiers: default(),
            },
            Step::wait(3),
            Step::KeyUp {
                key: KeyCode::Space,
                modifiers: default(),
            },
        ])
}

fn held(scenario: &Scenario, mut app: App) -> Vec<Duration> {
    app.add_systems(
        Update,
        |keys: Res<ButtonInput<KeyCode>>, time: Res<Time>, held: Option<ResMut<Held>>| {
            if keys.pressed(KeyCode::Space)
                && let Some(mut held) = held
            {
                held.0.push(time.delta());
            }
        },
    );
    let report = scenario.run_in(&mut app);
    assert!(report.passed(), "failures: {:?}", report.failures());
    app.world()
        .get_resource::<Held>()
        .map_or_else(Vec::new, |held| held.0.clone())
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_input_after_a_screenshot_check_gets_the_same_app_time_as_headless() {
    let dir = dir("recorder-screenshot-held");
    let scenario = held_after_a_screenshot(&dir);
    let headless = held(&scenario, scenario.headless_app());
    assert!(!headless.is_empty() && headless.iter().all(|delta| *delta == FRAME_STEP));

    // The first run writes the baseline.
    let _ = scenario.run_in(&mut recorder_app(false));
    assert_eq!(held(&scenario, recorder_app(false)), headless);
}

fn missing_within_ten_frames() -> Check {
    Check::Within(10, Box::new(Check::Visible(Target::name("Missing"))))
}

#[test]
fn a_screenshot_takes_one_frame_in_total_however_often_its_check_is_polled() {
    let dir = dir("screenshots-within-frames");
    let visible = || Check::Visible(Target::name("Missing"));
    let frames = |scenario: Scenario| scenario.run_headless().frames;
    let pictured = [
        Check::All(vec![Check::screenshot("home"), missing_within_ten_frames()]),
        Check::Within(
            10,
            Box::new(Check::All(vec![Check::screenshot("home"), visible()])),
        ),
    ];
    let step = |check: Check| frames(solid_colors(&dir, Color::WHITE).steps([Step::check(check)]));
    let expect = |check: Check| {
        frames(
            solid_colors(&dir, Color::WHITE)
                .steps([])
                .expect_check(check),
        )
    };
    for check in pictured {
        assert_eq!(
            step(check.clone()),
            step(missing_within_ten_frames()) + 1,
            "{check}"
        );
        assert_eq!(
            expect(check.clone()),
            expect(missing_within_ten_frames()) + 1,
            "{check}"
        );
    }
}

/// The app time at each press of the space bar.
#[derive(Resource, Default)]
struct Pressed(Vec<Duration>);

fn time_between_presses(scenario: &Scenario, mut app: App) -> Duration {
    app.add_systems(
        Update,
        |keys: Res<ButtonInput<KeyCode>>, time: Res<Time>, pressed: Option<ResMut<Pressed>>| {
            if keys.just_pressed(KeyCode::Space)
                && let Some(mut pressed) = pressed
            {
                pressed.0.push(time.elapsed());
            }
        },
    );
    let _ = scenario.run_in(&mut app);
    match app
        .world()
        .get_resource::<Pressed>()
        .map(|pressed| pressed.0.as_slice())
    {
        Some([first, second]) => second.saturating_sub(*first),
        pressed => panic!("expected two presses, got {pressed:?}"),
    }
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_polling_a_screenshot_check_again_passes_the_same_app_time_as_headless() {
    let dir = dir("recorder-screenshot-polls");
    let press = || Step::Key {
        key: KeyCode::Space,
        modifiers: default(),
    };
    let release = || Step::KeyUp {
        key: KeyCode::Space,
        modifiers: default(),
    };
    let scenario = |check: Check| {
        Scenario::new("Polled screenshot")
            .window_size(320, 240)
            .with_base_dir(&dir)
            .setup(|world| {
                world.init_resource::<Pressed>();
                world.spawn(Camera2d);
            })
            .steps([press(), release(), Step::check(check), press()])
    };
    // The first run writes the baseline, so that later ones compare on every poll.
    let _ = scenario(Check::screenshot("home")).run_in(&mut recorder_app(false));

    // Each with the polls headless has no time for: it skips a lone screenshot at once.
    let checks = [
        (
            Check::All(vec![Check::screenshot("home"), missing_within_ten_frames()]),
            0,
        ),
        (
            Check::Within(
                10,
                Box::new(Check::All(vec![
                    Check::screenshot("home"),
                    Check::Visible(Target::name("Missing")),
                ])),
            ),
            0,
        ),
        (Check::Within(10, Box::new(!Check::screenshot("home"))), 10),
    ];
    for (check, unmatched) in checks {
        let scenario = scenario(check.clone());
        let headless = time_between_presses(&scenario, scenario.headless_app());
        let recorded = time_between_presses(&scenario, recorder_app(false));
        assert_eq!(recorded, headless + FRAME_STEP * unmatched, "{check}");
    }
}
