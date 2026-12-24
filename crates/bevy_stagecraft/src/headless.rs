use core::time::Duration;

use bevy::{
    app::{PluginGroup, PluginGroupBuilder},
    asset::AssetPlugin,
    camera::CameraPlugin,
    ecs::{schedule::SystemSet, system::ScheduleSystem},
    gizmos::GizmoPlugin,
    image::{ImagePlugin, TextureAtlasPlugin},
    input::InputPlugin,
    input_focus::{InputDispatchPlugin, InputFocusPlugin},
    math::{UVec2, Vec2},
    mesh::MeshPlugin,
    picking::{
        DefaultPickingPlugins, PickingSystems,
        events::{PointerState, pointer_events},
        hover::{update_is_directly_hovered, update_is_hovered},
    },
    platform::time::Instant,
    prelude::{
        App, IntoScheduleConfigs, Local, MinimalPlugins, Plugin, PreUpdate, Res, ResMut, Resource,
        Window, WindowPlugin, not, resource_exists,
    },
    render::texture::ManualTextureViews,
    text::TextPlugin,
    time::TimeUpdateStrategy,
    transform::TransformPlugin,
    ui::UiPlugin,
    ui_widgets::UiWidgetsPlugins,
    window::{ExitCondition, WindowResolution},
};

use crate::{check::screenshot::Pictures, input::SyntheticInputPlugin};

/// Logical pixels.
pub const DEFAULT_WINDOW_SIZE: (u32, u32) = (1280, 720);

pub const DEFAULT_SCALE_FACTOR: f32 = 1.0;

pub const FRAME_STEP: Duration = Duration::from_nanos(1_000_000_000 / 60);

/// Real time that may pass before picking reads its clock; must stay under half a `FRAME_STEP`.
const CLICK_MARGIN: Duration = Duration::from_millis(8);

/// Runs a real Bevy app, UI included, with no GPU and no display. Register
/// resources the render plugins would provide yourself; do not silence systems
/// by downgrading the error handler.
#[derive(Debug, Clone, Copy)]
pub struct HeadlessPlugins {
    window_size: (u32, u32),
    scale_factor: f32,
}

impl Default for HeadlessPlugins {
    fn default() -> Self {
        Self {
            window_size: DEFAULT_WINDOW_SIZE,
            scale_factor: DEFAULT_SCALE_FACTOR,
        }
    }
}

impl HeadlessPlugins {
    #[must_use]
    pub const fn with_window_size(mut self, width: u32, height: u32) -> Self {
        self.window_size = (width, height);
        self
    }

    #[must_use]
    pub const fn window_size(&self) -> (u32, u32) {
        self.window_size
    }

    /// Ignores a value that is not finite and above zero.
    #[must_use]
    pub const fn with_scale_factor(mut self, scale_factor: f32) -> Self {
        if scale_factor.is_finite() && scale_factor > 0.0 {
            self.scale_factor = scale_factor;
        }
        self
    }

    #[must_use]
    pub const fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    fn resolution(&self) -> WindowResolution {
        let (width, height) = self.window_size;
        let mut resolution = WindowResolution::new(width, height);
        resolution.set_scale_factor_override(Some(self.scale_factor));
        let physical = (UVec2::new(width, height).as_vec2() * Vec2::splat(self.scale_factor))
            .round()
            .as_uvec2();
        resolution.set_physical_resolution(physical.x, physical.y);
        resolution
    }
}

impl PluginGroup for HeadlessPlugins {
    fn build(self) -> PluginGroupBuilder {
        let resolution = self.resolution();
        PluginGroupBuilder::start::<Self>()
            .add_group(MinimalPlugins)
            .add(AssetPlugin::default())
            .add(WindowPlugin {
                primary_window: Some(Window {
                    resolution,
                    ..Window::default()
                }),
                exit_condition: ExitCondition::DontExit,
                close_when_requested: false,
                ..WindowPlugin::default()
            })
            .add(InputPlugin)
            .add(TransformPlugin)
            .add(ImagePlugin::default())
            .add(TextureAtlasPlugin)
            .add(MeshPlugin)
            .add(CameraPlugin)
            // Without it UI picking finds no viewport and only hits the window.
            .add(RenderCameraSupport)
            .add(TextPlugin)
            .add(UiPlugin)
            .add_group(DefaultPickingPlugins)
            .add_group(UiWidgetsPlugins)
            .add(InputFocusPlugin)
            .add(InputDispatchPlugin)
            .add(GizmoPlugin)
            .add(FixedTimePlugin)
            .add(SyntheticInputPlugin)
    }
}

/// Present in a runner whose updates are script frames, whatever their real pace.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub(crate) struct ScriptFrameUpdates;

/// Present when something else, such as the gallery, advances the script.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub(crate) struct ExternallyDriven;

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct RenderCameraSupport;

