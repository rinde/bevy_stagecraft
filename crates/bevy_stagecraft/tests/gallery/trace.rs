use crate::common::*;
use crate::support::*;
use bevy::{
    input_focus::tab_navigation::TabIndex, prelude::*, text::EditableText, ui::px,
    ui_widgets::TextInput,
};
use bevy_stagecraft::{
    Check, Gallery, GalleryAction, GalleryPlugin, GalleryState, GalleryTab, Measure, NoiseFilter,
    NoisePreset, Outcome, Scenario, ScenarioPlayer, SessionHooks, Step, Target, TargetDescriptions,
    TraceWorld, player::ScenarioReport,
};

/// The text and color of each check line for `check`, leaving out its step row.
fn check_lines_shown(app: &mut App, check: &str) -> Vec<(Entity, String, Color)> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Text, &TextColor)>()
        .iter(world)
        .filter(|(_, text, _)| text.0.ends_with(check) && !text.0.contains("Check:"))
        .map(|(entity, text, color)| (entity, text.0.clone(), color.0))
        .collect()
}

fn on_the_trace_tab(app: &mut App) {
    ask(app, GalleryAction::Select(0));
    ask(app, GalleryAction::ShowTab(GalleryTab::Trace));
}

fn lists_change(app: &mut App, prefix: &str) -> bool {
    texts(app).iter().any(|text| text.starts_with(prefix))
}

fn hidden_count(app: &mut App) -> Option<usize> {
    texts(app).iter().find_map(|text| {
        text.strip_prefix("Hidden by the filter (")?
            .strip_suffix(')')?
            .parse()
            .ok()
    })
}

fn at_the_step_that_counted(app: &mut App) -> usize {
    on_the_trace_tab(app);
    ask(app, GalleryAction::ToggleLoop);
    run_until(app, 500, finished);
    app.update();
    // The last one: the first also resets the glide's mouse motion, which `ToggleType(0)` would hit.
    let step = (0..8)
        .rev()
        .find(|step| {
            ask(app, GalleryAction::InspectStep(*step));
            lists_change(app, "resource Count.0")
        })
        .expect("a step changed the count");
    ask(app, GalleryAction::InspectStep(step));
    step
}

#[test]
fn the_check_lines_change_mark_and_color_in_place_as_the_run_reaches_them() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::Select(0));
    app.update();
    let check = Check::resource::<Count>(".0").eq(2_u32).to_string();
    let before = check_lines_shown(&mut app, &check);
    assert_eq!(before.len(), 2, "the step check and the expect: {before:?}");
    run_until(&mut app, 500, finished);
    app.update();
    assert!(app.world().resource::<ScenarioReport>().passed());
    for (line, words, color) in before {
        assert_ne!(text_of(&app, line), words, "the mark changed");
        let now = app.world().get::<TextColor>(line).expect("still there").0;
        assert_ne!(now, color, "and so did the color");
    }
}

#[test]
fn the_trace_tab_says_there_is_nothing_to_trace_before_a_scenario_is_picked() {
    let mut app = gallery_app();
    ask(&mut app, GalleryAction::ShowTab(GalleryTab::Trace));
    assert!(shows(&mut app, "Pick a scenario to trace it"));
}

#[test]
fn the_trace_tab_follows_the_step_the_script_is_at_while_it_plays() {
    let mut app = gallery_app();
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ShowTraceWorld(TraceWorld::Before));
    assert!(app.world().resource::<GalleryState>().is_following_trace());
    run_until(&mut app, 500, |world| frames(world) >= 14);
    ask(&mut app, GalleryAction::TogglePlay);
    app.update();
    let player = app.world().resource::<ScenarioPlayer>();
    let step = player
        .steps_started()
        .checked_sub(1)
        .expect("a step has started");
    assert!(step >= 1, "the script is past its first step");
    let frame = player
        .trace()
        .and_then(|trace| trace.before(step))
        .expect("the step has a point before it")
        .frame;
    assert!(
        shows(&mut app, &format!("UI before the step (frame {frame})")),
        "{:?}",
        texts(&mut app)
    );
}

