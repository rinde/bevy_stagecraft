//! Recording scenarios offscreen (feature `record`).
//!
//! Without a GPU, set `WGPU_BACKEND=vulkan` and install lavapipe.

use alloc::{collections::BTreeMap, sync::Arc};
use core::{fmt, time::Duration};
use std::{path, path::Path, path::PathBuf};

use bevy::{
    app::{
        App, First, Last, Plugin, PluginGroup, PluginGroupBuilder, PostUpdate, PreUpdate,
        PropagateSet, Startup,
    },
    asset::{Assets, Handle, RenderAssetUsages},
    camera::{
        Camera, CameraUpdateSystems, ImageRenderTarget, NormalizedRenderTarget, Projection,
        RenderTarget,
        visibility::{Visibility, VisibilitySystems},
    },
    core_pipeline::CorePipelinePlugin,
    ecs::{
        change_detection::DetectChangesMut,
        component::Component,
        entity::Entity,
        observer::On,
        query::{Added, With},
        resource::Resource,
        schedule::{IntoScheduleConfigs, SystemSet},
        system::{Commands, IntoSystem, Local, ParamSet, Query, Res, ResMut},
        world::World,
    },
    image::{Image, ImagePlugin},
    math::UVec2,
    picking::{input::PointerInputSettings, pointer::PointerLocation},
    render::{
        RenderPlugin,
        render_resource::{PollType, TextureFormat},
        renderer::RenderDevice,
        view::window::screenshot::{Screenshot, ScreenshotCaptured},
    },
    sprite_render::SpriteRenderPlugin,
    tasks::tick_global_task_pools_on_main_thread,
    time::{TimeSystems, TimeUpdateStrategy},
    ui::{
        ComputedUiRenderTargetInfo, ComputedUiTargetCamera, DefaultUiCamera, IsDefaultUiCamera,
        UiPlugin, UiSystems,
    },
    ui_render::UiRenderPlugin,
    window::{PrimaryWindow, Window, WindowRef},
};

use crate::{
    annotation::TagFilter,
    capture::Frame,
    check::{
        Check, ScreenshotResult, ScreenshotSettings,
        screenshot::{Picture, Pictures},
        suggest::NoiseFilter,
    },
    extension::call_app,
    headless::{
        DEFAULT_SCALE_FACTOR, DEFAULT_WINDOW_SIZE, ExternallyDriven, HeadlessPlugins,
        RenderCameraSupport,
    },
    index::{self, Reel},
    input::{SyntheticInput, SyntheticInputSystems},
    json_report,
    overlay::{CursorOverlayPlugin, OverlayRoot},
    player::{
        Outcome, ScenarioPlayer, ScenarioPlayerPlugin, ScenarioReport, ScenarioSystems,
        catch_panics, fail_with_panics, sync_error_handler, with_panics,
    },
    recording::{create_dir, write_file},
    scenario::{Scenario, Step, flatten},
    trace::ScenarioTrace,
    variant::{Variant, repeated_name},
};

pub use crate::recording::{
    Capture, CaptureMeta, RecordError, RecordingOutcome, ScenarioError, ScenarioRecording,
};

pub const DEFAULT_EVERY: u32 = 10;
/// Updates run before the scenario starts so layout, the glyph atlas and pipelines are in place.
pub const MIN_SETTLE_FRAMES: u32 = 4;
pub const MAX_SETTLE_FRAMES: u32 = 1200;
pub const MAX_DRAIN_FRAMES: u32 = 240;
const READBACK_TIMEOUT: Duration = Duration::from_secs(10);
/// A script that never ends is an error, not a hang.
pub const MAX_SCENARIO_FRAMES: u32 = 1_000_000;
pub const DEFAULT_GROUP: &str = "Scenarios";

/// The picture the window's cameras draw into: a new one each time the window changes its size
/// or scale factor.
#[derive(Resource, Debug, Clone)]
pub struct RecorderTarget(pub Handle<Image>);

