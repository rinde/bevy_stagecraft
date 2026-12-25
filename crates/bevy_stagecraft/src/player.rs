//! Plays a scenario through [`SyntheticInput`] and records what happened.

use alloc::collections::{BTreeMap, VecDeque};

use bevy::{
    app::{App, First, Last, Plugin, PreUpdate},
    ecs::{
        entity::Entity,
        query::With,
        reflect::AppTypeRegistry,
        resource::Resource,
        schedule::common_conditions::{not, resource_exists},
        schedule::{IntoScheduleConfigs, SystemSet},
        world::World,
    },
    log::error,
    math::Vec2,
    window::{PrimaryWindow, Window},
};

mod catch;
mod chords;
mod pressed;
mod run;
mod scenes;
mod scroll;
mod steps;

use crate::{
    check::{CapturedValues, Check, frame_count, screenshot::Pictures, suggest::NoiseFilter},
    extension::AppActionValue,
    headless::ExternallyDriven,
    input::{SyntheticEvent, SyntheticInput, SyntheticInputSystems},
    probe::check_hover,
    report::{fail_step, record_expects},
    scenario::{ORIGIN, Scenario, Step, flatten},
    script::check_structure,
    targets::{Detail, NotActionable},
    trace::{ScenarioTrace, TargetTrace, TraceCaptured, TracePoint},
    window_change::WindowChange,
    wording::{TargetDescriptions, step_words},
};

use self::{chords::Chords, pressed::Pressed, scenes::SceneWait, steps::move_targets};
pub use crate::outcome::Outcome;
pub use crate::report::{CheckKind, CheckRecord, ScenarioReport, ScenarioStatus, StepRecord};

const LOGGED_PANICS_LIMIT: usize = 32;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScenarioSystems {
    /// Runs before the synthetic input is drained, so what it queues reaches Bevy the same frame.
    Play,
    Trace,
    /// Fails the run with the errors and panics caught so far, in `Last`.
    FailCaughtErrors,
    /// Installs or restores the app's error handler, in `First`.
    SyncErrorHandler,
}

/// Needs `SyntheticInputPlugin`, which [`HeadlessPlugins`](crate::HeadlessPlugins) includes.
#[derive(Debug, Default, Clone, Copy)]
pub struct ScenarioPlayerPlugin;

impl Plugin for ScenarioPlayerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ScenarioPlayer>()
            .init_resource::<ScenarioReport>()
            .add_systems(
                PreUpdate,
                play.in_set(ScenarioSystems::Play)
                    .run_if(not(resource_exists::<ExternallyDriven>))
                    .before(SyntheticInputSystems::Drain),
            )
            .add_systems(
                Last,
                trace_point.in_set(ScenarioSystems::Trace).run_if(tracing),
            )
            .add_systems(
                Last,
                fail_caught_errors
                    .in_set(ScenarioSystems::FailCaughtErrors)
                    .after(ScenarioSystems::Trace)
                    .run_if(catching),
            )
            .add_systems(
                First,
                sync_error_handler.in_set(ScenarioSystems::SyncErrorHandler),
            );
    }
}

#[derive(Debug)]
enum Op {
    Frame(usize, Vec<SyntheticEvent>),
    /// A frame whose events are made only when it plays: Bevy may release a held Shift before then.
    Character(usize, char),
    CheckHover {
        step: usize,
        widget: Entity,
        label: String,
    },
    Act {
        step: usize,
        action: Step,
        timeout: u16,
        waited: u32,
    },
    Check {
        step: usize,
        check: Check,
        waited: u32,
    },
    CheckTypable(Typing),
    CheckFilled(Typing, String),
    Caption(String),
    App {
        step: usize,
        action: AppActionValue,
    },
    Window {
        step: usize,
        change: WindowChange,
    },
}

#[derive(Debug, Clone)]
struct Typing {
    step: usize,
    field: Entity,
    label: String,
    forced: bool,
    select_all: bool,
}

#[derive(Debug, Clone)]
struct Aim {
    widget: Entity,
    label: String,
}

