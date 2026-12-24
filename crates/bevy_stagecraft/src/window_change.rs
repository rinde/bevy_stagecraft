//! Changes the primary window as a platform does: its resolution, then the messages that make
//! Bevy's cameras, the UI layout and the app's own systems react.

#![expect(
    clippy::redundant_pub_crate,
    reason = "`unreachable_pub` forbids `pub` here"
)]

use bevy::{
    ecs::{entity::Entity, message::Message, query::With, world::World},
    math::{UVec2, Vec2},
    window::{PrimaryWindow, Window, WindowEvent, WindowResized, WindowScaleFactorChanged},
};

use crate::{
    headless::ExternallyDriven,
    input::SyntheticInput,
    script::{check_scale_factor, check_window_size},
};

#[cfg(feature = "record")]
pub(crate) const UNRECORDABLE: &str = "the recorder cannot record a scenario with `Resize` or \
                                       `Rescale` yet, as it draws into one picture of a fixed size; \
                                       run it headless or in the gallery";

#[derive(Debug, Clone, Copy)]
pub(crate) enum WindowChange {
    Resize { width: u32, height: u32 },
    Rescale(f32),
}

impl WindowChange {
    pub(crate) fn apply(self, world: &mut World) -> Result<(), String> {
        #[cfg(feature = "record")]
        if world.contains_resource::<crate::recorder::RecorderTarget>() {
            return Err(UNRECORDABLE.into());
        }
        let Some((window, size, scale_override)) = world
            .query_filtered::<(Entity, &Window), With<PrimaryWindow>>()
            .iter(world)
            .next()
            .map(|(entity, window)| {
                let resolution = &window.resolution;
                (
                    entity,
                    resolution.size(),
                    resolution.scale_factor_override(),
                )
            })
        else {
            return Err("there is no primary window".into());
        };
        match self {
            Self::Resize { width, height } => {
                check_window_size((width, height))?;
                let size = UVec2::new(width, height).as_vec2();
                set_window(world, window, size, scale_override);
            }
            Self::Rescale(scale_factor) => {
                check_scale_factor(scale_factor)?;
                set_window(world, window, size, Some(scale_factor));
                keep_pointer(world, window);
            }
        }
        Ok(())
    }
}

/// The window keeps the cursor in physical pixels and the script's pointer is logical. The
/// gallery shows that pointer itself, and here would move the person's.
fn keep_pointer(world: &mut World, window: Entity) {
    if world.contains_resource::<ExternallyDriven>() {
        return;
    }
    let cursor = world
        .get_resource::<SyntheticInput>()
        .and_then(SyntheticInput::cursor);
    if let Some(mut window) = world.get_mut::<Window>(window)
        && cursor.is_some()
    {
        window.set_cursor_position(cursor);
    }
}

/// `size` is in logical pixels. Sends nothing when the window already is as asked.
pub(crate) fn set_window(
    world: &mut World,
    entity: Entity,
    size: Vec2,
    scale_override: Option<f32>,
) {
    let Some(mut window) = world.get_mut::<Window>(entity) else {
        return;
    };
    let resolution = &window.resolution;
    let (old_scale, old_physical) = (resolution.scale_factor(), resolution.physical_size());
    let new_scale = scale_override.unwrap_or_else(|| resolution.base_scale_factor());
    let physical = (size * new_scale).round().as_uvec2();
    let rescaled = new_scale.to_bits() != old_scale.to_bits();
    let resized = physical != old_physical;
    if resolution.scale_factor_override() != scale_override {
        window.resolution.set_scale_factor_override(scale_override);
    }
    if resized {
        window
            .resolution
            .set_physical_resolution(physical.x, physical.y);
    }
    let (width, height) = (window.width(), window.height());
    if rescaled {
        send(
            world,
            WindowScaleFactorChanged {
                window: entity,
                scale_factor: f64::from(new_scale),
            },
        );
    }
    if resized {
        send(
            world,
            WindowResized {
                window: entity,
                width,
                height,
            },
        );
    }
}

/// Bevy's backend sends each both ways, as systems read one or the other.
fn send<M: Message + Clone + Into<WindowEvent>>(world: &mut World, message: M) {
    world.write_message(message.clone());
    world.write_message::<WindowEvent>(message.into());
}
