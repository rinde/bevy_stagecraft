//! Recording scenarios offscreen (feature `record`).
//!
//! Without a GPU, set `WGPU_BACKEND=vulkan` and install lavapipe.

use alloc::{collections::BTreeMap, sync::Arc};
use core::fmt;
use std::{fs, io, path, path::Path, path::PathBuf};

use bevy::{
    app::{App, First, Last, Plugin, PluginGroup, PluginGroupBuilder, PostUpdate, Startup},
    asset::{Assets, Handle, RenderAssetUsages},
    camera::{
        Camera, CameraUpdateSystems, ImageRenderTarget, NormalizedRenderTarget, RenderTarget,
        visibility::{Visibility, VisibilitySystems},
    },
    core_pipeline::CorePipelinePlugin,
    ecs::{
        component::Component,
        entity::Entity,
        observer::On,
        query::{Added, With},
        resource::Resource,
        schedule::{IntoScheduleConfigs, SystemSet},
        system::{Commands, ParamSet, Query, Res, ResMut},
        world::World,
    },
    image::{Image, ImagePlugin},
    picking::input::PointerInputSettings,
    render::{
        RenderPlugin,
        render_resource::TextureFormat,
        view::window::screenshot::{Screenshot, ScreenshotCaptured},
    },
    sprite_render::SpriteRenderPlugin,
    ui::{DefaultUiCamera, IsDefaultUiCamera, UiPlugin, UiSystems},
    ui_render::UiRenderPlugin,
    window::{PrimaryWindow, Window, WindowRef},
};

use crate::{
    annotation::{Disabled, TagFilter},
    capture::{CaptureError, Frame},
    check::{
        Check, ScreenshotSettings,
        screenshot::{Picture, Pictures},
        suggest::NoiseFilter,
    },
    headless::{DEFAULT_SCALE_FACTOR, DEFAULT_WINDOW_SIZE, HeadlessPlugins, RenderCameraSupport},
    index::{self, Reel},
    input::SyntheticInput,
    overlay::{CursorOverlayPlugin, OverlayRoot},
    player::{
        Outcome, ScenarioPlayer, ScenarioPlayerPlugin, ScenarioReport, ScenarioStatus,
        ScenarioSystems, catch_panics, fail_with_panics, sync_error_handler, with_panics,
    },
    scenario::{Scenario, Step, flatten},
    trace::ScenarioTrace,
    variant::Variant,
};

pub const DEFAULT_EVERY: u32 = 10;
/// Updates run before the scenario starts so layout, the glyph atlas and pipelines are in place.
pub const MIN_SETTLE_FRAMES: u32 = 4;
pub const MAX_SETTLE_FRAMES: u32 = 1200;
pub const MAX_DRAIN_FRAMES: u32 = 240;
/// A script that never ends is an error, not a hang.
pub const MAX_SCENARIO_FRAMES: u32 = 1_000_000;
pub const DEFAULT_GROUP: &str = "Scenarios";

#[derive(Resource, Debug, Clone)]
pub struct RecorderTarget(pub Handle<Image>);

#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct CaptureMeta {
    /// `0` is before the first step.
    pub frame: u32,
    pub failed: bool,
}

#[derive(Debug, Clone)]
pub struct Capture {
    pub meta: CaptureMeta,
    pub frame: Frame,
}

#[derive(Resource, Debug, Default)]
pub struct Captures {
    /// `0` means only at step boundaries and the end.
    pub every: u32,
    pub enabled: bool,
    requested: u32,
    received: u32,
    last_requested: Option<u32>,
    /// The frame of each picture still to come.
    awaited: Vec<u32>,
    done: BTreeMap<u32, Capture>,
}

impl Captures {
    #[must_use]
    pub const fn outstanding(&self) -> u32 {
        self.requested.saturating_sub(self.received)
    }

    fn expect(&mut self, frame: u32) {
        self.requested += 1;
        self.awaited.push(frame);
    }

    fn store(&mut self, capture: Capture) {
        let frame = capture.meta.frame;
        if let Some(at) = self.awaited.iter().position(|&awaited| awaited == frame) {
            self.awaited.swap_remove(at);
        }
        self.received += 1;
        self.done.insert(frame, capture);
    }

    fn first_awaited(&self) -> Option<u32> {
        self.awaited.iter().copied().min()
    }