#[derive(Debug)]
struct Running {
    scenario: Scenario,
    descriptions: TargetDescriptions,
    /// Groups are flattened away, so a grouped script plays frame for frame like an ungrouped one.
    plan: Vec<Step>,
    next_step: usize,
    ops: VecDeque<Op>,
    cursor: Vec2,
    touches: BTreeMap<u8, Vec2>,
    chords: Chords,
    aim: Option<Aim>,
    /// The last `ScrollIntoView` step that moved a scroll area.
    scrolled: Option<usize>,
    aborted: bool,
    /// Like the player's halt point, for one advance.
    hold_before: Option<usize>,
    tracing: bool,
    /// For the step being tried this frame.
    detail: Detail,
    resolved: Vec<(usize, TargetTrace)>,
    captures: CapturedValues,
    captured: Vec<(usize, TraceCaptured)>,
    /// `None` marks one still waiting to hold.
    expected: Option<Vec<Option<Outcome>>>,
    scenes_waited: u32,
    scenes_ready: bool,
    expect_waited: u32,
    picture_frame: PictureFrame,
}

/// The frame a screenshot check takes where no picture is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PictureFrame {
    NotPlaying,
    Playing,
}

#[derive(Debug, Default)]
enum Phase {
    #[default]
    Idle,
    Pending {
        scenario: Box<Scenario>,
        setup: Result<(), String>,
    },
    Running(Box<Running>),
    Halted(Box<Running>),
}

#[derive(Resource, Debug, Default)]
pub struct ScenarioPlayer {
    phase: Phase,
    tracing: Option<NoiseFilter>,
    trace: Option<ScenarioTrace>,
    halt_before: Option<usize>,
    catching: Option<catch::Catching>,
    /// The panics so far of frames that run before a `start` still to come.
    held: Option<Vec<String>>,
    /// How many of `held` are logged already.
    #[cfg(feature = "gallery")]
    held_logged: usize,
    /// Set by the gallery, whose app keeps updating between runs: a panic then would end it.
    keeps_catching: bool,
    /// The panics logged since the last run; `None` during one.
    between_runs: Option<Vec<String>>,
    pressed: Pressed,
    /// What a dropped run held, to release at the next advance.
    releases: Vec<SyntheticEvent>,
}

impl ScenarioPlayer {
    /// The app should have run `scenario.run_setup` and laid its UI out first. What an earlier
    /// run left down is released as by [`ScenarioPlayer::stop`], in an update before this run.
    /// That is after your setup; to keep the release out of it, `stop` and update twice first.
    pub fn start(&mut self, scenario: Scenario) {
        self.start_after_setup(scenario, Ok(()));
    }

