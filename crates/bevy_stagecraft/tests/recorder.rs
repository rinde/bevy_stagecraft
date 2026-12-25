#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    reason = "tests may panic on a broken setup, and the app under test panics on purpose"
)]

mod app_types;
mod common;
mod responsive;

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::{fs, sync::Arc};

use app_types::{UiSetup, UiView};
use bevy::{
    camera::RenderTarget,
    ecs::{intern::Interned, schedule::ScheduleLabel},
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        render_resource::{Buffer, BufferDescriptor, BufferUsages, MapMode, TextureFormat},
        renderer::RenderDevice,
        view::window::screenshot::Screenshot,
    },
};
use bevy_stagecraft::{
    CaptureMeta, Captures, Check, Frame, RecordError, Recorder, RecorderPlugins, RecordingOutcome,
    Scenario, ScenarioError, ScenarioReport, ScreenshotResult, Step, Target, Variant,
    index::index_html,
    overlay::{OverlayTheme, PickHighlight},
    recorder::request_capture,
};
use common::{Activations, SHUFFLE_SEEDS, dir, near, shuffle, shuffled_schedules, spawn_ui, srgb8};
use responsive::{Clicked, add_responsive_app, spawn_toolbar};
use serde_json::Value;

fn click_pause(name: &str, broken: bool) -> Scenario {
    let wanted: u32 = if broken { 2 } else { 1 };
    Scenario::new(name)
        .window_size(320, 240)
        .setup(spawn_ui)
        .steps([
            Step::caption("Click the button"),
            Step::move_to(Target::text("Pause")),
            Step::glide(Target::text("Pause"), 6),
            Step::click(),
            Step::wait(2),
            Step::check(Check::resource::<Activations>(".0").eq(wanted)),
        ])
}