impl Plugin for RenderCameraSupport {
    fn build(&self, app: &mut App) {
        app.init_resource::<ManualTextureViews>()
            .add_plugins(bevy::render::camera::CameraPlugin);
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct FixedTimePlugin;

impl Plugin for FixedTimePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(TimeUpdateStrategy::ManualDuration(FRAME_STEP))
            .init_resource::<ScriptFrameUpdates>();
        // The gallery times them itself, by the frames each update plays.
        add_click_timing(
            app,
            time_clicks_in_script_frames.run_if(not(resource_exists::<ExternallyDriven>)),
        );
    }
}

/// Where presses and clicks are timed in script frames, in `PreUpdate` before `pointer_events`.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClickTimingSystems;

/// As late as possible: a stall before `pointer_events` counts as time held.
pub(crate) fn add_click_timing<M>(
    app: &mut App,
    system: impl IntoScheduleConfigs<ScheduleSystem, M>,
) {
    app.add_systems(
        PreUpdate,
        system
            .in_set(ClickTimingSystems)
            .after(PickingSystems::Backend)
            .after(update_is_hovered)
            .after(update_is_directly_hovered)
            .before(pointer_events),
    );
}

/// Bevy times presses and clicks with `Instant::now()`, whatever the app's clock says.
fn time_clicks_in_script_frames(
    state: Option<ResMut<PointerState>>,
    pictures: Option<Res<Pictures>>,
    mut last_update: Local<Option<Instant>>,
) {
    let frames = u8::from(!pictures.is_some_and(|pictures| pictures.clock_stopped()));
    age_clicks(state, &mut last_update, Some(frames));
}

/// Ages every press and click by `frames` script frames since the last update; `None` leaves
/// them on real time. Call in every update, so that `last_update` never lags.
pub(crate) fn age_clicks(
    state: Option<ResMut<PointerState>>,
    last_update: &mut Option<Instant>,
    frames: Option<u8>,
) {
    let now = Instant::now();
    let Some(last) = last_update.replace(now) else {
        return;
    };
    let (Some(mut state), Some(frames)) = (state, frames) else {
        return;
    };
    for button in state.pointer_buttons.values_mut() {
        for (_, pressed_at, _) in button.pressing.values_mut() {
            *pressed_at = frames_older(*pressed_at, last, now, frames);
        }
        for (clicked_at, _) in button.clicking.values_mut() {
            *clicked_at = frames_older(*clicked_at, last, now, frames);
        }
    }
}

/// Rounds the age to whole frames, so that no jitter adds up from update to update.
fn frames_older(instant: Instant, last_update: Instant, now: Instant, more: u8) -> Instant {
    let age_at_last_update = last_update
        .saturating_duration_since(instant)
        .saturating_add(CLICK_MARGIN);
    let frames =
        age_at_last_update.saturating_add(FRAME_STEP / 2).as_nanos() / FRAME_STEP.as_nanos();
    let age = FRAME_STEP
        .saturating_mul(
            u32::try_from(frames)
                .unwrap_or(u32::MAX)
                .saturating_add(more.into()),
        )
        .saturating_sub(CLICK_MARGIN);
    now.checked_sub(age).unwrap_or(instant)
}

#[cfg(test)]
mod tests {
    use std::thread;

    use bevy::prelude::{Camera2d, Node, On, PointerClick, Resource, Vec2, World, px};

    use super::*;
    use crate::{Scenario, Step, Target};

    #[derive(Resource, Default)]
    struct Counts(Vec<u8>);

    fn spawn_pad(world: &mut World) {
        world.init_resource::<Counts>();
        world.spawn(Camera2d);
        world
            .spawn(Node {
                width: px(100),
                height: px(100),
                ..Node::default()
            })
            .observe(|click: On<PointerClick>, mut counts: ResMut<Counts>| {
                counts.0.push(click.count);
            });
    }

    #[test]
    fn a_stall_before_picking_does_not_split_a_double_click_of_exactly_the_interval() {
        const STALL: Duration = Duration::from_millis(5);
        let scenario = Scenario::new("stalled").setup(spawn_pad).steps([
            Step::move_to(Target::screen(Vec2::splat(50.0))),
            Step::click(),
            Step::wait(29),
            Step::click(),
        ]);
        let mut app = scenario.headless_app();
        app.add_systems(
            PreUpdate,
            (|| thread::sleep(STALL))
                .after(time_clicks_in_script_frames)
                .before(pointer_events),
        );

        let report = scenario.run_in(&mut app);

        assert!(report.passed(), "{:?}", report.failures());
        let counts = app
            .world()
            .get_resource::<Counts>()
            .map(|counts| &*counts.0);
        assert_eq!(counts, Some([1, 2].as_slice()));
    }
}