    pub fn start_after_setup(&mut self, scenario: Scenario, setup: Result<(), String>) {
        self.phase = Phase::Pending {
            scenario: Box::new(scenario),
            setup,
        };
        self.held = None;
        self.release_pressed();
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    fn run(&self) -> Option<&Running> {
        match &self.phase {
            Phase::Running(run) | Phase::Halted(run) => Some(run),
            Phase::Idle | Phase::Pending { .. } => None,
        }
    }

    fn run_mut(&mut self) -> Option<&mut Running> {
        match &mut self.phase {
            Phase::Running(run) | Phase::Halted(run) => Some(run),
            Phase::Idle | Phase::Pending { .. } => None,
        }
    }

    /// Does nothing once the expectations have begun to run.
    #[cfg(feature = "gallery")]
    pub(crate) fn add_expect(&mut self, check: Check) {
        if let Phase::Pending { scenario, .. } = &mut self.phase {
            scenario.push_expect(check);
        } else if let Some(running) = self.run_mut()
            && running.expected.is_none()
        {
            running.scenario.push_expect(check);
        }
    }

    fn sync_error_handler(&mut self, world: &mut World) {
        let running = self.is_active() || self.held.is_some();
        if !running && !self.keeps_catching {
            self.restore_handler(world);
            return;
        }
        if self.catching.is_none() {
            self.catching = catch::install(world);
        }
        let Some(catching) = &self.catching else {
            return;
        };
        if running {
            if self.between_runs.take().is_some() {
                catching.resume();
            }
        } else if self.between_runs.is_none() {
            self.between_runs = Some(Vec::new());
            catching.forward();
        }
    }

    fn take_caught(&self) -> Vec<String> {
        self.catching.as_ref().map_or_default(catch::Catching::take)
    }

    fn restore_handler(&mut self, world: &mut World) {
        if let Some(catching) = self.catching.take() {
            catching.restore(world);
        }
    }

    /// Catches the app's panics from now until [`ScenarioPlayer::release_panics`], and from the
    /// first call on also between runs, where the app's handler gets them and may not end the app.
    #[cfg(feature = "gallery")]
    pub(crate) fn hold_panics(&mut self, world: &mut World) {
        // Installs anew: the app may have replaced the handler, and what was caught is stale.
        let caught = self.take_caught();
        // Already held where the gallery released input before this setup.
        if let Some(held) = &mut self.held {
            keep_new(held, caught);
        } else {
            log_panics(self.between_runs.get_or_insert_default(), caught);
            self.held = Some(Vec::new());
            self.held_logged = 0;
        }
        self.restore_handler(world);
        self.keeps_catching = true;
        self.sync_error_handler(world);
    }

    #[cfg(feature = "gallery")]
    pub(crate) const fn holds_panics(&self) -> bool {
        self.held.is_some()
    }

    /// Logs what is held and not logged yet, and goes on holding it for the start.
    #[cfg(feature = "gallery")]
    pub(crate) fn log_held_panics(&mut self) {
        let held = self.held.as_deref().unwrap_or_default();
        for panic in held.iter().skip(self.held_logged) {
            error!("held until the script starts: {panic}");
        }
        self.held_logged = held.len();
    }

    /// Returns what was held. Call [`sync_error_handler`] after the start that follows.
    #[cfg(feature = "gallery")]
    pub(crate) fn release_panics(&mut self, world: &mut World) -> Vec<String> {
        let mut panics = self.held.take().unwrap_or_default();
        keep_new(&mut panics, self.take_caught());
        self.restore_handler(world);
        panics
    }

    fn drop_run(&mut self) {
        self.keeps_catching = false;
        self.phase = Phase::Idle;
        self.halt_before = None;
        self.release_pressed();
    }

    /// Buttons and keys that a run, finished or not, left down are released where the pointer
    /// is, and its fingers canceled, at the player's next update.
    pub fn stop(&mut self) {
        self.phase = Phase::Idle;
        self.halt_before = None;
        self.held = None;
        self.release_pressed();
    }

    const fn has_releases(&self) -> bool {
        !self.releases.is_empty()
    }

    fn release_pressed(&mut self) {
        self.releases
            .extend(core::mem::take(&mut self.pressed).releases());
    }

    /// For a caller that has released everything down itself.
    #[cfg(feature = "gallery")]
    pub(crate) fn forget_pressed(&mut self) {
        self.pressed = Pressed::default();
    }

    /// Whether it queued any release.
    fn send_releases(&mut self, world: &mut World) -> bool {
        if self.releases.is_empty() {
            return false;
        }
        let Some(mut input) = world.get_resource_mut::<SyntheticInput>() else {
            return false;
        };
        for event in self.releases.drain(..) {
            input.push(event);
        }
        true
    }

    /// Needs [`ScenarioPlayerPlugin`], which takes the points.
    pub fn enable_trace(&mut self, filter: NoiseFilter) {
        self.tracing = Some(filter);
    }

    #[must_use]
    pub const fn trace(&self) -> Option<&ScenarioTrace> {
        self.trace.as_ref()
    }

    pub const fn take_trace(&mut self) -> Option<ScenarioTrace> {
        self.trace.take()
    }

    /// `None` lets the run on. Call before [`ScenarioPlayer::start`] or while the run is going.
    pub fn pause_before(&mut self, index: Option<usize>) {
        self.halt_before = index;
        self.phase = match core::mem::take(&mut self.phase) {
            Phase::Halted(run) => Phase::Running(run),
            other => other,
        };
    }

    #[must_use]
    pub const fn halted(&self) -> bool {
        matches!(self.phase, Phase::Halted(_))
    }

    /// Whether the next advance only halts, playing no frame.
    #[cfg(feature = "gallery")]
    pub(crate) fn halts_next(&self) -> bool {
        self.halt_before.is_some_and(|halt| match &self.phase {
            Phase::Running(run) => run.ops.is_empty() && run.next_step >= halt,
            Phase::Pending { .. } => halt == 0,
            _ => false,
        })
    }

    /// How many frames, one or two, the next update is sure to play and may share.
    #[cfg(feature = "gallery")]
    pub(crate) fn sure_frames(&self) -> u8 {
        let Phase::Running(run) = &self.phase else {
            return 1;
        };
        let mut ahead = run.frames_ahead();
        let two = run.scenes_ready
            && match ahead.next() {
                // Ending an update inside a later step loses the trace point of this one.
                Some(1) => ahead.next() == Some(1),
                first => first.is_some(),
            };
        if two { 2 } else { 1 }
    }

    /// Whether a failure cut the run short.
    pub(crate) fn aborted(&self) -> bool {
        self.run().is_some_and(|run| run.aborted)
    }

    #[cfg(feature = "gallery")]
    pub(crate) fn awaits_checks(&self) -> bool {
        self.run().is_some_and(|run| {
            !run.ops.is_empty()
                && run
                    .ops
                    .iter()
                    .all(|op| matches!(op, Op::CheckHover { .. } | Op::CheckFilled(..)))
        })
    }

    #[cfg(feature = "gallery")]
    pub(crate) fn hold_after_checks(&mut self) -> bool {
        let holds = self.awaits_checks();
        if let Some(run) = self.run_mut() {
            run.hold_before = holds.then_some(run.next_step);
        }
        holds
    }

    fn halt(&mut self) {
        self.phase = match core::mem::take(&mut self.phase) {
            Phase::Running(run) => Phase::Halted(run),
            other => other,
        };
    }

    #[must_use]
    pub fn steps_started(&self) -> usize {
        self.run().map_or(0, |run| run.next_step)
    }

    /// A player with no scenario counts as between steps; a step waiting on a check or target does not.
    #[must_use]
    pub fn at_step_boundary(&self) -> bool {
        self.run().is_none_or(|run| {
            run.picture_frame == PictureFrame::NotPlaying
                && run.ops.iter().all(|op| {
                    !matches!(
                        op,
                        Op::Frame(..)
                            | Op::Character(..)
                            | Op::App { .. }
                            | Op::Window { .. }
                            | Op::Check { waited: 1.., .. }
                            | Op::Act { waited: 1.., .. }
                    )
                })
        })
    }
}

impl Running {
    fn halts_here(&mut self, before: Option<usize>) -> bool {
        let held = self.hold_before.take();
        held.into_iter()
            .chain(before)
            .any(|index| self.next_step >= index)
    }