fn wait_for_pictures(app: &mut App) {
    for _ in 0..240 {
        if app
            .world()
            .get_resource::<Captures>()
            .is_some_and(|captures| captures.outstanding() == 0)
        {
            return;
        }
        app.update();
    }
    panic!("the picture never came back from the GPU");
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_click_reaches_a_button_through_an_image_targeted_camera() {
    let scenario = click_pause("click through an image", false);
    let mut app = App::new();
    app.add_plugins(RecorderPlugins::default().with_window_size(320, 240));
    app.finish();
    app.cleanup();

    let report = scenario.run_in(&mut app);

    assert!(report.passed(), "failures: {:?}", report.failures());
    assert_eq!(
        app.world().resource::<Activations>().0,
        1,
        "the button was activated once"
    );
    let mut cameras = app.world_mut().query::<&RenderTarget>();
    assert!(
        cameras
            .iter(app.world())
            .all(|target| matches!(target, RenderTarget::Image(_))),
        "every camera renders to the image, none to the window"
    );

    request_capture(
        app.world_mut(),
        CaptureMeta {
            frame: 1,
            failed: false,
        },
    );
    wait_for_pictures(&mut app);
    let captures = app.world().resource::<Captures>();
    let picture: &Frame = &captures
        .captures()
        .next()
        .expect("one picture came back")
        .frame;
    assert_eq!((picture.width(), picture.height()), (320, 240));
    let button = picture.pixel(120, 40).expect("inside the frame");
    assert!(
        button.iter().take(3).all(|c| *c > 240),
        "button is white: {button:?}"
    );
    let background = picture.pixel(280, 40).expect("inside the frame");
    assert!(
        background.iter().take(3).all(|c| *c < 128),
        "clear color is dark: {background:?}"
    );
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_recording_a_plain_ui_scenario_writes_a_filmstrip_a_gif_and_an_index() {
    let dir = dir("recorder-plain-ui");
    let recording = Recorder::new(|_app| {})
        .every(5)
        .grouped("Buttons", click_pause("click the pause button", false))
        .grouped("Buttons", click_pause("click it twice", true))
        .record(&dir)
        .expect("recording works");

    assert!(recording.any_failed(), "the broken scenario is reported");
    let passed: Vec<_> = recording
        .scenarios
        .iter()
        .map(bevy_stagecraft::ScenarioRecording::passed)
        .collect();
    assert_eq!(passed, [true, false], "one passed, one failed");
    for slug in ["click-the-pause-button", "click-it-twice"] {
        let folder = dir.join(slug);
        let png = fs::read(folder.join("filmstrip.png")).expect("a filmstrip");
        assert_eq!(png.get(..4), Some(&[137, 80, 78, 71][..]), "a PNG");
        let gif = fs::read(folder.join("scenario.gif")).expect("a GIF");
        assert_eq!(gif.get(..3), Some(&b"GIF"[..]), "a GIF");
        assert!(folder.join("frame-00000.png").exists(), "frame 0 is taken");
    }
    let index = fs::read_to_string(&recording.index).expect("an index");
    assert!(index.contains("Buttons"), "grouped by the catalog's groups");
    let failed = index.find("id=\"click-it-twice\"").expect("failed card");
    let passed = index
        .find("id=\"click-the-pause-button\"")
        .expect("passed card");
    assert!(failed < passed, "failures come first");
}

#[derive(Resource)]
struct Explosive;

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_panic_before_the_first_step_fails_only_its_own_scenario() {
    let checked = Recorder::new(|app| {
        app.add_systems(
            Update,
            (|| panic!("update blew up")).run_if(resource_exists::<Explosive>),
        );
    })
    .scenario(explosive("explosive"))
    .scenario(click_pause("calm", false))
    .check()
    .expect("checking works");

    let failures: Vec<_> = checked
        .scenarios
        .iter()
        .map(|scenario| {
            scenario
                .report()
                .is_some_and(|report| report.setup_failure.is_some())
        })
        .collect();
    assert_eq!(failures, [true, false]);
    assert!(
        checked.scenarios[0].failures()[0].contains("update blew up"),
        "{:?}",
        checked.scenarios[0].outcome
    );
    assert!(checked.scenarios[1].passed());
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_panicking_setup_or_view_fails_only_its_own_scenario() {
    let checked = Recorder::new(|_app| {})
        .scenario(Scenario::new("setup").app_setup(UiSetup::Panics))
        .scenario(click_pause("view", false).app_view(UiView::Panics))
        .scenario(click_pause("calm", false))
        .check()
        .expect("checking works");

    let failures: Vec<_> = checked
        .scenarios
        .iter()
        .map(|scenario| {
            scenario
                .report()
                .and_then(|report| report.setup_failure.as_deref())
        })
        .collect();
    assert_eq!(
        failures,
        [
            Some("the setup `Panics` panicked: the app setup blew up"),
            Some("the view `Panics` panicked: the app view blew up"),
            None
        ]
    );
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_panic_that_keeps_the_app_from_settling_is_reported() {
    let checked = Recorder::new(|app| {
        app.add_systems(Startup, || panic!("startup blew up"));
    })
    .settle(|_| false)
    .scenario(click_pause("never settles", false))
    .check()
    .expect("the panic is the result, not an error");

    let failures = checked.scenarios[0].failures();
    assert!(failures[0].contains("startup blew up"), "{failures:?}");
}

fn explosive(name: &str) -> Scenario {
    click_pause(name, false).setup(|world| {
        spawn_ui(world);
        world.insert_resource(Explosive);
    })
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_recording_goes_on_past_a_system_that_panics_every_frame() {
    let dir = dir("recorder-panic-every-frame");
    let recording = Recorder::new(|app| {
        app.add_systems(
            Update,
            (|| panic!("update blew up")).run_if(resource_exists::<Explosive>),
        );
    })
    .scenario(explosive("explosive"))
    .scenario(click_pause("calm", false))
    .record(&dir)
    .expect("recording works");

    let passed: Vec<_> = recording
        .scenarios
        .iter()
        .map(bevy_stagecraft::ScenarioRecording::passed)
        .collect();
    assert_eq!(passed, [false, true]);
    let failures = recording.scenarios[0].failures();
    assert!(failures[0].contains("update blew up"), "{failures:?}");
    assert!(recording.index.exists());
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_recording_survives_a_system_that_starts_panicking_after_a_step() {
    let dir = dir("recorder-panic-after-a-step");
    let recording = Recorder::new(|app| {
        app.add_systems(
            Update,
            (|| panic!("update blew up"))
                .run_if(|clicks: Option<Res<Activations>>| clicks.is_some_and(|it| it.0 > 0)),
        );
    })
    .scenario(click_pause("click then panic", false))
    .record(&dir)
    .expect("recording works");

    let failures = recording.scenarios[0].failures();
    assert!(failures[0].starts_with("step "), "{failures:?}");
    assert_eq!(failures[0].matches("update blew up").count(), 1);
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_panic_while_the_pictures_arrive_fails_the_recording() {
    let dir = dir("recorder-panic-while-draining");
    let recording = Recorder::new(|app| {
        app.add_systems(
            Update,
            (|| panic!("drain blew up")).run_if(
                |report: Option<Res<ScenarioReport>>, mut after: Local<u32>| {
                    // The first update to see the finished report is still the player's.
                    *after += u32::from(report.is_some_and(|report| report.finished));
                    *after > 1
                },
            ),
        );
    })
    .scenario(click_pause("panics late", false))
    .record(&dir)
    .expect("recording works");

    let failures = recording.scenarios[0].failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains("drain blew up"), "{failures:?}");
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_checking_scenarios_reports_outcomes_without_writing_or_taking_pictures() {
    let checked = Recorder::new(|_app| {})
        .every(5)
        .scenario(click_pause("click the pause button", false))
        .scenario(click_pause("click it twice", true))
        .check()
        .expect("checking works");

    assert!(checked.any_failed(), "the broken scenario is reported");
    let passed: Vec<_> = checked
        .scenarios
        .iter()
        .map(bevy_stagecraft::ScenarioRecording::passed)
        .collect();
    assert_eq!(passed, [true, false], "one passed, one failed");
    for scenario in &checked.scenarios {
        assert_eq!(scenario.pictures(), 0, "no pictures were taken");
        assert!(scenario.trace().is_none(), "no trace was kept");
    }
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_failed_scenario_gets_a_trace_page_with_snapshots_and_pictures_per_step() {
    let dir = dir("recorder-trace");
    let recording = Recorder::new(|_app| {})
        .every(5)
        .grouped("Buttons", click_pause("click it twice", true))
        .record(&dir)
        .expect("recording works");

    let folder = dir.join("click-it-twice");
    let page = fs::read_to_string(folder.join("trace.html")).expect("a trace page");
    for step in 0..6 {
        assert!(page.contains(&format!("id=\"step-{step}\"")), "step {step}");
    }
    assert!(
        page.contains("`Activations.0` is 1, expected 2"),
        "the failure is shown"
    );
    assert!(
        page.contains("Activations"),
        "the snapshot lists the resource"
    );
    assert!(page.contains("<img"), "the steps show pictures");
    let trace = recording
        .scenarios
        .first()
        .and_then(|scenario| scenario.trace())
        .expect("the recording keeps the trace");
    for point in trace.points() {
        let name = format!("frame-{:05}.png", point.frame);
        if page.contains(&name) {
            assert!(folder.join(&name).exists(), "{name} is on disk");
        }
    }
    let index = fs::read_to_string(&recording.index).expect("an index");
    assert!(
        index.contains("click-it-twice/trace.html#step-"),
        "the failed card lists its steps"
    );
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_keeping_only_failures_writes_no_folder_for_a_passed_scenario_and_no_broken_link() {
    let dir = dir("recorder-keep-only-failed");
    let recording = Recorder::new(|_app| {})
        .keep_only_failed()
        .scenario(click_pause("click the pause button", false))
        .scenario(click_pause("click it twice", true))
        .record(&dir)
        .expect("recording works");

    assert!(!dir.join("click-the-pause-button").exists());
    assert!(dir.join("click-it-twice/scenario.gif").exists());
    let index = fs::read_to_string(&recording.index).expect("an index");
    assert!(index.contains("id=\"click-the-pause-button\""), "{index}");
    let links: Vec<&str> = ["href=\"", "src=\""]
        .iter()
        .flat_map(|attribute| index.split(attribute).skip(1))
        .filter_map(|rest| rest.split(['"', '#']).next())
        .filter(|link| !link.is_empty())
        .collect();
    assert!(!links.is_empty(), "{index}");
    for link in links {
        assert!(dir.join(link).exists(), "broken link: {link}");
    }
    assert_eq!(index_html(&recording.scenarios), index);
    let report = fs::read_to_string(&recording.report).expect("a report");
    assert!(!report.contains("click-the-pause-button/"), "{report}");
    assert!(report.contains("click-it-twice/scenario.gif"), "{report}");
}

fn record_frames(
    dir: &str,
    shuffled: Vec<(Interned<dyn ScheduleLabel>, u64)>,
) -> Vec<(String, Vec<u8>)> {
    let dir = common::dir(dir);
    Recorder::new(move |app| {
        for &(schedule, seed) in &shuffled {
            shuffle(app, schedule, seed);
        }
    })
    .scenario(click_pause("determinism", false))
    .record(&dir)
    .expect("recording works");
    let mut frames: Vec<(String, Vec<u8>)> = fs::read_dir(dir.join("determinism"))
        .expect("the scenario's folder")
        .map(|entry| entry.expect("a directory entry").path())
        .filter(|path| {
            path.extension().is_some_and(|extension| extension == "png")
                && path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .is_some_and(|stem| stem.starts_with("frame-"))
        })
        .map(|path| {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .expect("a file name")
                .to_owned();
            (name, fs::read(&path).expect("a frame"))
        })
        .collect();
    frames.sort();
    frames
}

fn frame_names(frames: &[(String, Vec<u8>)]) -> Vec<String> {
    frames.iter().map(|(name, _)| name.clone()).collect()
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_recorded_scenario_gives_identical_frames_on_every_run() {
    let first = record_frames("recorder-determinism-a", Vec::new());
    let second = record_frames("recorder-determinism-b", Vec::new());
    assert!(
        first.len() > 1,
        "the run wrote more than one frame: {}",
        first.len()
    );
    assert_eq!(
        frame_names(&first),
        frame_names(&second),
        "the same frames were taken"
    );
    for ((name, a), (_, b)) in first.iter().zip(&second) {
        assert!(a == b, "{name} is identical on both runs");
    }
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_shuffling_the_order_of_unordered_systems_changes_no_recorded_frame() {
    let expected = record_frames("recorder-determinism-unshuffled", Vec::new());
    for (name, schedule) in shuffled_schedules() {
        for seed in &SHUFFLE_SEEDS[..2] {
            let frames = record_frames("recorder-determinism-shuffled", vec![(schedule, *seed)]);
            assert_eq!(
                frame_names(&frames),
                frame_names(&expected),
                "the same frames were taken with {name} shuffled by seed {seed}"
            );
            for ((frame, a), (_, b)) in frames.iter().zip(&expected) {
                assert!(
                    a == b,
                    "{frame} is identical with {name} shuffled by seed {seed}"
                );
            }
        }
    }
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_the_pick_outlines_are_drawn_just_outside_the_node_in_a_recorded_frame() {
    let dir = dir("recorder-pick-outline");
    let scenario = Scenario::new("pick outline")
        .window_size(320, 240)
        .setup(|world| {
            spawn_ui(world);
            let label = world
                .query::<(Entity, &Text)>()
                .iter(world)
                .find(|(_, text)| text.0 == "Pause")
                .expect("the label")
                .0;
            let button = world.get::<ChildOf>(label).expect("its button").parent();
            world.insert_resource(PickHighlight {
                hovered: Some(button),
                selected: Some(button),
                tag: "Text(\"Pause\")".into(),
            });
        })
        .steps([Step::wait(3)]);
    Recorder::new(|_app| {})
        .scenario(scenario)
        .record(&dir)
        .expect("recording works");
    let path = dir.join("pick-outline/frame-00000.png");
    let picture = image::open(&path).expect("frame 0").to_rgba8();
    let pixel = |x: u32, y: u32| picture.get_pixel(x, y).0;
    let theme = OverlayTheme::default();
    // The button spans x 100..200, y 25..75; the hovered outline is the 2 px
    // outside it, the picked one the 2 px beyond.
    for (x, y) in [(99, 50), (150, 23), (201, 50), (150, 76)] {
        assert!(
            near(pixel(x, y), srgb8(theme.pick_hovered)),
            "hovered outline at ({x}, {y}): {:?} in {}",
            pixel(x, y),
            path.display()
        );
    }
    for (x, y) in [(97, 50), (202, 60)] {
        assert!(
            near(pixel(x, y), srgb8(theme.pick_selected)),
            "picked outline at ({x}, {y}): {:?}",
            pixel(x, y)
        );
    }
    assert!(
        pixel(150, 50).iter().take(3).all(|channel| *channel > 200)
            || pixel(110, 35).iter().take(3).all(|channel| *channel > 200),
        "the button itself is not covered"
    );
}

fn png_size(path: &std::path::Path) -> (u32, u32) {
    let bytes = fs::read(path).expect("a picture");
    let number = |at: usize| {
        let word: [u8; 4] = bytes
            .get(at..at + 4)
            .and_then(|slice| slice.try_into().ok())
            .expect("a PNG header");
        u32::from_be_bytes(word)
    };
    (number(16), number(20))
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_recording_variants_writes_one_entry_per_scenario_and_variant() {
    let dir = dir("recorder-variants");
    let recording = Recorder::new(|_app| {})
        .every(5)
        .variants([
            Variant::default(),
            Variant::new("retina").scale_factor(2.0),
            Variant::new("small").window_size(240, 180),
        ])
        .grouped("Buttons", click_pause("click the pause button", false))
        .record(&dir)
        .expect("recording works");

    let names: Vec<_> = recording
        .scenarios
        .iter()
        .map(|scenario| scenario.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "click the pause button",
            "click the pause button [retina]",
            "click the pause button [small]"
        ]
    );
    let slugs: std::collections::BTreeSet<_> = recording
        .scenarios
        .iter()
        .map(|scenario| scenario.slug.clone())
        .collect();
    assert_eq!(slugs.len(), 3, "each entry has a folder of its own");
    let sizes: Vec<_> = recording
        .scenarios
        .iter()
        .map(|scenario| png_size(&dir.join(&scenario.slug).join("frame-00000.png")))
        .collect();
    assert_eq!(
        sizes,
        [(320, 240), (640, 480), (240, 180)],
        "the picture has the window's physical size"
    );
    for scenario in &recording.scenarios {
        let picture = image::open(dir.join(&scenario.slug).join("frame-00005.png"))
            .expect("a picture")
            .to_rgba8();
        let first = picture.pixels().next().expect("a pixel");
        assert!(
            picture.pixels().any(|pixel| pixel != first),
            "{} has something drawn in it",
            scenario.slug
        );
    }
    assert!(!recording.any_failed(), "all three pass");
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_variant_a_scenario_cannot_run_in_is_recorded_as_a_failed_entry() {
    let dir = dir("recorder-variant-refused");
    let fixed = Scenario::new("fixed spot")
        .window_size(320, 240)
        .setup(spawn_ui)
        .step(Step::move_to(Target::screen(Vec2::new(150.0, 50.0))));
    let recording = Recorder::new(|_app| {})
        .variants([
            Variant::default(),
            Variant::new("small").window_size(240, 180),
        ])
        .grouped("Buttons", fixed)
        .record(&dir)
        .expect("recording works");
    let passed: Vec<_> = recording
        .scenarios
        .iter()
        .map(bevy_stagecraft::ScenarioRecording::passed)
        .collect();
    assert_eq!(passed, [true, false]);
    let failure = recording
        .scenarios
        .get(1)
        .and_then(|scenario| scenario.report()?.setup_failure.clone())
        .expect("the refusal is the setup failure");
    assert!(failure.contains("step 1"), "{failure}");
}

#[derive(Resource)]
struct NeverSettles;

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_scenario_that_never_settles_does_not_lose_the_others() {
    let dir = dir("recorder-never-settles");
    let stuck = click_pause("never settles", false).view(|world| {
        world.insert_resource(NeverSettles);
    });
    let recording = Recorder::new(|_app| {})
        .every(5)
        .settle(|world| !world.contains_resource::<NeverSettles>())
        .scenario(click_pause("before", false))
        .scenario(stuck)
        .scenario(click_pause("after", false))
        .record(&dir)
        .expect("recording goes on");

    assert!(recording.any_failed(), "the run fails");
    let passed: Vec<_> = recording
        .scenarios
        .iter()
        .map(bevy_stagecraft::ScenarioRecording::passed)
        .collect();
    assert_eq!(passed, [true, false, true]);
    assert!(matches!(
        recording.scenarios.get(1).map(|scenario| &scenario.outcome),
        Some(RecordingOutcome::Errored(ScenarioError::NeverSettled))
    ));
    let index = fs::read_to_string(&recording.index).expect("an index");
    for slug in ["before", "never-settles", "after"] {
        assert!(index.contains(&format!("id=\"{slug}\"")), "{slug}: {index}");
    }
    assert!(index.contains("the app never settled"), "{index}");
    assert!(dir.join("after/filmstrip.png").exists());
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_last_scenario_that_errors_while_settling_does_not_abort_its_thread() {
    for (name, panics) in [("never-settles", false), ("settle-panics", true)] {
        let dir = dir(&format!("recorder-last-{name}"));
        // Only joining a handle waits for the thread's destructors, where the abort happens.
        let recorded = std::thread::spawn(move || {
            let stuck = click_pause(name, false).view(|world| {
                world.insert_resource(NeverSettles);
            });
            Recorder::new(|_app| {})
                .settle(move |world| {
                    let stuck = world.contains_resource::<NeverSettles>();
                    assert!(!(stuck && panics), "the settle blew up");
                    !stuck
                })
                .scenario(click_pause("before", false))
                .scenario(stuck)
                .record(&dir)
        })
        .join();

        let recording = recorded.expect("no panic").expect("recording goes on");
        assert!(matches!(
            recording.scenarios.get(1).map(|scenario| &scenario.outcome),
            Some(RecordingOutcome::Errored(
                ScenarioError::NeverSettled | ScenarioError::Panicked(_)
            ))
        ));
    }
}

fn screenshot_every_frame(app: &mut App) {
    app.add_systems(
        Update,
        |mut commands: Commands, mut images: ResMut<Assets<Image>>| {
            let target = Image::new_target_texture(64, 64, TextureFormat::Rgba8UnormSrgb, None);
            commands.spawn(Screenshot::image(images.add(target)));
        },
    );
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_screenshot_the_app_takes_does_not_abort_the_thread_that_recorded_it() {
    for errors in [false, true] {
        let dir = dir(&format!("recorder-app-screenshot-{errors}"));
        // Only joining a handle waits for the thread's destructors, where the abort happens.
        let recorded = std::thread::spawn(move || {
            Recorder::new(screenshot_every_frame)
                .settle(move |_world| !errors)
                .scenario(click_pause("screenshots", false))
                .record(&dir)
        })
        .join();

        let recording = recorded.expect("no panic").expect("recording works");
        assert_eq!(recording.any_failed(), errors);
    }
}

/// Keeps one buffer map pending after every frame; its callback panics if no frame is running
/// when it fires, which leaves only the recorder's last wait.
fn panic_in_a_map_callback_between_frames(app: &mut App) {
    let in_frame = Arc::new(AtomicBool::new(false));
    let entered = Arc::clone(&in_frame);
    app.add_systems(First, move || entered.store(true, Ordering::SeqCst));
    app.sub_app_mut(RenderApp).add_systems(
        Render,
        (move |device: Res<RenderDevice>, mut kept: Local<Vec<Buffer>>| {
            let buffer = device.create_buffer(&BufferDescriptor {
                label: None,
                size: 4,
                usage: BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let fired = Arc::clone(&in_frame);
            buffer.slice(..).map_async(MapMode::Read, move |_| {
                assert!(fired.load(Ordering::SeqCst), "map callback broke");
            });
            // Dropping a buffer would fire its callback here.
            kept.push(buffer);
            in_frame.store(false, Ordering::SeqCst);
        })
        .in_set(RenderSystems::PostCleanup),
    );
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_panic_while_the_recorder_waits_for_the_gpu_fails_the_last_step() {
    let checked = Recorder::new(panic_in_a_map_callback_between_frames)
        .scenario(click_pause("late panic", false))
        .check()
        .expect("the recording goes on");

    let report = checked
        .scenarios
        .first()
        .and_then(|scenario| scenario.report())
        .expect("played");
    let last = report
        .steps
        .last()
        .map(|step| format!("{:?}", step.outcome));
    assert!(
        last.as_deref()
            .is_some_and(|last| last.contains("waiting for the GPU panicked: map callback broke")),
        "{report:?}"
    );
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_the_json_report_tells_how_each_scenario_ended_and_where_its_pictures_are() {
    let dir = dir("recorder-json-report");
    let stuck = click_pause("errors", false).view(|world| {
        world.insert_resource(NeverSettles);
    });
    let recording = Recorder::new(|_app| {})
        .every(5)
        .settle(|world| !world.contains_resource::<NeverSettles>())
        .scenario(stuck)
        .scenario(click_pause("passes", false))
        .scenario(click_pause("fails", true))
        .scenario(click_pause("is skipped", false).skip("not today"))
        .record(&dir)
        .expect("recording works");

    assert_eq!(recording.report, dir.join("report.json"));
    let text = fs::read_to_string(&recording.report).expect("a report");
    let report: Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(report["format_version"], 1);
    let scenarios = report["scenarios"].as_array().expect("a list");
    let statuses: Vec<_> = scenarios.iter().map(|one| &one["status"]).collect();
    assert_eq!(statuses, ["errored", "passed", "failed", "skipped"]);
    assert_eq!(scenarios[2]["name"], "fails");
    assert_eq!(scenarios[2]["variant"], "default");
    assert_eq!(scenarios[2]["failed_step"]["number"], 6);
    let messages = scenarios[2]["messages"].to_string();
    assert!(messages.contains("step 6"), "{messages}");
    assert_eq!(
        scenarios[0]["messages"],
        serde_json::json!(["the app never settled"])
    );
    for one in &scenarios[1..3] {
        let pictures = &one["pictures"];
        let frames = pictures["frames"].as_array().expect("frames");
        assert!(!frames.is_empty(), "{pictures}");
        for path in frames
            .iter()
            .chain([&pictures["filmstrip"], &pictures["gif"]])
        {
            let path = path.as_str().expect("a path");
            assert!(dir.join(path).is_file(), "{path}");
        }
    }
    assert_eq!(scenarios[0]["pictures"]["frames"], serde_json::json!([]));
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_failed_setup_is_reported_although_the_settle_closure_never_holds() {
    let dir = dir("recorder-failed-setup");
    let recording = Recorder::new(|_app| {})
        .settle(|_world| false)
        .scenario(Scenario::new("broken setup").app_setup(UiSetup::MissingSave("start".into())))
        .record(&dir)
        .expect("recording works");

    let scenario = recording.scenarios.first().expect("one entry");
    let failure = scenario
        .report()
        .and_then(|report| report.setup_failure.as_deref())
        .expect("played, with the setup failure");
    assert!(failure.contains("there is no save `start`"), "{failure}");
    assert!(recording.any_failed());
}

#[test]
fn a_scenario_restricted_to_another_variant_is_recorded_as_skipped() {
    let dir = dir("recorder-variant-skipped");
    // Plays nothing, so no GPU is needed.
    let scenario = Scenario::new("only the default").variants(["default"]);
    let recording = Recorder::new(|_app| {})
        .variants([Variant::new("wide")])
        .scenario(scenario)
        .record(&dir)
        .expect("recording works");

    assert!(
        !recording.any_failed(),
        "a skip is nothing to fail over: {:?}",
        recording
            .scenarios
            .iter()
            .map(bevy_stagecraft::ScenarioRecording::failures)
            .collect::<Vec<_>>()
    );
    let recorded = recording.scenarios.first().expect("one entry");
    assert!(recorded.skipped(), "it did not run in this variant");
    assert!(recorded.passed(), "a skip counts as passed");
    assert!(
        !dir.join(&recorded.slug).exists(),
        "nothing is written for a skipped entry"
    );
    let index = fs::read_to_string(&recording.index).expect("an index");
    assert!(index.contains("SKIPPED"), "the index says so: {index}");
    assert!(
        index.contains("1 skipped") && !index.contains("1 failed"),
        "counted as skipped, not failed: {index}"
    );
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_the_trace_page_and_the_index_name_the_group_of_each_step() {
    let dir = dir("recorder-groups");
    let grouped = Scenario::new("grouped click")
        .window_size(320, 240)
        .setup(spawn_ui)
        .steps([
            Step::group(
                "press the button",
                [
                    Step::move_to(Target::text("Pause")),
                    Step::group("click it", [Step::click()]),
                ],
            ),
            Step::group(
                "see the result",
                [
                    Step::wait(2),
                    Step::check(Check::resource::<Activations>(".0").eq(2_u32)),
                ],
            ),
        ]);
    let recording = Recorder::new(|_app| {})
        .every(5)
        .grouped("Buttons", grouped)
        .record(&dir)
        .expect("recording works");
    assert!(recording.any_failed());

    let page =
        fs::read_to_string(dir.join("grouped-click").join("trace.html")).expect("a trace page");
    for step in 0..4 {
        assert!(page.contains(&format!("id=\"step-{step}\"")), "step {step}");
    }
    assert!(
        page.contains("press the button &gt; click it &gt; 2."),
        "a nested step is titled with its path"
    );
    assert!(
        page.contains("see the result &gt; 4."),
        "so is a check inside a group"
    );
    let index = fs::read_to_string(&recording.index).expect("an index");
    assert!(
        index.contains("see the result &gt; step 4"),
        "the failure names the group: {index}"
    );
    assert!(
        index.contains("grouped-click/trace.html#step-"),
        "the failed card lists its steps"
    );
}

#[test]
fn recording_into_a_file_is_an_io_error_naming_it() {
    let dir = dir("recorder-into-a-file");
    fs::write(&dir, "in the way").expect("a file");

    let error = Recorder::new(|_app| {})
        .record(&dir)
        .expect_err("no directory can be made");

    assert!(
        matches!(&error, RecordError::Io(path, _) if *path == dir),
        "{error:?}"
    );
    assert!(error.to_string().starts_with(&dir.display().to_string()));
}

#[test]
fn an_index_that_cannot_be_written_is_an_io_error_naming_it() {
    let dir = dir("recorder-unwritable-index");
    let index = dir.join("index.html");
    fs::create_dir_all(&index).expect("a directory in the way");

    let error = Recorder::new(|_app| {})
        .record(&dir)
        .expect_err("the index is a directory");

    assert!(
        matches!(&error, RecordError::Io(path, _) if *path == index),
        "{error:?}"
    );
}

/// Two resizes and a rescale, with a screenshot check after each. The last click follows the
/// rescale with no move, so the pointer has to have followed the window.
fn resizing(base: &std::path::Path) -> Scenario {
    let wide = Vec2::new(300.0, 50.0);
    let narrow = Vec2::new(100.0, 150.0);
    Scenario::new("resizing")
        .with_base_dir(base)
        .window_size(800, 600)
        .setup(|world| {
            world.spawn(Camera2d);
            spawn_toolbar(world);
        })
        .steps([
            Step::move_to(Target::screen(wide)),
            Step::click(),
            Step::check(Check::screenshot("wide")),
            Step::resize(400, 600),
            Step::move_to(Target::screen(narrow)),
            Step::click(),
            Step::check(Check::screenshot("narrow")),
            Step::rescale(2.0),
            Step::click(),
            Step::check(Check::screenshot("sharp")),
            Step::resize(600, 300),
            Step::check(Check::screenshot("short")),
            Step::check(Check::resource::<Clicks>(".0").eq(3_u32)),
        ])
}

#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
struct Clicks(u32);

fn count_clicks(clicked: Res<Clicked>, mut clicks: ResMut<Clicks>) {
    clicks.0 = u32::try_from(clicked.0.len()).expect("few clicks");
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_scenario_that_resizes_is_recorded_with_each_picture_at_the_size_of_the_window() {
    let base = dir("recorder-resize-baselines");
    let output = dir("recorder-resize");
    let recorder = Recorder::new(|app| {
        add_responsive_app(app);
        app.init_resource::<Clicks>()
            .register_type::<Clicks>()
            .add_systems(PostUpdate, count_clicks);
    })
    .scenario(resizing(&base));

    let first = recorder.record(&output).expect("recording works");
    let second = recorder.record(&output).expect("recording works");

    // The first run fails only for want of the baselines it writes.
    let scenario = &second.scenarios[0];
    assert!(scenario.passed(), "{:?}", scenario.failures());
    let results = |recording: &bevy_stagecraft::Recording| -> Vec<_> {
        let report = recording.scenarios[0].report().expect("played");
        report
            .screenshots
            .iter()
            .map(|record| (record.name.clone(), record.result.clone()))
            .collect()
    };
    let named = |result: &ScreenshotResult| {
        ["wide", "narrow", "sharp", "short"].map(|name| (name.to_owned(), result.clone()))
    };
    assert_eq!(results(&first), named(&ScreenshotResult::Created));
    assert_eq!(results(&second), named(&ScreenshotResult::Matched));
    let sizes = [(800, 600), (400, 600), (800, 1200), (1200, 600)];
    for (name, size) in ["wide", "narrow", "sharp", "short"].into_iter().zip(sizes) {
        let baseline = base.join("resizing").join(format!("{name}.png"));
        assert_eq!(png_size(&baseline), size, "{name}");
    }

    let folder = output.join("resizing");
    let report = second.scenarios[0].report().expect("played");
    let frame_of = |step: usize| report.steps[step].frame;
    // The frame of each step, its picture's size and scale, and where the first row ends in
    // logical pixels: elsewhere if the frame is stretched or laid out for the old size.
    for (step, size, scale, edge) in [
        (1, sizes[0], 1, 400),
        (3, sizes[1], 1, 200),
        (7, sizes[2], 2, 200),
        (10, sizes[3], 2, 400),
    ] {
        let path = folder.join(format!("frame-{:05}.png", frame_of(step)));
        assert_eq!(png_size(&path), size, "after step {step}");
        let png = fs::read(&path).expect("a picture");
        let picture = image::load_from_memory(&png).expect("a PNG").into_rgba8();
        let white = |x: u32| picture.get_pixel(x * scale, 20 * scale).0[0] > 240;
        assert!(
            white(edge - 5) && !white(edge + 5),
            "the layout after step {step}"
        );
    }
    // The largest width and height, which no one picture has, at the thumbnail's and GIF's width.
    let strip = png_size(&folder.join("filmstrip.png"));
    assert_eq!(strip.0, 4 * (320 + 6) + 6);
    let gif = fs::read(folder.join("scenario.gif")).expect("a GIF");
    let screen = |at: usize| u16::from_le_bytes([gif[at], gif[at + 1]]);
    assert_eq!((screen(6), screen(8)), (640, 640));
}

#[derive(Debug, Clone, Copy)]
enum Zoom {
    Scale,
    Size,
}

/// A change the app makes in `Update`, after the recorder has looked for one of a step's.
#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_window_the_app_changes_is_in_the_picture_of_that_frame() {
    // An override keeps the physical size.
    for (zoom, after) in [(Zoom::Scale, (800, 600)), (Zoom::Size, (400, 300))] {
        let output = dir(&format!("recorder-app-zoom-{zoom:?}"));
        let changed_at = Arc::new(AtomicU32::new(0));
        let seen = Arc::clone(&changed_at);
        Recorder::new(move |app| {
            let seen = Arc::clone(&seen);
            app.add_systems(
                Update,
                move |mut windows: Query<&mut Window>,
                      report: Res<ScenarioReport>,
                      mut done: Local<bool>| {
                    if report.frames < 5 || *done {
                        return;
                    }
                    for mut window in &mut windows {
                        match zoom {
                            Zoom::Scale => window.resolution.set_scale_factor_override(Some(2.0)),
                            Zoom::Size => window.resolution.set(400.0, 300.0),
                        }
                    }
                    seen.store(report.frames, Ordering::Relaxed);
                    *done = true;
                },
            );
        })
        .every(1)
        .scenario(
            Scenario::new("zoom")
                .window_size(800, 600)
                .setup(|world| {
                    world.spawn(Camera2d);
                    world.spawn((
                        Node {
                            width: Val::Percent(100.0),
                            height: Val::Percent(100.0),
                            ..Node::default()
                        },
                        BackgroundColor(Color::WHITE),
                    ));
                })
                .steps([Step::wait(10)]),
        )
        .record(&output)
        .expect("recording works");

        let changed_at = changed_at.load(Ordering::Relaxed);
        assert!(changed_at > 0, "{zoom:?}");
        for frame in 1..=10 {
            let path = output.join(format!("zoom/frame-{frame:05}.png"));
            let size = if frame < changed_at {
                (800, 600)
            } else {
                after
            };
            assert_eq!(png_size(&path), size, "{zoom:?}, frame {frame}");
            let picture = image::open(&path).expect("a picture").into_rgba8();
            assert_eq!(
                picture.get_pixel(size.0 - 5, 20).0,
                [255; 4],
                "{zoom:?}, frame {frame}"
            );
        }
    }
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_panicking_app_closure_errors_each_scenario_and_the_run_goes_on() {
    let dir = dir("recorder-panicking-build");
    let recording = Recorder::new(|_app| panic!("the build blew up"))
        .scenario(click_pause("first", false))
        .scenario(click_pause("second", false))
        .record(&dir)
        .expect("recording goes on");

    let errors: Vec<_> = recording.scenarios.iter().map(|one| &one.outcome).collect();
    for outcome in &errors {
        assert!(
            matches!(
                outcome,
                RecordingOutcome::Errored(ScenarioError::Panicked(message))
                    if message == "building the app panicked: the build blew up"
            ),
            "{outcome:?}"
        );
    }
    assert_eq!(errors.len(), 2);
}

#[test]
#[ignore = "needs a GPU: run by `just test-gpu`"]
fn gpu_a_panicking_settle_closure_errors_only_its_own_scenario() {
    let dir = dir("recorder-panicking-settle");
    let broken = click_pause("broken", false).view(|world| {
        world.insert_resource(NeverSettles);
    });
    let recording = Recorder::new(|_app| {})
        .settle(|world| {
            assert!(
                !world.contains_resource::<NeverSettles>(),
                "the settle blew up"
            );
            true
        })
        .scenario(broken)
        .scenario(click_pause("calm", false))
        .record(&dir)
        .expect("recording goes on");

    let first = recording.scenarios.first().map(|one| &one.outcome);
    assert!(
        matches!(
            first,
            Some(RecordingOutcome::Errored(ScenarioError::Panicked(message)))
                if message == "the settle closure panicked: the settle blew up"
        ),
        "{first:?}"
    );
    assert!(
        recording
            .scenarios
            .get(1)
            .is_some_and(bevy_stagecraft::ScenarioRecording::passed)
    );
}