    /// A [`Recorder`] takes them out while it plays.
    pub fn captures(&self) -> impl Iterator<Item = &Capture> {
        self.done.values()
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecorderSystems {
    Retarget,
    Capture,
}

/// Do not add [`ScenarioPlayerPlugin`] or [`CursorOverlayPlugin`] again; cameras render to an image
/// and the primary window stays virtual.
#[derive(Debug, Clone, Copy)]
pub struct RecorderPlugins {
    window_size: (u32, u32),
    scale_factor: f32,
}

impl Default for RecorderPlugins {
    fn default() -> Self {
        Self {
            window_size: DEFAULT_WINDOW_SIZE,
            scale_factor: DEFAULT_SCALE_FACTOR,
        }
    }
}

impl RecorderPlugins {
    #[must_use]
    pub const fn with_window_size(mut self, width: u32, height: u32) -> Self {
        self.window_size = (width, height);
        self
    }

    /// A value that is not finite and above zero is ignored.
    #[must_use]
    pub const fn with_scale_factor(mut self, scale_factor: f32) -> Self {
        if scale_factor.is_finite() && scale_factor > 0.0 {
            self.scale_factor = scale_factor;
        }
        self
    }
}

impl PluginGroup for RecorderPlugins {
    fn build(self) -> PluginGroupBuilder {
        let (width, height) = self.window_size;
        HeadlessPlugins::default()
            .with_window_size(width, height)
            .with_scale_factor(self.scale_factor)
            .build()
            // The render plugin brings the render crate's camera plugin.
            .disable::<RenderCameraSupport>()
            .add_before::<ImagePlugin>(RenderPlugin {
                // Without this, frame 0 differs from run to run.
                synchronous_pipeline_compilation: true,
                ..RenderPlugin::default()
            })
            .add_after::<ImagePlugin>(CorePipelinePlugin)
            // `bevy_ui_render` borrows the sprite renderer's image bookkeeping.
            .add_after::<UiPlugin>(SpriteRenderPlugin)
            .add_after::<SpriteRenderPlugin>(UiRenderPlugin)
            .add(ScenarioPlayerPlugin)
            .add(CursorOverlayPlugin)
            .add(RecorderSupport)
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct RecorderSupport;

impl Plugin for RecorderSupport {
    fn build(&self, app: &mut App) {
        app.init_resource::<Captures>()
            .init_resource::<Pictures>()
            .init_resource::<ScreenshotSettings>()
            // The synthetic pointer writes `PointerInput` itself; Bevy's mouse and touch picking
            // would add a second one aimed at the window.
            .insert_resource(PointerInputSettings {
                is_mouse_enabled: false,
                is_touch_enabled: false,
            })
            .add_observer(store_capture)
            .add_observer(store_check_picture)
            .add_systems(First, show_overlay_again)
            .add_systems(Startup, create_target)
            .add_systems(
                PostUpdate,
                // Name every set that reads a camera's target: Bevy chains them only weakly.
                hide_overlay_for_picture
                    .before(VisibilitySystems::VisibilityPropagate),
            )
            .add_systems(
                PostUpdate,
                retarget_cameras
                    .in_set(RecorderSystems::Retarget)
                    .before(CameraUpdateSystems)
                    .before(UiSystems::Prepare)
                    .before(UiSystems::Propagate)
                    .before(UiSystems::Layout),
            )
            .add_systems(
                Last,
                // After the trace point, so a point's frame gets its picture.
                request_frames
                    .in_set(RecorderSystems::Capture)
                    .after(ScenarioSystems::Trace),
            )
            .add_systems(
                Last,
                request_check_picture.after(RecorderSystems::Capture),
            );
    }
}

#[derive(Component, Debug, Clone, Copy)]
struct CheckPicture(u32);

fn request_check_picture(
    mut commands: Commands,
    mut pictures: ResMut<Pictures>,
    target: Option<Res<RecorderTarget>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    already: Query<Entity, (With<CaptureMeta>, Added<Screenshot>)>,
) {
    let Some(target) = target else {
        return;
    };
    let Some(token) = pictures.begin_taking() else {
        return;
    };
    // Bevy keeps one screenshot per target per frame; reuse the recording's picture.
    if let Some(entity) = already.iter().next() {
        commands.entity(entity).insert(CheckPicture(token));
        return;
    }
    let scale_factor = windows
        .iter()
        .next()
        .map_or(DEFAULT_SCALE_FACTOR, |window| {
            window.resolution.scale_factor()
        });
    commands.spawn((screenshot(&target.0, scale_factor), CheckPicture(token)));
}

fn store_check_picture(
    event: On<ScreenshotCaptured>,
    requests: Query<&CheckPicture>,
    mut pictures: ResMut<Pictures>,
) {
    let Ok(request) = requests.get(event.entity) else {
        return;
    };
    let picture = Frame::from_image(&event.image)
        .map(|frame| Picture {
            width: frame.width(),
            height: frame.height(),
            rgba: frame.rgba().to_vec(),
        })
        .map_err(|error| format!("the picture could not be read: {error}"));
    pictures.deliver(request.0, picture);
}

fn hide_overlay_for_picture(
    mut pictures: ResMut<Pictures>,
    mut roots: Query<(Entity, &mut Visibility), With<OverlayRoot>>,
) {
    if !pictures.is_wanted() {
        return;
    }
    let mut hidden = Vec::new();
    for (entity, mut visibility) in &mut roots {
        hidden.push((entity, *visibility));
        *visibility = Visibility::Hidden;
    }
    pictures.hide(hidden);
}

fn show_overlay_again(mut pictures: ResMut<Pictures>, mut roots: Query<&mut Visibility>) {
    for (entity, before) in pictures.take_hidden() {
        if let Ok(mut visibility) = roots.get_mut(entity) {
            *visibility = before;
        }
    }
}

fn create_target(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut input: ResMut<SyntheticInput>,
) {
    let (width, height, scale_factor) = windows.iter().next().map_or(
        (
            DEFAULT_WINDOW_SIZE.0,
            DEFAULT_WINDOW_SIZE.1,
            DEFAULT_SCALE_FACTOR,
        ),
        |window| {
            (
                window.resolution.physical_width(),
                window.resolution.physical_height(),
                window.resolution.scale_factor(),
            )
        },
    );
    let mut image = Image::new_target_texture(width, height, TextureFormat::Rgba8UnormSrgb, None);
    // Keep the data on the CPU side so the handle is also a normal image.
    image.asset_usage = RenderAssetUsages::default();
    let handle = images.add(image);
    input.set_target(Some(NormalizedRenderTarget::Image(image_target(
        &handle,
        scale_factor,
    ))));
    commands.insert_resource(RecorderTarget(handle));
}

/// The cameras' and the pointer's targets must be equal, scale factor included.
fn image_target(handle: &Handle<Image>, scale_factor: f32) -> ImageRenderTarget {
    ImageRenderTarget {
        handle: handle.clone(),
        scale_factor,
    }
}

/// A camera rendering to an image is never Bevy's default UI camera, so mark the one that
/// would have been; otherwise the UI vanishes from the picture.
fn retarget_cameras(
    mut commands: Commands,
    target: Option<Res<RecorderTarget>>,
    mut cameras: ParamSet<(
        DefaultUiCamera,
        Query<(Entity, &mut RenderTarget), With<Camera>>,
    )>,
    marked: Query<(), With<IsDefaultUiCamera>>,
    primary: Query<(Entity, &Window), With<PrimaryWindow>>,
) {
    let Some(target) = target else {
        return;
    };
    let default = cameras.p0().get();
    let primary = primary.iter().next();
    let scale_factor = primary.map_or(DEFAULT_SCALE_FACTOR, |(_, window)| {
        window.resolution.scale_factor()
    });
    let primary = primary.map(|(entity, _)| entity);
    for (entity, mut render_target) in &mut cameras.p1() {
        let to_window = match &*render_target {
            RenderTarget::Window(WindowRef::Primary) => true,
            RenderTarget::Window(WindowRef::Entity(window)) => Some(*window) == primary,
            _ => false,
        };
        if !to_window {
            continue;
        }
        *render_target = RenderTarget::Image(image_target(&target.0, scale_factor));
        if default == Some(entity) && marked.is_empty() {
            commands.entity(entity).insert(IsDefaultUiCamera);
        }
    }
}

fn request_frames(
    mut commands: Commands,
    mut captures: ResMut<Captures>,
    report: Res<ScenarioReport>,
    player: Res<ScenarioPlayer>,
    target: Option<Res<RecorderTarget>>,
    windows: Query<&Window, With<PrimaryWindow>>,
) {
    let frame = report.frames;
    if !captures.enabled || frame == 0 || captures.last_requested == Some(frame) {
        return;
    }
    let Some(target) = target else {
        return;
    };
    let stepped = report
        .steps
        .iter()
        .any(|record| record.frame == frame && !matches!(record.outcome, Outcome::Skipped));
    let on_interval = captures.every != 0 && frame.is_multiple_of(captures.every);
    let traced = player
        .trace()
        .and_then(|trace| trace.last())
        .is_some_and(|point| point.frame == frame);
    if !stepped && !on_interval && !traced && !report.finished {
        return;
    }
    let meta = CaptureMeta {
        frame,
        failed: has_failed(&report),
    };
    captures.last_requested = Some(frame);
    captures.expect(frame);
    let scale_factor = windows
        .iter()
        .next()
        .map_or(DEFAULT_SCALE_FACTOR, |window| {
            window.resolution.scale_factor()
        });
    commands.spawn((screenshot(&target.0, scale_factor), meta));
}

/// Name the image with the cameras' scale factor: Bevy keys the output by the whole target,
/// and any other one is black.
fn screenshot(handle: &Handle<Image>, scale_factor: f32) -> Screenshot {
    Screenshot(RenderTarget::Image(image_target(handle, scale_factor)))
}

fn has_failed(report: &ScenarioReport) -> bool {
    !report.failures().is_empty()
}

fn store_capture(
    event: On<ScreenshotCaptured>,
    metas: Query<&CaptureMeta>,
    mut captures: ResMut<Captures>,
) {
    let Some(meta) = metas.get(event.entity).ok().cloned() else {
        return;
    };
    match Frame::from_image(&event.image) {
        Ok(frame) => captures.store(Capture { meta, frame }),
        Err(error) => {
            bevy::log::error!("a recorded frame could not be read: {error}");
        }
    }
}

/// The picture comes back after the next update.
pub fn request_capture(world: &mut World, meta: CaptureMeta) {
    let Some(target) = world.get_resource::<RecorderTarget>().cloned() else {
        return;
    };
    if let Some(mut captures) = world.get_resource_mut::<Captures>() {
        captures.expect(meta.frame);
    }
    let scale_factor = world
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .iter(world)
        .next()
        .map_or(DEFAULT_SCALE_FACTOR, |window| {
            window.resolution.scale_factor()
        });
    world.spawn((screenshot(&target.0, scale_factor), meta));
}

#[derive(Debug)]
#[non_exhaustive]
pub enum RecordError {
    Io(PathBuf, io::Error),
    Capture(CaptureError),
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(path, error) => write!(f, "{}: {error}", path.display()),
            Self::Capture(error) => write!(f, "{error}"),
        }
    }
}

impl core::error::Error for RecordError {}

impl From<CaptureError> for RecordError {
    fn from(error: CaptureError) -> Self {
        Self::Capture(error)
    }
}

/// Why one scenario could not be played to its end; the others still run.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScenarioError {
    NeverSettled,
    NeverFinished,
    /// Probably no usable GPU; try `WGPU_BACKEND=vulkan` with lavapipe.
    NoPictures {
        missing: u32,
    },
}

impl fmt::Display for ScenarioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NeverSettled => write!(f, "the app never settled"),
            Self::NeverFinished => write!(f, "the scenario never finished"),
            Self::NoPictures { missing } => write!(
                f,
                "{missing} picture(s) never came back from the GPU; is there a (software) Vulkan \
                 driver and is WGPU_BACKEND set?"
            ),
        }
    }
}