#[test]
fn the_trace_tab_shows_the_first_failing_step_once_the_run_is_over() {
    let failing = Scenario::new("fails in the middle")
        .setup(spawn_app)
        .window_size(640, 480)
        .steps([
            Step::wait(2),
            Step::check(Check::resource::<Count>(".0").eq(99_u32)),
            Step::wait(2),
        ]);
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", [failing]))
            .with_reset(reset_app)
            .with_loop_pause(2),
    );
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 500, finished);
    app.update();
    let report = app.world().resource::<ScenarioReport>();
    let why = report
        .steps
        .iter()
        .find_map(|record| match &record.outcome {
            Outcome::Fail(why) => Some(why.clone()),
            Outcome::Pass | Outcome::Skipped => None,
        })
        .expect("a step failed");
    let all = texts(&mut app);
    assert!(all.iter().any(|text| text == &why), "{all:?}");
    assert!(
        all.iter().any(|text| text.starts_with("FAIL 2.")),
        "the failing step is titled with its mark: {all:?}"
    );
}

#[test]
fn the_trace_tab_lists_what_the_step_looked_at_captured() {
    let capturing = Scenario::new("captures a value")
        .setup(spawn_app)
        .window_size(640, 480)
        .steps([
            Step::wait(2),
            Step::capture("clicks", Measure::resource::<Count>(".0")),
            Step::wait(2),
        ]);
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", [capturing]))
            .with_reset(reset_app)
            .with_loop_pause(2),
    );
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 500, finished);
    app.update();
    ask(&mut app, GalleryAction::InspectStep(1));
    let all = texts(&mut app);
    assert!(
        all.iter()
            .any(|text| text.starts_with("captured \"clicks\" = 0 (")),
        "{all:?}"
    );
}

#[test]
fn the_trace_tab_words_a_looked_up_target_as_the_app_describes_it() {
    let mut app = gallery_app();
    let mut words = TargetDescriptions::default();
    words.add(|_| Some("the adder".into()));
    app.insert_resource(words);
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 500, finished);
    app.update();
    ask(&mut app, GalleryAction::InspectStep(0));
    let all = texts(&mut app);
    assert!(
        all.iter()
            .any(|text| text.starts_with("target the adder: at (")),
        "{all:?}"
    );
}

#[test]
fn a_jump_keeps_the_trace_and_looks_at_the_step_jumped_to() {
    let mut app = gallery_app();
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 500, finished);
    assert!(app.world().resource::<GalleryState>().trace().is_some());
    ask(&mut app, GalleryAction::JumpTo(3));
    run_until(&mut app, 500, |world| {
        let state = world.resource::<GalleryState>();
        state.jumping_to().is_none() && !state.is_playing()
    });
    let state = app.world().resource::<GalleryState>();
    assert!(state.trace().is_some(), "the trace of the run is kept");
    assert_eq!(state.trace_step(), Some(3));
    assert!(!state.is_following_trace());
    assert_eq!(state.trace_world(), TraceWorld::Before);
}

#[test]
fn the_trace_tab_redraws_when_the_step_or_the_world_looked_at_changes() {
    let mut app = gallery_app();
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 500, finished);
    app.update();
    ask(&mut app, GalleryAction::InspectStep(1));
    ask(&mut app, GalleryAction::ShowTraceWorld(TraceWorld::After));
    let after = app
        .world()
        .resource::<GalleryState>()
        .trace()
        .and_then(|trace| trace.after(1))
        .expect("the step finished")
        .frame;
    assert!(shows(
        &mut app,
        &format!("UI after the step (frame {after})")
    ));
    ask(&mut app, GalleryAction::ShowTraceWorld(TraceWorld::Before));
    let before = app
        .world()
        .resource::<GalleryState>()
        .trace()
        .and_then(|trace| trace.before(1))
        .expect("the step has a point before it")
        .frame;
    assert!(shows(
        &mut app,
        &format!("UI before the step (frame {before})")
    ));
    assert!(!shows(
        &mut app,
        &format!("UI after the step (frame {after})")
    ));
}

