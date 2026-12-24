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
        DefaultPickingPlugins, PickingSettings, PickingSystems,
        events::{PointerState, pointer_events},
        hover::{update_is_directly_hovered, update_is_hovered},
        pointer::{PointerButton, PointerId},
    },
    platform::{collections::HashMap, time::Instant},
    prelude::{
        App, Entity, IntoScheduleConfigs, Local, MinimalPlugins, Plugin, PreUpdate, Res, ResMut,
        Resource, Window, WindowPlugin, not, resource_exists,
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

/// Taken off each age for the real time until picking reads its clock; keep it under half a
/// `FRAME_STEP`.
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

/// As late as possible: a stall before `pointer_events` counts as time a button is held.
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
    settings: Option<Res<PickingSettings>>,
    pictures: Option<Res<Pictures>>,
    mut clock: Local<ClickClock>,
) {
    let frames = u8::from(!pictures.is_some_and(|pictures| pictures.clock_stopped()));
    age_clicks(state, settings, &mut clock, Some(frames));
}

#[derive(Default)]
pub(crate) struct ClickClock {
    last_update: Option<Instant>,
    /// Clicks stamped with the present, by the stamp written and the age it stands for.
    recent: HashMap<(PointerId, PointerButton, Entity), (Instant, Duration)>,
}

/// Ages every press and click by `frames` script frames since the last update; `None` leaves
/// them on real time. Call in every update, so that `clock` never lags.
pub(crate) fn age_clicks(
    state: Option<ResMut<PointerState>>,
    settings: Option<Res<PickingSettings>>,
    clock: &mut ClickClock,
    frames: Option<u8>,
) {
    let now = Instant::now();
    let recent = core::mem::take(&mut clock.recent);
    let Some(last) = clock.last_update.replace(now) else {
        return;
    };
    let Some(mut state) = state else {
        return;
    };
    let interval = settings.map_or_else(
        || PickingSettings::default().multi_click_interval,
        |settings| settings.multi_click_interval,
    );
    for (&(pointer, button), buttons) in &mut state.pointer_buttons {
        if let Some(frames) = frames {
            for (_, pressed_at, _) in buttons.pressing.values_mut() {
                let age = older(last.saturating_duration_since(*pressed_at), frames);
                *pressed_at = now.checked_sub(age).unwrap_or(*pressed_at);
            }
        }
        for (&entity, (clicked_at, _)) in &mut buttons.clicking {
            let key = (pointer, button, entity);
            let kept = recent
                .get(&key)
                .filter(|(stamp, _)| stamp == clicked_at)
                .map(|&(_, age)| age);
            let Some(frames) = frames else {
                if let Some(age) = kept {
                    *clicked_at = last.checked_sub(age).unwrap_or(*clicked_at);
                }
                continue;
            };
            let age = older(
                kept.unwrap_or_else(|| last.saturating_duration_since(*clicked_at)),
                frames,
            );
            // Picking compares with a later `now`: stamped by its age, a stall splits the click.
            if age <= interval {
                *clicked_at = now;
                clock.recent.insert(key, (now, age));
            } else {
                *clicked_at = now.checked_sub(age).unwrap_or(*clicked_at);
            }
        }
    }
}

/// Rounds the age to whole frames, so that no jitter adds up from update to update.
fn older(age: Duration, more: u8) -> Duration {
    let age = age.saturating_add(CLICK_MARGIN);
    let frames = age.saturating_add(FRAME_STEP / 2).as_nanos() / FRAME_STEP.as_nanos();
    FRAME_STEP
        .saturating_mul(
            u32::try_from(frames)
                .unwrap_or(u32::MAX)
                .saturating_add(more.into()),
        )
        .saturating_sub(CLICK_MARGIN)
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
        const STALL: Duration = Duration::from_millis(20);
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

    #[derive(Resource, Default)]
    struct Driven(Option<u8>);

    #[test]
    fn a_click_handed_back_to_real_time_keeps_its_age() {
        const FRAMES: u8 = 20;
        let mut app = App::new();
        app.init_resource::<PointerState>()
            .init_resource::<Driven>()
            .add_systems(
                PreUpdate,
                |driven: Res<Driven>, state: ResMut<PointerState>, mut clock: Local<ClickClock>| {
                    age_clicks(Some(state), None, &mut clock, driven.0);
                },
            );
        app.update();
        let entity = app.world_mut().spawn_empty().id();
        let age_after = |app: &mut App, frames| {
            app.insert_resource(Driven(frames));
            app.update();
            let now = Instant::now();
            app.world()
                .get_resource::<PointerState>()
                .and_then(|state| state.get(PointerId::Mouse, PointerButton::Primary))
                .and_then(|button| button.clicking.get(&entity))
                .map(|(clicked_at, _)| now.saturating_duration_since(*clicked_at))
        };
        if let Some(mut state) = app.world_mut().get_resource_mut::<PointerState>() {
            state
                .get_mut(PointerId::Mouse, PointerButton::Primary)
                .clicking
                .insert(entity, (Instant::now(), 1));
        }

        let scripted = age_after(&mut app, Some(FRAMES));
        let real = age_after(&mut app, None);

        let aged = (FRAME_STEP * u32::from(FRAMES)).saturating_sub(CLICK_MARGIN);
        assert!(scripted.is_some_and(|age| age < aged), "{scripted:?}");
        assert!(real.is_some_and(|age| age >= aged), "{real:?}");
    }
}