impl core::error::Error for ScenarioError {}

#[derive(Debug, Clone)]
pub enum RecordingOutcome {
    Played {
        report: Box<ScenarioReport>,
        pictures: usize,
        trace: Option<ScenarioTrace>,
    },
    /// Its variant does not run it.
    Skipped,
    Disabled(Disabled),
    Errored(ScenarioError),
}

#[derive(Debug, Clone)]
pub struct ScenarioRecording {
    pub name: String,
    pub group: String,
    pub slug: String,
    pub tags: Vec<String>,
    pub should_fail: Option<String>,
    pub outcome: RecordingOutcome,
}

impl ScenarioRecording {
    /// A skipped or disabled scenario counts as passed, as a [`crate::FileResult`] does.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.status().is_success()
    }

    #[must_use]
    pub fn failed(&self) -> bool {
        !self.passed()
    }

    #[must_use]
    pub fn failed_as_expected(&self) -> bool {
        self.status() == ScenarioStatus::FailedAsExpected
    }

    #[must_use]
    pub fn status(&self) -> ScenarioStatus {
        match &self.outcome {
            RecordingOutcome::Played { report, .. } => report.status(self.should_fail.is_some()),
            RecordingOutcome::Skipped | RecordingOutcome::Disabled(_) => ScenarioStatus::Passed,
            RecordingOutcome::Errored(_) => ScenarioStatus::Failed,
        }
    }

    #[must_use]
    pub const fn skipped(&self) -> bool {
        matches!(self.outcome, RecordingOutcome::Skipped)
    }

    #[must_use]
    pub const fn is_disabled(&self) -> bool {
        matches!(self.outcome, RecordingOutcome::Disabled(_))
    }

    #[must_use]
    pub const fn report(&self) -> Option<&ScenarioReport> {
        match &self.outcome {
            RecordingOutcome::Played { report, .. } => Some(report),
            _ => None,
        }
    }

    #[must_use]
    pub const fn trace(&self) -> Option<&ScenarioTrace> {
        match &self.outcome {
            RecordingOutcome::Played { trace, .. } => trace.as_ref(),
            _ => None,
        }
    }

    #[must_use]
    pub const fn pictures(&self) -> usize {
        match &self.outcome {
            RecordingOutcome::Played { pictures, .. } => *pictures,
            _ => 0,
        }
    }

    /// Why [`Self::failed`]; empty when it passed.
    #[must_use]
    pub fn failures(&self) -> Vec<String> {
        match &self.outcome {
            RecordingOutcome::Played { report, .. } => {
                report.failure_lines(self.should_fail.as_deref())
            }
            RecordingOutcome::Errored(error) => vec![error.to_string()],
            RecordingOutcome::Skipped | RecordingOutcome::Disabled(_) => Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Recording {
    pub directory: PathBuf,
    pub index: PathBuf,
    pub scenarios: Vec<ScenarioRecording>,
}

impl Recording {
    #[must_use]
    pub fn any_failed(&self) -> bool {
        self.scenarios.iter().any(ScenarioRecording::failed)
    }
}

#[derive(Debug, Clone)]
pub struct Checked {
    pub scenarios: Vec<ScenarioRecording>,
}

impl Checked {
    #[must_use]
    pub fn any_failed(&self) -> bool {
        self.scenarios.iter().any(ScenarioRecording::failed)
    }
}

type PlayedScenario = (ScenarioReport, Reel, Option<ScenarioTrace>);
type SettleFn = dyn Fn(&mut World) -> bool + Send + Sync;
type BuildFn = dyn Fn(&mut App) + Send + Sync;

struct Entry {
    group: String,
    scenario: Scenario,
}

struct Planned<'a> {
    entry: &'a Entry,
    variant: &'a Variant,
    scenario: Scenario,
}

impl Planned<'_> {
    fn runs(&self) -> bool {
        self.entry.scenario.disabled().is_none() && !self.variant.skips(&self.entry.scenario)
    }

    /// The scenario name and base directory it takes baselines from, if it takes any.
    fn baselines(&self) -> Option<(&str, PathBuf)> {
        (self.runs() && has_screenshot(&self.scenario)).then(|| {
            // Joined to `.` because `absolute` refuses the empty path a bare file name gives.
            let directory =
                Path::new(".").join(self.scenario.base_dir().unwrap_or_else(|| Path::new("")));
            let directory = path::absolute(&directory).unwrap_or(directory);
            (self.scenario.name(), directory)
        })
    }
}