/// The scale factor [`RecorderTarget`] is drawn at.
#[derive(Resource, Debug, Clone, Copy)]
struct TargetScale(f32);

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
    /// Stops the clock while a check's picture is awaited, in `First`.
    StopClock,
    /// Spawns [`RecorderTarget`], in `Startup`.
    CreateTarget,
    /// Applies a step's window change, in `PreUpdate`.
    FollowWindow,
    /// Points the cameras at the target, in `PostUpdate`.
    Retarget,
    /// Asks for the recording's frames, in `Last`.
    Capture,
    /// Asks for a check's picture, in `Last`.
    CheckPicture,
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
pub(crate) struct RecorderSupport;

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
            // Bevy leaves these unordered, and their commands set the order UI entities are
            // queried in, so also where glyphs land in the font atlas: that can change a pixel.
            .configure_sets(
                PostUpdate,
                PropagateSet::<ComputedUiTargetCamera>::default()
                    .before(PropagateSet::<ComputedUiRenderTargetInfo>::default()),
            )
            .add_systems(First, show_overlay_again)
            .add_systems(
                First,
                stop_clock_for_picture
                    .in_set(RecorderSystems::StopClock)
                    .before(TimeSystems),
            )
            .add_systems(
                Startup,
                create_target.in_set(RecorderSystems::CreateTarget),
            )
            .add_systems(
                PreUpdate,
                // In the step's frame, before the pointer is used.
                follow_window
                    .in_set(RecorderSystems::FollowWindow)
                    .after(ScenarioSystems::Play)
                    .before(SyntheticInputSystems::Drain),
            )
            .add_systems(
                PostUpdate,
                // Name every set that reads a camera's target: Bevy chains them only weakly.
                hide_overlay_for_picture
                    .before(VisibilitySystems::VisibilityPropagate),
            )
            .add_systems(
                PostUpdate,
                // Follows again, so this frame's picture shows a change the app made itself.
                follow_window
                    .pipe(retarget_cameras)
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
                request_check_picture
                    .in_set(RecorderSystems::CheckPicture)
                    .after(RecorderSystems::Capture),
            );
    }
}

#[derive(Component, Debug, Clone, Copy)]
struct CheckPicture(u32);

