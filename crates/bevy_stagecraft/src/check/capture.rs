//! Values a `Capture` step measures, to compare against later. Kept as RON
//! text and a type name; a comparison reads the text against the other side.

use core::fmt;

use bevy::{
    ecs::{component::Component, resource::Resource, world::World},
    reflect::{TypePath, TypeRegistry},
};
use serde::{Deserialize, Serialize};

use super::{
    CapturedValue, Problem, Unit, join_path,
    reading::{Read, Reading},
    reflect,
};
use crate::{
    targets::{Detail, Target},
    wording::TargetDescriptions,
};

/// What a `Capture` step reads from the world, named for later comparison.
///
/// ```ron
/// Capture(name: "views", value: Count(with: ["ItemView"])),
/// Capture(name: "score", value: Resource(path: "Score.0")),
/// Capture(name: "x", value: Component(target: Name("popup"), path: "UiGlobalTransform.0.translation.x")),
/// ```
///
/// ```
/// use bevy_stagecraft::{Measure, Step, Target};
///
/// #[derive(bevy::prelude::Component, bevy::prelude::Reflect)]
/// struct Ghost;
/// let measure = Measure::count::<Ghost>();
/// assert_eq!(measure.to_string(), "count of `Ghost`");
/// let step = Step::capture("ghosts", measure);
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
#[serde(deny_unknown_fields)]
pub enum Measure {
    Count {
        with: Vec<String>,
    },
    Resource {
        path: String,
        #[serde(default, skip_serializing_if = "Unit::is_physical")]
        unit: Unit,
    },
    Component {
        target: Target,
        path: String,
        #[serde(default, skip_serializing_if = "Unit::is_physical")]
        unit: Unit,
    },
}

impl Measure {
    #[must_use]
    pub fn count<C: Component + TypePath>() -> Self {
        Self::Count {
            with: vec![C::short_type_path().to_owned()],
        }
    }

    #[must_use]
    pub fn count_of(with: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::Count {
            with: with.into_iter().map(Into::into).collect(),
        }
    }

    #[must_use]
    pub fn resource<R: Resource + TypePath>(path: &str) -> Self {
        Self::Resource {
            path: join_path(R::short_type_path(), path),
            unit: Unit::Physical,
        }
    }

    #[must_use]
    pub fn component<C: Component + TypePath>(target: Target, path: &str) -> Self {
        Self::Component {
            target,
            path: join_path(C::short_type_path(), path),
            unit: Unit::Physical,
        }
    }

    /// Divides physical values by the primary window's scale factor; a count
    /// is unchanged.
    #[must_use]
    pub const fn logical(mut self) -> Self {
        match &mut self {
            Self::Resource { unit, .. } | Self::Component { unit, .. } => *unit = Unit::Logical,
            Self::Count { .. } => {}
        }
        self
    }

    pub(crate) const fn target(&self) -> Option<&Target> {
        match self {
            Self::Component { target, .. } => Some(target),
            Self::Count { .. } | Self::Resource { .. } => None,
        }
    }

    pub(crate) const fn target_mut(&mut self) -> Option<&mut Target> {
        match self {
            Self::Component { target, .. } => Some(target),
            Self::Count { .. } | Self::Resource { .. } => None,
        }
    }

    pub(crate) fn shape_problem(&self) -> Result<(), Problem> {
        Reading::from(self).shape_problem()
    }

    pub(crate) fn problem(&self, types: &TypeRegistry) -> Result<(), Problem> {
        self.shape_problem()?;
        Reading::from(self).field_type(types).map(|_| ())
    }

    pub(crate) fn read(&self, world: &World) -> Result<CapturedValue, String> {
        let types = reflect::app_types(world)?;
        let types = types.read();
        match Reading::from(self).read(world, &types, Detail::Full)?? {
            Read::Count(count) => Ok(CapturedValue::new(count.to_string(), "usize".into())),
            Read::Field {
                root,
                path,
                field,
                unit,
            } => reflect::capture_field(world, &types, root, path, field, unit),
        }
    }
}

impl Measure {
    pub(crate) fn words(&self, descriptions: &TargetDescriptions) -> String {
        Reading::from(self).worded(&|target| descriptions.describe(target))
    }
}

impl fmt::Display for Measure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&Reading::from(self), f)
    }
}