fn has_screenshot(scenario: &Scenario) -> bool {
    flatten(scenario.script())
        .iter()
        .any(|flat| matches!(flat.step, Step::Check(check) if check.has_screenshot()))
        || scenario.expects().iter().any(Check::has_screenshot)
}

/// Why each scenario may not use its baselines: others in the run would overwrite them.
fn shared_names(planned: &[Planned<'_>]) -> Vec<Option<String>> {
    let mut groups: BTreeMap<(&str, PathBuf), Vec<&str>> = BTreeMap::new();
    for one in planned {
        if let Some(key) = one.baselines() {
            groups.entry(key).or_default().push(&one.entry.group);
        }
    }
    planned
        .iter()
        .map(|one| {
            let (name, directory) = one.baselines()?;
            let sharing = groups.get(&(name, directory))?;
            (sharing.len() > 1).then(|| shared_name_message(name, sharing))
        })
        .collect()
}

fn shared_name_message(name: &str, groups: &[&str]) -> String {
    let mut distinct: Vec<String> = Vec::new();
    for group in groups {
        let quoted = format!("`{group}`");
        if !distinct.contains(&quoted) {
            distinct.push(quoted);
        }
    }
    let plural = if distinct.len() == 1 { "" } else { "s" };
    format!(
        "{} scenarios are named `{name}`, have a screenshot check and share a base directory, in \
         the group{plural} {}: their baselines would overwrite each other, so give each its own \
         name",
        groups.len(),
        distinct.join(", ")
    )
}

pub struct Recorder {
    build: Arc<BuildFn>,
    entries: Vec<Entry>,
    settle: Option<Arc<SettleFn>>,
    every: u32,
    noise: NoiseFilter,
    variants: Vec<Variant>,
    tags: TagFilter,
}

impl fmt::Debug for Recorder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Recorder")
            .field("scenarios", &self.entries.len())
            .field("every", &self.every)
            .finish_non_exhaustive()
    }
}