#[test]
fn the_tabs_swap_the_step_list_between_playing_up_to_a_step_and_looking_at_one() {
    let mut app = gallery_app();
    on_the_trace_tab(&mut app);
    run_until(&mut app, 500, |world| frames(world) >= 14);
    ask(&mut app, GalleryAction::TogglePlay);
    app.update();
    assert!(shows(&mut app, "Steps (click to look at one)"));
    ask(&mut app, GalleryAction::ShowTab(GalleryTab::Scenario));
    assert!(shows(&mut app, "Steps (click to play up to one and pause)"));
    assert!(!shows(&mut app, "Steps (click to look at one)"));
    ask(&mut app, GalleryAction::ShowTab(GalleryTab::Trace));
    assert!(shows(&mut app, "Steps (click to look at one)"));
}

#[test]
fn selecting_another_entry_forgets_the_trace() {
    let mut app = gallery_app();
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 500, finished);
    assert!(app.world().resource::<GalleryState>().trace().is_some());
    ask(&mut app, GalleryAction::Select(1));
    assert!(app.world().resource::<GalleryState>().trace().is_none());
}

#[test]
fn running_everything_traces_nothing() {
    let (app, _) = run_all([adds(2)]);
    assert!(app.world().resource::<GalleryState>().trace().is_none());
    assert!(app.world().resource::<ScenarioPlayer>().trace().is_none());
}

#[test]
fn the_trace_tab_lists_the_apps_changes_under_the_apps_filter_and_everything_on_request() {
    let mut app = gallery_app();
    let step = at_the_step_that_counted(&mut app);
    assert!(
        !lists_change(&mut app, "resource Time<Virtual>."),
        "the app's filter leaves Bevy's time out: {:?}",
        texts(&mut app)
    );
    assert!(hidden_count(&mut app).is_some_and(|hidden| hidden > 0));
    ask(&mut app, GalleryAction::UseNoise(NoisePreset::Everything));
    assert!(lists_change(&mut app, "resource Count.0"));
    assert!(
        lists_change(&mut app, "resource Time<Virtual>."),
        "everything lists Bevy's time: {:?}",
        texts(&mut app)
    );
    assert_eq!(hidden_count(&mut app), None);
    assert!(finished(app.world()));
    ask(&mut app, GalleryAction::UseNoise(NoisePreset::App));
    ask(&mut app, GalleryAction::InspectStep(step));
    assert!(!lists_change(&mut app, "resource Time<Virtual>."));
}

#[test]
fn hiding_a_type_in_the_trace_tab_moves_its_changes_to_the_hidden_list_and_showing_brings_them_back()
 {
    let mut app = gallery_app();
    at_the_step_that_counted(&mut app);
    let hidden = hidden_count(&mut app).unwrap_or(0);
    ask(&mut app, GalleryAction::ToggleType(0));
    assert!(!lists_change(&mut app, "resource Count.0"));
    assert_eq!(hidden_count(&mut app), Some(hidden + 1));
    assert_eq!(
        app.world().resource::<GalleryState>().noise_preset(),
        None,
        "the filter is the app's with an edit"
    );
    assert!(
        lists_change(&mut app, "As code: NoiseFilter::default().ignore("),
        "{:?}",
        texts(&mut app)
    );
    ask(&mut app, GalleryAction::ToggleHiddenChanges);
    assert!(lists_change(&mut app, "resource Count.0"));
    assert!(shows(&mut app, "Show"));
    ask(&mut app, GalleryAction::ToggleType(0));
    ask(&mut app, GalleryAction::ToggleHiddenChanges);
    assert!(lists_change(&mut app, "resource Count.0"));
    assert_eq!(hidden_count(&mut app), Some(hidden));
}

#[test]
fn the_trace_tabs_filter_survives_selecting_another_scenario() {
    let mut app = gallery_app();
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::UseNoise(NoisePreset::Everything));
    ask(&mut app, GalleryAction::Select(1));
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.noise_preset(), Some(NoisePreset::Everything));
    assert_eq!(state.noise(), &NoiseFilter::nothing());
}