    /// The frames of each step to come that play whatever the app does and may share an update,
    /// up to the first that is not known to.
    fn frames_ahead(&self) -> impl Iterator<Item = u32> {
        let ops = self.ops.iter().filter(|op| !matches!(op, Op::Caption(_)));
        let queued = ops
            .clone()
            .map_while(|op| match op {
                Op::Frame(_, events) if may_share_update(events) => Some(1),
                _ => None,
            })
            .sum::<u32>();
        let all_queued = ops.count() == queued as usize;
        let planned = self.plan.get(self.next_step..).filter(|_| all_queued);
        core::iter::once(queued)
            .chain(
                planned
                    .unwrap_or_default()
                    .iter()
                    .map_while(steps::shareable_frames),
            )
            .filter(|frames| *frames > 0)
    }
}

/// Other input needs an update to itself: the app sees two frames of one update at once.
fn may_share_update(events: &[SyntheticEvent]) -> bool {
    events
        .iter()
        .all(|event| matches!(event, SyntheticEvent::MoveCursor(_)))
}

fn tracing(player: Option<bevy::ecs::system::Res<ScenarioPlayer>>) -> bool {
    player.is_some_and(|player| player.tracing.is_some())
}

fn trace_point(world: &mut World) {
    let Some(mut player) = world.remove_resource::<ScenarioPlayer>() else {
        return;
    };
    if (!player.halted() || player.aborted())
        && let Some(filter) = player.tracing.clone()
        && let Some(report) = world.get_resource::<ScenarioReport>()
    {
        let (frame, finished) = (report.frames, report.finished);
        let started = if finished {
            report.steps.len()
        } else {
            player.steps_started()
        };
        let boundary = player.at_step_boundary();
        if let Some(trace) = player.trace.as_mut()
            && boundary
            && trace
                .last()
                .is_some_and(|last| started > last.started || (finished && !last.finished))
        {
            let point = TracePoint::take(world, &filter, frame, started, finished);
            trace.push(point);
            trace.read_descriptions(world);
        }
    }
    world.insert_resource(player);
}

fn catching(player: Option<bevy::ecs::system::Res<ScenarioPlayer>>) -> bool {
    player.is_some_and(|player| player.catching.is_some())
}

pub(crate) fn sync_error_handler(world: &mut World) {
    let Some(mut player) = world.remove_resource::<ScenarioPlayer>() else {
        return;
    };
    player.sync_error_handler(world);
    world.insert_resource(player);
}

/// For frames outside a run, so the player must not be active: returns what `frames` returns and
/// the app's panics meanwhile.
pub(crate) fn catch_panics<T>(
    app: &mut App,
    frames: impl FnOnce(&mut App) -> T,
) -> (T, Vec<String>) {
    let catching = catch::install(app.world_mut());
    let value = frames(app);
    let caught = catching.as_ref().map_or_default(catch::Catching::take);
    if let Some(catching) = catching {
        catching.restore(app.world_mut());
    }
    let mut panics = Vec::new();
    keep_new(&mut panics, caught);
    (value, panics)
}

/// A system that panics every frame says the same each time.
fn keep_new(panics: &mut Vec<String>, caught: Vec<String>) {
    for panic in caught {
        if !panics.contains(&panic) {
            panics.push(panic);
        }
    }
}

/// Logs each once, up to a limit: a message may differ every frame.
fn log_panics(logged: &mut Vec<String>, caught: Vec<String>) {
    for panic in caught {
        if logged.len() < LOGGED_PANICS_LIMIT && !logged.contains(&panic) {
            error!("outside a scenario run: {panic}");
            logged.push(panic);
        }
    }
}

fn add_panics(message: &mut String, panics: &[String]) {
    for panic in panics {
        if !message.contains(panic.as_str()) {
            if !message.is_empty() {
                message.push_str("; ");
            }
            message.push_str(panic);
        }
    }
}

pub(crate) fn with_panics(setup: Result<(), String>, panics: &[String]) -> Result<(), String> {
    if panics.is_empty() {
        return setup;
    }
    let mut message = setup.err().unwrap_or_default();
    add_panics(&mut message, panics);
    Err(message)
}

fn last_started_step(report: &ScenarioReport) -> Option<usize> {
    report
        .steps
        .iter()
        .rposition(|record| record.outcome != Outcome::Skipped)
}

fn step_failure(report: &ScenarioReport, index: usize, panics: &[String]) -> String {
    let mut message = match report.steps.get(index).map(|record| &record.outcome) {
        Some(Outcome::Fail(earlier)) => earlier.clone(),
        _ => String::new(),
    };
    add_panics(&mut message, panics);
    message
}

/// Fails the step last started. If none was, adds to the setup's failure, or else to the run's.
pub(crate) fn fail_with_panics(report: &mut ScenarioReport, panics: &[String]) {
    if panics.is_empty() {
        return;
    }
    if let Some(index) = last_started_step(report) {
        let message = step_failure(report, index, panics);
        fail_step(report, index, message);
    } else {
        let failure = match report.setup_failure.as_mut() {
            Some(setup) => setup,
            None => report.run_error.get_or_insert_default(),
        };
        add_panics(failure, panics);
        report.finished = true;
    }
}

fn fail_caught_errors(world: &mut World) {
    let Some(mut player) = world.remove_resource::<ScenarioPlayer>() else {
        return;
    };
    let caught = player.take_caught();
    if caught.is_empty() {
        world.insert_resource(player);
        return;
    }
    if let Some(held) = player.held.as_mut() {
        keep_new(held, caught);
        // A gallery taken over can hold for long, and a message may differ every frame.
        held.truncate(LOGGED_PANICS_LIMIT);
    } else if let Some(logged) = player.between_runs.as_mut() {
        log_panics(logged, caught);
    } else if let Phase::Pending { setup, .. } = &mut player.phase {
        // The report is still the last run's; `begin` would drop what is written there.
        *setup = with_panics(core::mem::replace(setup, Ok(())), &caught);
    } else if let Some(mut report) = world.get_resource_mut::<ScenarioReport>() {
        match (last_started_step(&report), player.run_mut()) {
            (Some(index), Some(run)) => {
                let message = step_failure(&report, index, &caught);
                run.abort(&mut report, index, message);
            }
            (index, _) => {
                fail_with_panics(&mut report, &caught);
                if index.is_none()
                    && let Some(run) = player.run()
                {
                    run.record_expects(&mut report);
                    player.phase = Phase::Idle;
                }
            }
        }
    }
    world.insert_resource(player);
}

fn play(world: &mut World) {
    advance_world(world, true);
}

/// With `settled` false it moves on only to a frame that may share an update, so a hover
/// check or target lookup never sees stale state.
pub(crate) fn advance_world(world: &mut World, settled: bool) {
    let Some(mut player) = world.remove_resource::<ScenarioPlayer>() else {
        return;
    };
    // A release gets an update to itself, so the next run can press the same input anew.
    if !player.send_releases(world) && player.is_active() {
        let mut report = world
            .remove_resource::<ScenarioReport>()
            .unwrap_or_default();
        player.advance(world, &mut report, settled);
        world.insert_resource(report);
    }
    world.insert_resource(player);
}

impl ScenarioPlayer {
    fn begin(
        &mut self,
        world: &mut World,
        report: &mut ScenarioReport,
        scenario: Scenario,
        setup: Result<(), String>,
    ) -> Phase {
        self.trace = self.tracing.clone().map(|filter| {
            let first = TracePoint::take(world, &filter, 0, 0, false);
            let mut trace = ScenarioTrace::new(filter);
            trace.push(first);
            trace.read_descriptions(world);
            trace
        });
        let flat = flatten(scenario.script());
        let plan: Vec<Step> = flat.iter().map(|flat| flat.step.clone()).collect();
        let descriptions = world
            .get_resource::<TargetDescriptions>()
            .cloned()
            .unwrap_or_default();
        let step_words = (0..plan.len())
            .map(|index| step_words(plan.iter(), index, &descriptions))
            .collect();
        *report = ScenarioReport {
            name: scenario.name().into(),
            step_words,
            steps: flat
                .iter()
                .map(|flat| StepRecord {
                    step: flat.step.clone(),
                    group: flat.group.iter().map(|name| (*name).to_owned()).collect(),
                    outcome: Outcome::Skipped,
                    frame: 0,
                })
                .collect(),
            ..ScenarioReport::default()
        };
        let invalid = || {
            let types = world
                .get_resource::<AppTypeRegistry>()
                .map(|types| types.read());
            check_structure(
                scenario.window(),
                scenario.scale(),
                scenario.script(),
                &scenario.expects(),
                types.as_deref(),
            )
            .err()
            .map(|error| error.to_string())
        };
        if let Some(message) = setup.err().or_else(invalid) {
            report.setup_failure = Some(message);
            record_expects(report, &scenario, &[], &descriptions);
            report.frames = 1;
            report.finished = true;
            return Phase::Idle;
        }
        // What the script last did beats the real cursor, so a gallery restart does not depend on the mouse.
        let cursor = world
            .get_resource::<SyntheticInput>()
            .and_then(SyntheticInput::cursor)
            .or_else(|| {
                world
                    .query_filtered::<&Window, With<PrimaryWindow>>()
                    .iter(world)
                    .next()
                    .and_then(Window::cursor_position)
            })
            .unwrap_or(ORIGIN);
        if let Some(mut pictures) = world.get_resource_mut::<Pictures>() {
            pictures.reset();
        }
        Phase::Running(Box::new(Running {
            scenario,
            descriptions,
            plan,
            next_step: 0,
            ops: VecDeque::new(),
            cursor,
            touches: BTreeMap::new(),
            chords: Chords::default(),
            aim: None,
            scrolled: None,
            aborted: false,
            hold_before: None,
            tracing: self.tracing.is_some(),
            detail: Detail::Full,
            resolved: Vec::new(),
            captures: CapturedValues::default(),
            captured: Vec::new(),
            expected: None,
            scenes_waited: 0,
            scenes_ready: false,
            expect_waited: 0,
            picture_frame: PictureFrame::NotPlaying,
        }))
    }