impl Recorder {
    pub fn new(build: impl Fn(&mut App) + Send + Sync + 'static) -> Self {
        Self {
            build: Arc::new(build),
            entries: Vec::new(),
            settle: None,
            every: DEFAULT_EVERY,
            noise: NoiseFilter::default(),
            variants: vec![Variant::default()],
            tags: TagFilter::default(),
        }
    }

    #[must_use]
    pub fn scenario(self, scenario: Scenario) -> Self {
        self.grouped(DEFAULT_GROUP, scenario)
    }

    #[must_use]
    pub fn grouped(mut self, group: impl Into<String>, scenario: Scenario) -> Self {
        self.entries.push(Entry {
            group: group.into(),
            scenario,
        });
        self
    }

    /// Name variants differently: two with one name share an index title.
    #[must_use]
    pub fn variants(mut self, variants: impl IntoIterator<Item = Variant>) -> Self {
        self.variants = variants.into_iter().collect();
        self
    }

    #[must_use]
    pub fn with_tag_filter(mut self, tags: TagFilter) -> Self {
        self.tags = tags;
        self
    }

    #[must_use]
    pub const fn every(mut self, frames: u32) -> Self {
        self.every = frames;
        self
    }

    #[must_use]
    pub fn with_noise_filter(mut self, noise: NoiseFilter) -> Self {
        self.noise = noise;
        self
    }