#[test]
fn the_trace_tab_shows_the_filter_in_force_as_code() {
    let mut app = gallery_app();
    at_the_step_that_counted(&mut app);
    assert!(lists_change(&mut app, "As code: NoiseFilter::default()"));
    ask(&mut app, GalleryAction::UseNoise(NoisePreset::Everything));
    assert!(lists_change(&mut app, "As code: NoiseFilter::nothing()"));
}

#[test]
fn a_filter_change_is_accepted_while_recording() {
    let dir = dir("gallery-noise-recording");
    let mut app = recording_app(&dir);
    ask(&mut app, GalleryAction::Select(0));
    ask(&mut app, GalleryAction::Record);
    ask(&mut app, GalleryAction::UseNoise(NoisePreset::Everything));
    let state = app.world().resource::<GalleryState>();
    assert!(state.is_recording());
    assert_eq!(state.noise_preset(), Some(NoisePreset::Everything));
}

#[test]
fn a_type_a_keep_pattern_of_the_app_matches_cannot_be_hidden() {
    let hooks = SessionHooks::default().noise_filter(NoiseFilter::default().keep("Count"));
    let mut app = app_with(
        GalleryPlugin::new(gallery())
            .with_reset(reset_app)
            .with_session_hooks(hooks)
            .with_loop_pause(2),
    );
    at_the_step_that_counted(&mut app);
    ask(&mut app, GalleryAction::ToggleType(0));
    let state = app.world().resource::<GalleryState>();
    assert_eq!(state.status(), "Kept by a keep pattern of the app");
    assert_eq!(state.noise_preset(), Some(NoisePreset::App));
}

#[test]
fn the_trace_tab_shows_the_ui_tree_after_a_failed_last_check() {
    let failing = Scenario::new("fails at the end")
        .setup(spawn_app)
        .window_size(640, 480)
        .steps([
            Step::wait(2),
            Step::check(Check::resource::<Count>(".0").eq(99_u32)),
        ]);
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", [failing]))
            .with_reset(reset_app)
            .with_loop_pause(u16::MAX),
    );
    on_the_trace_tab(&mut app);
    run_until(&mut app, 500, finished);
    app.update();
    app.update();
    let frame = app
        .world()
        .resource::<GalleryState>()
        .trace()
        .and_then(|trace| trace.after(1))
        .expect("a point after the last step")
        .frame;
    let all = texts(&mut app);
    assert!(
        all.contains(&format!("UI after the step (frame {frame})")),
        "{all:?}"
    );
}

fn spawn_named_field(world: &mut World) {
    world.spawn((
        AppRoot,
        Name::new("Field"),
        TextInput,
        TabIndex(0),
        EditableText::new("old"),
        Node {
            position_type: PositionType::Absolute,
            left: px(20),
            top: px(200),
            width: px(300),
            height: px(40),
            ..Node::default()
        },
    ));
}

#[test]
fn the_gallery_plays_a_fill_and_names_it_on_the_trace_tab() {
    let filling = Scenario::new("filling")
        .setup(spawn_named_field)
        .steps([Step::fill("ab", Target::name("Field")), Step::wait(2)]);
    let mut app =
        app_with(GalleryPlugin::new(Gallery::new().group("All", [filling])).with_reset(reset_app));
    on_the_trace_tab(&mut app);
    ask(&mut app, GalleryAction::ToggleLoop);
    run_until(&mut app, 400, finished);
    app.update();
    let report = app.world().resource::<ScenarioReport>();
    assert!(report.passed(), "{:?}", report.failures());
    let value = app
        .world_mut()
        .query::<&EditableText>()
        .single(app.world())
        .map(|field| field.value().to_string());
    assert_eq!(value.ok().as_deref(), Some("ab"));
    let lines = texts(&mut app);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Fill Field with \"ab\"")),
        "{lines:?}"
    );
}
