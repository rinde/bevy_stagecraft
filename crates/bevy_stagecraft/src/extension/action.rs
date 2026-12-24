use core::fmt;

use bevy::{
    ecs::world::World,
    reflect::{CreateTypeData, Reflect},
};

use super::{ActionPoint, AppValue, call_app};

/// Something that happens to the app between two steps, such as a message from a server, on one
/// reflected enum marked `#[reflect(AppAction)]`.
///
/// One type per app: a second one is a load error naming both.
///
/// ```
/// use bevy::prelude::*;
/// use bevy_stagecraft::{AppAction, ReflectAppAction, Step};
///
/// #[derive(Resource)]
/// struct Score(u32);
///
/// #[derive(Reflect, Debug, Clone)]
/// #[reflect(AppAction)]
/// enum GameAction {
///     /// The server reports this score.
///     ServerScores(u32),
/// }
///
/// impl AppAction for GameAction {
///     fn apply(&self, world: &mut World) -> Result<(), String> {
///         match self {
///             Self::ServerScores(score) => world.insert_resource(Score(*score)),
///         }
///         Ok(())
///     }
/// }
///
/// let step = Step::app(GameAction::ServerScores(3));
/// assert_eq!(format!("{step:?}"), "App(ServerScores(3))");
/// ```
pub trait AppAction {
    /// # Errors
    ///
    /// Why it could not be done; the step then fails.
    fn apply(&self, world: &mut World) -> Result<(), String>;
}

/// The type data `#[reflect(AppAction)]` registers.
#[derive(Clone)]
pub struct ReflectAppAction {
    get: fn(&dyn Reflect) -> Option<&dyn AppAction>,
}

impl ReflectAppAction {
    #[must_use]
    pub fn get<'a>(&self, value: &'a dyn Reflect) -> Option<&'a dyn AppAction> {
        (self.get)(value)
    }
}

impl<T: AppAction + Reflect> CreateTypeData<T> for ReflectAppAction {
    fn create_type_data((): ()) -> Self {
        Self {
            get: |value| {
                value
                    .downcast_ref::<T>()
                    .map(|value| -> &dyn AppAction { value })
            },
        }
    }
}

impl fmt::Debug for ReflectAppAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReflectAppAction").finish_non_exhaustive()
    }
}

impl AppValue<ActionPoint> {
    pub(crate) fn apply(&self, world: &mut World) -> Result<(), String> {
        self.typed_in(world, |action, world| {
            call_app(format_args!("the app action `{self}`"), || {
                let applied = action.apply(world);
                // So that a command it queued panics here, not where nothing catches it.
                world.flush();
                applied
            })
        })??
        .map_err(|error| format!("the app action `{self}` failed: {error}"))
    }
}