    /// At least [`MIN_SETTLE_FRAMES`] updates run whatever it says, and only those after a failed
    /// setup.
    #[must_use]
    pub fn settle(mut self, settled: impl Fn(&mut World) -> bool + Send + Sync + 'static) -> Self {
        self.settle = Some(Arc::new(settled));
        self
    }

    /// # Errors
    ///
    /// Fails when a file cannot be written or a picture cannot be encoded. A scenario that cannot
    /// be played to its end is [`RecordingOutcome::Errored`], not an error.
    pub fn record(&self, directory: impl AsRef<Path>) -> Result<Recording, RecordError> {
        let directory = directory.as_ref();
        create_dir(directory)?;
        let scenarios = self.run_all(true, |recording, pictures| {
            index::write_scenario(&directory.join(&recording.slug), pictures, recording)
        })?;
        let index = directory.join("index.html");
        write_file(&index, index::index_html(&scenarios).as_bytes())?;
        Ok(Recording {
            directory: directory.to_path_buf(),
            index,
            scenarios,
        })
    }

    /// Plays as [`Recorder::record`] does but takes no pictures, traces or files; screenshot checks
    /// still use their baselines.
    ///
    /// # Errors
    ///
    /// None today: what goes wrong in a scenario is in its [`RecordingOutcome`].
    pub fn check(&self) -> Result<Checked, RecordError> {
        let scenarios = self.run_all(false, |_, _| Ok(()))?;
        Ok(Checked { scenarios })
    }

    fn run_all(
        &self,
        capture: bool,
        mut write: impl FnMut(&ScenarioRecording, Reel) -> Result<(), RecordError>,
    ) -> Result<Vec<ScenarioRecording>, RecordError> {
        let planned: Vec<Planned<'_>> = self
            .entries
            .iter()
            .filter(|entry| self.tags.matches(entry.scenario.tag_names()))
            .flat_map(|entry| {
                self.variants.iter().map(move |variant| Planned {
                    entry,
                    variant,
                    scenario: variant.varied(&entry.scenario),
                })
            })
            .collect();
        let shared = shared_names(&planned);
        let mut used = Vec::new();
        let mut scenarios = Vec::new();
        for (one, shared_name) in planned.iter().zip(shared) {
            let scenario = &one.scenario;
            let slug = unique_slug(scenario.name(), &mut used);
            let (outcome, taken) = self.outcome(one, shared_name, capture);
            let recording = ScenarioRecording {
                name: scenario.name().into(),
                group: one.entry.group.clone(),
                slug,
                tags: scenario.tag_names().to_vec(),
                should_fail: scenario.should_fail_reason().map(str::to_owned),
                outcome,
            };
            if let Some(pictures) = taken {
                write(&recording, pictures)?;
            }
            scenarios.push(recording);
        }
        Ok(scenarios)
    }