    fn advance(&mut self, world: &mut World, report: &mut ScenarioReport, settled: bool) {
        self.advance_frame(world, report, settled);
        if let Phase::Running(run) | Phase::Halted(run) = &mut self.phase {
            move_targets(&mut self.trace, run);
        }
    }

    fn advance_frame(&mut self, world: &mut World, report: &mut ScenarioReport, settled: bool) {
        self.phase = match core::mem::take(&mut self.phase) {
            Phase::Pending { scenario, setup } => self.begin(world, report, *scenario, setup),
            other => other,
        };
        let Phase::Running(run) = &mut self.phase else {
            return;
        };
        if !settled && run.frames_ahead().next().is_none() {
            return;
        }
        report.frames += 1;
        match run.await_scenes(world, report) {
            SceneWait::Ready => {}
            SceneWait::Waiting => return,
            SceneWait::TimedOut => {
                run.record_expects(report);
                self.phase = Phase::Idle;
                return;
            }
        }
        loop {
            let Some(op) = run.ops.pop_front() else {
                if run.halts_here(self.halt_before) {
                    // This frame did not happen; the next call takes up from here.
                    report.frames -= 1;
                    self.halt();
                    return;
                }
                if run.next_step < run.plan.len() {
                    let index = run.next_step;
                    run.next_step += 1;
                    run.expand(world, report, index);
                    continue;
                }
                if run.finish(world, report) {
                    move_targets(&mut self.trace, run);
                    self.phase = Phase::Idle;
                }
                return;
            };
            match op {
                Op::Frame(step, events) => {
                    run.apply(world, report, &mut self.pressed, step, events);
                    return;
                }
                Op::Character(step, character) => {
                    run.play_character(world, report, &mut self.pressed, step, character);
                    return;
                }
                Op::Act {
                    step,
                    action,
                    timeout,
                    waited,
                } => match run.attempt(world, step, &action, waited < u32::from(timeout)) {
                    Ok(()) => {}
                    Err(NotActionable::Yet(_)) if waited < u32::from(timeout) => {
                        run.ops.push_front(Op::Act {
                            step,
                            action,
                            timeout,
                            waited: waited + 1,
                        });
                        return;
                    }
                    Err(NotActionable::Yet(reason)) => {
                        run.abort(
                            report,
                            step,
                            format!("{reason} (still after {})", frame_count(timeout)),
                        );
                    }
                    Err(NotActionable::Never(reason)) => run.abort(report, step, reason),
                },
                Op::CheckHover {
                    step,
                    widget,
                    label,
                } => run.abort_on_error(report, step, check_hover(world, widget, &label)),
                Op::Check {
                    step,
                    check,
                    waited,
                } => {
                    if run.play_check(world, report, &mut self.trace, step, check, waited) {
                        return;
                    }
                }
                Op::CheckTypable(typing) => run.check_typable(world, report, &typing),
                Op::CheckFilled(typing, text) => run.check_filled(world, report, &typing, &text),
                Op::Caption(text) => report.caption = Some(text),
                Op::App { step, action } => {
                    run.abort_on_error(report, step, action.apply(world));
                    return;
                }
                Op::Window { step, change } => {
                    run.abort_on_error(report, step, change.apply(world));
                    return;
                }
            }
        }
    }
}