fn request_check_picture(
    mut commands: Commands,
    mut pictures: ResMut<Pictures>,
    target: Option<Res<RecorderTarget>>,
    scale: Option<Res<TargetScale>>,
    already: Query<Entity, (With<CaptureMeta>, Added<Screenshot>)>,
) {
    let (Some(target), Some(scale)) = (target, scale) else {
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
    commands.spawn((screenshot(&target.0, scale.0), CheckPicture(token)));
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

/// A headless run waits for no picture, so no time may pass on the app's clock here.
fn stop_clock_for_picture(
    mut pictures: ResMut<Pictures>,
    player: Option<Res<ScenarioPlayer>>,
    mut strategy: ResMut<TimeUpdateStrategy>,
    mut running: Local<Option<TimeUpdateStrategy>>,
) {
    // A run that aborts mid-wait leaves the picture awaited.
    let stop = pictures.is_in_flight() && player.is_some_and(|player| player.is_active());
    pictures.set_clock_stopped(stop);
    if stop {
        let stopped = TimeUpdateStrategy::ManualDuration(Duration::ZERO);
        let previous = core::mem::replace(&mut *strategy, stopped);
        running.get_or_insert(previous);
    } else if let Some(previous) = running.take() {
        *strategy = previous;
    }
}

fn create_target(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut input: ResMut<SyntheticInput>,
) {
    let (size, scale_factor) = windows.iter().next().map_or_else(
        || (UVec2::from(DEFAULT_WINDOW_SIZE), DEFAULT_SCALE_FACTOR),
        picture_of,
    );
    let handle = images.add(target_image(size));
    input.set_target(Some(NormalizedRenderTarget::Image(image_target(
        &handle,
        scale_factor,
    ))));
    commands.insert_resource(RecorderTarget(handle));
    commands.insert_resource(TargetScale(scale_factor));
}

/// The size in physical pixels and the scale factor of the picture a window needs.
fn picture_of(window: &Window) -> (UVec2, f32) {
    let resolution = &window.resolution;
    // A very small scale factor rounds to no pixels, which no texture can have.
    (
        resolution.physical_size().max(UVec2::ONE),
        resolution.scale_factor(),
    )
}

fn target_image(size: UVec2) -> Image {
    let mut image = Image::new_target_texture(size.x, size.y, TextureFormat::Rgba8UnormSrgb, None);
    // Keep the data on the CPU side so the handle is also a normal image.
    image.asset_usage = RenderAssetUsages::default();
    image
}

/// Moves the cameras and the pointers to a new target once the window no longer matches it.
fn follow_window(
    target: Option<ResMut<RecorderTarget>>,
    scale: Option<ResMut<TargetScale>>,
    mut images: ResMut<Assets<Image>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut input: ResMut<SyntheticInput>,
    mut cameras: Query<(&mut Camera, &mut RenderTarget, &mut Projection)>,
    mut pointers: Query<&mut PointerLocation>,
) {
    let (Some(mut target), Some(mut scale), Some(window)) = (target, scale, windows.iter().next())
    else {
        return;
    };
    let (size, scale_factor) = picture_of(window);
    let same_size = images
        .get(&target.0)
        .is_some_and(|image| image.size() == size);
    if same_size && scale.0.to_bits() == scale_factor.to_bits() {
        return;
    }
    let old = image_target(&target.0, scale.0);
    let handle = images.add(target_image(size));
    let new = image_target(&handle, scale_factor);
    let rescale = scale_factor / scale.0;
    for (mut camera, mut render_target, mut projection) in &mut cameras {
        if !matches!(&*render_target, RenderTarget::Image(image) if *image == old) {
            continue;
        }
        *render_target = RenderTarget::Image(new.clone());
        // The new image's asset event comes after the camera update, which would leave this
        // frame laid out for the old size.
        projection.set_changed();
        // Bevy does this for a window that is rescaled, but not for an image.
        if let Some(viewport) = &mut camera.viewport {
            let rescaled = |pixels: UVec2| (pixels.as_vec2() * rescale).as_uvec2();
            viewport.physical_position = rescaled(viewport.physical_position);
            viewport.physical_size = rescaled(viewport.physical_size);
        }
    }
    let new_pointer_target = NormalizedRenderTarget::Image(new);
    // Only a move gives a pointer a new location, and a click may come first.
    for mut pointer in &mut pointers {
        if let Some(location) = &mut pointer.location
            && location.target == NormalizedRenderTarget::Image(old.clone())
        {
            location.target = new_pointer_target.clone();
        }
    }
    input.set_target(Some(new_pointer_target));
    target.0 = handle;
    scale.0 = scale_factor;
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
    scale: Option<Res<TargetScale>>,
    mut cameras: ParamSet<(
        DefaultUiCamera,
        Query<(Entity, &mut RenderTarget), With<Camera>>,
    )>,
    marked: Query<(), With<IsDefaultUiCamera>>,
    primary: Query<Entity, With<PrimaryWindow>>,
) {
    let (Some(target), Some(scale)) = (target, scale) else {
        return;
    };
    let default = cameras.p0().get();
    let primary = primary.iter().next();
    for (entity, mut render_target) in &mut cameras.p1() {
        let to_window = match &*render_target {
            RenderTarget::Window(WindowRef::Primary) => true,
            RenderTarget::Window(WindowRef::Entity(window)) => Some(*window) == primary,
            _ => false,
        };
        if !to_window {
            continue;
        }
        *render_target = RenderTarget::Image(image_target(&target.0, scale.0));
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
    scale: Option<Res<TargetScale>>,
) {
    let frame = report.frames;
    if !captures.enabled || frame == 0 || captures.last_requested == Some(frame) {
        return;
    }
    let (Some(target), Some(scale)) = (target, scale) else {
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
    commands.spawn((screenshot(&target.0, scale.0), meta));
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
    let (Some(target), Some(&TargetScale(scale_factor))) = (
        world.get_resource::<RecorderTarget>().cloned(),
        world.get_resource::<TargetScale>(),
    ) else {
        return;
    };
    if let Some(mut captures) = world.get_resource_mut::<Captures>() {
        captures.expect(meta.frame);
    }
    world.spawn((screenshot(&target.0, scale_factor), meta));
}

#[derive(Debug, Clone)]
pub struct Recording {
    pub directory: PathBuf,
    pub index: PathBuf,
    pub report: PathBuf,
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

pub(crate) fn worth_keeping(scenario: &ScenarioRecording) -> bool {
    scenario.failed()
        || scenario.report().is_some_and(|report| {
            report
                .screenshots
                .iter()
                .any(|record| record.result == ScreenshotResult::Created)
        })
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
    keep_only_failed: bool,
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
            keep_only_failed: false,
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

    /// Two with one name make [`Recorder::record`] and [`Recorder::check`] fail.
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

    /// [`Recorder::record`] writes a folder only for a scenario that failed or wrote a new
    /// baseline.
    #[must_use]
    pub const fn keep_only_failed(mut self) -> Self {
        self.keep_only_failed = true;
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
    /// Fails when two variants have the same name, a file cannot be written or a picture cannot be
    /// encoded. A scenario that cannot
    /// be played to its end is [`RecordingOutcome::Errored`], not an error.
    pub fn record(&self, directory: impl AsRef<Path>) -> Result<Recording, RecordError> {
        self.check_variant_names()?;
        let directory = directory.as_ref();
        create_dir(directory)?;
        let keep_only_failed = self.keep_only_failed;
        let mut written = BTreeMap::new();
        let scenarios = self.run_all(true, |recording, pictures| {
            if keep_only_failed && !worth_keeping(recording) {
                return Ok(());
            }
            let folder = directory.join(&recording.slug);
            let files = index::write_scenario(&folder, pictures, recording)?;
            written.insert(recording.slug.clone(), files);
            recording.folder = true;
            Ok(())
        })?;
        let index = directory.join("index.html");
        let page = index::index_html(&scenarios);
        write_file(&index, page.as_bytes())?;
        let report = directory.join(json_report::REPORT_FILE);
        json_report::write(&report, &scenarios, &written)?;
        Ok(Recording {
            directory: directory.to_path_buf(),
            index,
            report,
            scenarios,
        })
    }

    /// Plays as [`Recorder::record`] does but takes no pictures, traces or files; screenshot checks
    /// still use their baselines.
    ///
    /// # Errors
    ///
    /// [`RecordError::RepeatedVariant`] when two variants have the same name. What goes wrong in a
    /// scenario is in its [`RecordingOutcome`].
    pub fn check(&self) -> Result<Checked, RecordError> {
        self.check_variant_names()?;
        let scenarios = self.run_all(false, |_, _| Ok(()))?;
        Ok(Checked { scenarios })
    }

    fn check_variant_names(&self) -> Result<(), RecordError> {
        repeated_name(&self.variants).map_or(Ok(()), |name| Err(RecordError::RepeatedVariant(name)))
    }

    fn run_all(
        &self,
        capture: bool,
        mut write: impl FnMut(&mut ScenarioRecording, Reel) -> Result<(), RecordError>,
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
            let mut recording = ScenarioRecording {
                name: scenario.name().into(),
                variant: one.variant.name().to_owned(),
                group: one.entry.group.clone(),
                slug,
                tags: scenario.tag_names().to_vec(),
                should_fail: scenario.should_fail_reason().map(str::to_owned),
                folder: false,
                outcome,
            };
            if let Some(pictures) = taken {
                write(&mut recording, pictures)?;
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
        let (width, height) = scenario.window().unwrap_or(DEFAULT_WINDOW_SIZE);
        let mut plugins = RecorderPlugins::default().with_window_size(width, height);
        if let Some(scale_factor) = scenario.scale() {
            plugins = plugins.with_scale_factor(scale_factor);
        }
        let mut app = App::new();
        app.add_plugins(plugins);
        let building = |part: &mut dyn FnMut()| {
            call_app(format_args!("building the app"), part).map_err(ScenarioError::Panicked)
        };
        building(&mut || (self.build)(&mut app))?;
        // Nothing here would advance the player.
        if app.world().contains_resource::<ExternallyDriven>() {
            return Err(ScenarioError::ExternallyDriven);
        }
        building(&mut || {
            app.finish();
            app.cleanup();
        })?;
        let mut played = self.play_built(&mut app, scenario, refused, shared_name, capture);
        // A scenario that errored keeps its own error.
        if let Err(panic) = finish_readbacks(&app)
            && let Ok((report, ..)) = &mut played
        {
            fail_with_panics(report, &[panic]);
        }
        played
    }

    fn play_built(
        &self,
        app: &mut App,
        scenario: &Scenario,
        refused: Option<String>,
        shared_name: Option<String>,
        capture: bool,
    ) -> Result<PlayedScenario, ScenarioError> {
        let name = scenario.name().to_owned();
        if let Some(mut pictures) = app.world_mut().get_resource_mut::<Pictures>() {
            pictures.refuse_baselines(shared_name);
        }

        let ((setup, settled), panics) = catch_panics(app, |app| {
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
            reduce_pictures(app, &mut pictures);
        }
        sync_error_handler(app.world_mut());
        // The app keeps updating until the pictures are back, and may still panic.
        let (drained, panics) = catch_panics(app, |app| Self::drain(app, &mut pictures));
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
            let settled = match settle {
                Some(settled) => call_app(format_args!("the settle closure"), || {
                    settled(app.world_mut())
                })
                .map_err(ScenarioError::Panicked)?,
                None => true,
            };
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

// A readback still pending when the thread ends aborts the process, the app's own included.
// Updating the app until none is left would not end with one that takes a screenshot every frame.
fn finish_readbacks(app: &App) -> Result<(), String> {
    // The app's map callbacks run in the poll. A task's panic stays in the task.
    let waited = app
        .world()
        .get_resource::<RenderDevice>()
        .map_or(Ok(()), |device| {
            call_app(format_args!("waiting for the GPU"), || {
                // A timeout leaves nothing more to try.
                let _ = device.poll(PollType::Wait {
                    submission_index: None,
                    timeout: Some(READBACK_TIMEOUT),
                });
            })
        });
    tick_global_task_pools_on_main_thread();
    waited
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

#[cfg(test)]
#[expect(clippy::expect_used, reason = "tests may panic on a broken setup")]
mod tests {
    #![allow(clippy::panic, reason = "tests may panic")]

    use bevy::{
        app::HierarchyPropagatePlugin,
        camera::Viewport,
        ecs::{schedule::ScheduleBuildSettings, system::RunSystemOnce},
    };

    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn two_variants_with_one_name_are_refused_before_anything_plays() {
        let recorder = Recorder::new(|_app| panic!("played"))
            .scenario(Scenario::new("s"))
            .variants([Variant::new("narrow"), Variant::new("narrow")]);
        let directory = TestDir::new("recorder-repeated_variant").join("out");
        for error in [
            recorder.check().map(drop),
            recorder.record(&directory).map(drop),
        ] {
            assert!(
                matches!(&error, Err(RecordError::RepeatedVariant(name)) if name == "narrow"),
                "{error:?}"
            );
            let text = error.map_err(|error| error.to_string()).err();
            assert!(text.is_some_and(|text| text.contains("`narrow`")));
        }
        assert!(!directory.exists(), "nothing was written");
    }

    #[test]
    #[ignore = "needs a GPU: run by `just test-gpu`"]
    fn gpu_an_externally_driven_app_is_refused_before_it_is_played() {
        let recorder = Recorder::new(|app| {
            app.insert_resource(ExternallyDriven);
        })
        .scenario(Scenario::new("driven elsewhere"));

        let checked = recorder.check();

        let outcome = checked
            .as_ref()
            .ok()
            .and_then(|checked| checked.scenarios.first())
            .map(|scenario| &scenario.outcome);
        assert!(
            matches!(
                outcome,
                Some(RecordingOutcome::Errored(ScenarioError::ExternallyDriven))
            ),
            "{outcome:?}"
        );
    }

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
    fn a_rescale_rescales_the_viewport_of_a_camera_as_it_would_in_a_window() {
        let mut world = World::new();
        world.init_resource::<Assets<Image>>();
        world.init_resource::<SyntheticInput>();
        let handle = world
            .get_resource_mut::<Assets<Image>>()
            .expect("images")
            .add(target_image(UVec2::new(100, 80)));
        let mut window = Window::default();
        window.resolution.set_scale_factor_override(Some(2.0));
        window.resolution.set_physical_resolution(200, 160);
        world.spawn((window, PrimaryWindow));
        let camera = world
            .spawn((
                Camera {
                    viewport: Some(Viewport {
                        physical_position: UVec2::new(10, 20),
                        physical_size: UVec2::new(30, 40),
                        ..Viewport::default()
                    }),
                    ..Camera::default()
                },
                RenderTarget::Image(image_target(&handle, 1.0)),
                Projection::default(),
            ))
            .id();
        world.insert_resource(RecorderTarget(handle));
        world.insert_resource(TargetScale(1.0));

        world.run_system_once(follow_window).expect("it runs");

        let viewport = world
            .get::<Camera>(camera)
            .and_then(|camera| camera.viewport.clone())
            .expect("a viewport");
        assert_eq!(viewport.physical_position, UVec2::new(20, 40));
        assert_eq!(viewport.physical_size, UVec2::new(60, 80));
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

    #[test]
    fn ui_camera_propagates_before_target_info_however_the_rest_is_shuffled() {
        for seed in 0..32 {
            let mut app = App::new();
            app.add_plugins((
                RecorderSupport,
                HierarchyPropagatePlugin::<ComputedUiTargetCamera>::new(PostUpdate),
                HierarchyPropagatePlugin::<ComputedUiRenderTargetInfo>::new(PostUpdate),
            ));
            app.edit_schedule(PostUpdate, |schedule| {
                schedule.set_build_settings(ScheduleBuildSettings {
                    shuffle_seed: Some(seed),
                    ..ScheduleBuildSettings::default()
                });
            });
            let propagations: Vec<bool> = app
                .world_mut()
                .try_schedule_scope(PostUpdate, |world, schedule| {
                    assert!(schedule.initialize(world).is_ok(), "the schedule builds");
                    let systems = schedule.systems().expect("a built schedule");
                    systems
                        .map(|(_, system)| system.name().to_string())
                        .filter(|name| name.contains("propagate::"))
                        .map(|name| name.contains("ComputedUiTargetCamera"))
                        .collect()
                })
                .expect("PostUpdate");
            let cameras = propagations.iter().filter(|camera| **camera).count();
            assert!(cameras > 0 && cameras * 2 == propagations.len());
            assert!(
                propagations.iter().take(cameras).all(|camera| *camera),
                "shuffled by seed {seed}: {propagations:?}"
            );
        }
    }
}