    fn outcome(
        &self,
        planned: &Planned<'_>,
        shared_name: Option<String>,
        capture: bool,
    ) -> (RecordingOutcome, Option<Reel>) {
        let (written, variant) = (&planned.entry.scenario, planned.variant);
        if let Some(disabled) = written.disabled() {
            return (RecordingOutcome::Disabled(disabled), None);
        }
        if variant.skips(written) {
            return (RecordingOutcome::Skipped, None);
        }
        let refused = variant.problem(written).map(|problem| problem.to_string());
        match self.play(&planned.scenario, refused, shared_name, capture) {
            Ok((report, pictures, trace)) => {
                let outcome = RecordingOutcome::Played {
                    report: Box::new(report),
                    pictures: pictures.len(),
                    trace,
                };
                (outcome, Some(pictures))
            }
            Err(error) => (RecordingOutcome::Errored(error), None),
        }
    }

    /// `refused` is why the scenario may not run in its variant; the report is then a failed setup.
    fn play(
        &self,
        scenario: &Scenario,
        refused: Option<String>,
        shared_name: Option<String>,
        capture: bool,
    ) -> Result<PlayedScenario, ScenarioError> {
        let name = scenario.name().to_owned();
        let (width, height) = scenario.window().unwrap_or(DEFAULT_WINDOW_SIZE);
        let mut plugins = RecorderPlugins::default().with_window_size(width, height);
        if let Some(scale_factor) = scenario.scale() {
            plugins = plugins.with_scale_factor(scale_factor);
        }
        let mut app = App::new();
        app.add_plugins(plugins);
        (self.build)(&mut app);
        app.finish();
        app.cleanup();
        if let Some(mut pictures) = app.world_mut().get_resource_mut::<Pictures>() {
            pictures.refuse_baselines(shared_name);
        }

        let ((setup, settled), panics) = catch_panics(&mut app, |app| {
            scenario.fit_rem_size(app.world_mut());
            let mut setup = refused.map_or_else(|| scenario.run_setup(app.world_mut()), Err);
            if setup.is_ok() {
                match scenario.run_view_catching(app.world_mut()) {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => bevy::log::warn!(
                        "scenario `{name}`: the view could not be arranged: {error}"
                    ),
                    Err(panic) => setup = Err(panic),
                }
            }
            // A closure that waits for what the setup builds would never hold after a failed one.
            let settle = self.settle.as_deref().filter(|_| setup.is_ok());
            let settled = Self::settle_app(app, settle);

            if capture {
                if let Some(mut captures) = app.world_mut().get_resource_mut::<Captures>() {
                    captures.every = self.every;
                    captures.enabled = true;
                }
                request_capture(
                    app.world_mut(),
                    CaptureMeta {
                        frame: 0,
                        failed: false,
                    },
                );
                app.update();
            }
            (setup, settled)
        });
        // A panic can keep the app from settling; report the panic then.
        if panics.is_empty() {
            settled?;
        }
        if let Some(mut player) = app.world_mut().get_resource_mut::<ScenarioPlayer>() {
            if capture {
                player.enable_trace(self.noise.clone());
            }
            player.start_after_setup(scenario.clone(), with_panics(setup, &panics));
        }
        // A panic in the first update should be caught too.
        sync_error_handler(app.world_mut());
        let mut pictures = Reel::default();
        let mut frames = 0;
        while app
            .world()
            .get_resource::<ScenarioPlayer>()
            .is_some_and(ScenarioPlayer::is_active)
        {
            frames += 1;
            if frames > MAX_SCENARIO_FRAMES {
                return Err(ScenarioError::NeverFinished);
            }
            app.update();
            reduce_pictures(&mut app, &mut pictures);
        }
        sync_error_handler(app.world_mut());
        // The app keeps updating until the pictures are back, and may still panic.
        let (drained, panics) = catch_panics(&mut app, |app| Self::drain(app, &mut pictures));
        // A panic can keep a picture from arriving; report the panic then.
        if panics.is_empty() {
            drained?;
        }
        let mut report = app
            .world()
            .get_resource::<ScenarioReport>()
            .cloned()
            .unwrap_or_default();
        fail_with_panics(&mut report, &panics);
        let trace = app
            .world_mut()
            .get_resource_mut::<ScenarioPlayer>()
            .and_then(|mut player| player.take_trace());
        Ok((report, pictures, trace))
    }

    fn settle_app(app: &mut App, settle: Option<&SettleFn>) -> Result<(), ScenarioError> {
        for frame in 1..=MAX_SETTLE_FRAMES {
            app.update();
            let settled = settle.is_none_or(|settled| settled(app.world_mut()));
            if settled && frame >= MIN_SETTLE_FRAMES {
                return Ok(());
            }
        }
        Err(ScenarioError::NeverSettled)
    }

    fn drain(app: &mut App, pictures: &mut Reel) -> Result<(), ScenarioError> {
        let outstanding = |app: &App| {
            app.world()
                .get_resource::<Captures>()
                .map_or(0, Captures::outstanding)
        };
        for _ in 0..MAX_DRAIN_FRAMES {
            if outstanding(app) == 0 {
                reduce_pictures(app, pictures);
                return Ok(());
            }
            app.update();
        }
        reduce_pictures(app, pictures);
        match outstanding(app) {
            0 => Ok(()),
            missing => Err(ScenarioError::NoPictures { missing }),
        }
    }
}

fn reduce_pictures(app: &mut App, pictures: &mut Reel) {
    let Some(mut captures) = app.world_mut().get_resource_mut::<Captures>() else {
        return;
    };
    for capture in core::mem::take(&mut captures.done).into_values() {
        pictures.insert(&capture);
    }
    pictures.encode_before(captures.first_awaited());
}

fn unique_slug(name: &str, used: &mut Vec<String>) -> String {
    let mut slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    slug = slug
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() {
        slug = "scenario".into();
    }
    let base = slug.clone();
    let mut number = 2;
    while used.contains(&slug) {
        slug = format!("{base}-{number}");
        number += 1;
    }
    used.push(slug.clone());
    slug
}

pub(crate) fn create_dir(path: &Path) -> Result<(), RecordError> {
    fs::create_dir_all(path).map_err(|error| RecordError::Io(path.to_path_buf(), error))
}

pub(crate) fn write_file(path: &Path, bytes: &[u8]) -> Result<(), RecordError> {
    fs::write(path, bytes).map_err(|error| RecordError::Io(path.to_path_buf(), error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_directory_safe_and_unique() {
        let mut used = Vec::new();
        assert_eq!(
            unique_slug("Click the Pause button!", &mut used),
            "click-the-pause-button"
        );
        assert_eq!(
            unique_slug("Click the pause button", &mut used),
            "click-the-pause-button-2"
        );
        assert_eq!(
            unique_slug("???", &mut used),
            "scenario",
            "nothing usable left"
        );
    }

    #[test]
    fn the_first_awaited_frame_is_the_lowest_one_still_to_come() {
        let mut captures = Captures::default();
        for frame in [0, 6, 6, 12] {
            captures.expect(frame);
        }
        let arrive = |captures: &mut Captures, frame| {
            captures.store(Capture {
                meta: CaptureMeta {
                    frame,
                    failed: false,
                },
                frame: Frame::filled(1, 1, [0; 4]),
            });
            captures.first_awaited()
        };
        assert_eq!(arrive(&mut captures, 12), Some(0));
        assert_eq!(arrive(&mut captures, 0), Some(6));
        assert_eq!(arrive(&mut captures, 6), Some(6), "asked for twice");
        assert_eq!(arrive(&mut captures, 6), None);
        assert_eq!(captures.outstanding(), 0);
    }

    #[test]
    fn only_scenarios_that_would_overwrite_each_other_are_refused_their_baselines() {
        let home = |name: &str| Scenario::new(name).expect_check(Check::screenshot("home"));
        let recorder = Recorder::new(|_app| {})
            .grouped("A", home("Recording").with_base_dir("."))
            .grouped(
                "B",
                Scenario::new("Recording")
                    .step(Step::group("end", [Step::check(Check::screenshot("home"))])),
            )
            .grouped("C", Scenario::new("Recording"))
            .grouped("D", home("Recording").with_base_dir("elsewhere"))
            .grouped("E", home("Recording").skip("later"))
            .grouped("F", home("Other"))
            .grouped("G", home("Recording").with_base_dir(""));
        let variant = Variant::default();
        let planned: Vec<_> = recorder
            .entries
            .iter()
            .map(|entry| Planned {
                entry,
                variant: &variant,
                scenario: variant.varied(&entry.scenario),
            })
            .collect();

        let shared = shared_names(&planned);

        let refused: Vec<_> = shared.iter().map(Option::is_some).collect();
        assert_eq!(refused, [true, true, false, false, false, false, true]);
        assert_eq!(
            shared.first().cloned().flatten().as_deref(),
            Some(
                "3 scenarios are named `Recording`, have a screenshot check and share a base \
                 directory, in the groups `A`, `B`, `G`: their baselines would overwrite each \
                 other, so give each its own name"
            )
        );
    }

    #[test]
    fn a_report_with_only_a_setup_or_run_error_has_failed() {
        assert!(!has_failed(&ScenarioReport::default()));
        assert!(has_failed(&ScenarioReport {
            run_error: Some("boom".into()),
            ..ScenarioReport::default()
        }));
        assert!(has_failed(&ScenarioReport {
            setup_failure: Some("no save".into()),
            ..ScenarioReport::default()
        }));
    }
}
