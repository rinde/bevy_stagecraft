//! The counts and fields that both a [`Check`](super::Check) and a [`Measure`] read.

use core::fmt;

use bevy::{
    ecs::world::World,
    reflect::{Reflect, TypeRegistration, TypeRegistry},
};

use super::{
    Measure, NameTarget, Problem, Role, Unit, as_written, field_registration, find_type, reflect,
    root_of,
};
use crate::targets::{Detail, Target};

#[derive(Debug, Clone, Copy)]
pub(super) enum Reading<'a> {
    Count {
        with: &'a [String],
    },
    Resource {
        path: &'a str,
        unit: Unit,
    },
    Component {
        target: &'a Target,
        path: &'a str,
        unit: Unit,
    },
}

pub(super) enum Read<'w, 'a> {
    Count(usize),
    Field {
        root: &'w dyn Reflect,
        path: &'a str,
        field: &'a str,
        unit: Unit,
    },
}

impl<'a> From<&'a Measure> for Reading<'a> {
    fn from(measure: &'a Measure) -> Self {
        match measure {
            Measure::Count { with } => Self::Count { with },
            Measure::Resource { path, unit } => Self::Resource { path, unit: *unit },
            Measure::Component { target, path, unit } => Self::Component {
                target,
                path,
                unit: *unit,
            },
        }
    }
}

impl<'a> Reading<'a> {
    pub(super) fn shape_problem(self) -> Result<(), Problem> {
        match self {
            Self::Count { with: [] } => Err(Problem::Other(NO_COMPONENT.into())),
            Self::Count { .. } | Self::Resource { .. } | Self::Component { .. } => Ok(()),
        }
    }

    /// The path and role of the field read; `None` for a count.
    pub(super) const fn field_path(self) -> Option<(&'a str, Role)> {
        match self {
            Self::Count { .. } => None,
            Self::Resource { path, .. } => Some((path, Role::Resource)),
            Self::Component { path, .. } => Some((path, Role::Component)),
        }
    }

    /// Looks up every type named, and returns the field's; `None` for a count.
    pub(super) fn field_type(
        self,
        types: &TypeRegistry,
    ) -> Result<Option<&TypeRegistration>, Problem> {
        let (path, role, unit) = match self {
            Self::Count { with } => {
                for name in with {
                    find_type(types, name, Role::Counted)?;
                }
                return Ok(None);
            }
            Self::Resource { path, unit } => (path, Role::Resource, unit),
            Self::Component { path, unit, .. } => (path, Role::Component, unit),
        };
        let field = field_registration(types, path, role)?;
        if unit.is_logical() {
            reflect::check_logical(field)?;
        }
        Ok(Some(field))
    }

    /// The outer error says it cannot be read at all; the inner one that the
    /// world does not have it now, which may change.
    pub(super) fn read<'w>(
        self,
        world: &'w World,
        types: &TypeRegistry,
        detail: Detail,
    ) -> Result<Result<Read<'w, 'a>, String>, String> {
        let (target, path, unit) = match self {
            Self::Count { with } => {
                let registrations = with
                    .iter()
                    .map(|name| find_type(types, name, Role::Counted))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|problem| problem.message())?;
                if registrations.is_empty() {
                    return Err(NO_COMPONENT.into());
                }
                return Ok(Ok(Read::Count(reflect::count(world, &registrations))));
            }
            Self::Resource { path, unit } => (None, path, unit),
            Self::Component { target, path, unit } => (Some(target), path, unit),
        };
        Ok(
            root_of(world, types, target, path, detail)?.map(|(root, field)| Read::Field {
                root,
                path,
                field,
                unit,
            }),
        )
    }
}

const NO_COMPONENT: &str = "a count needs at least one component";

impl Reading<'_> {
    pub(super) fn worded(&self, name_of: NameTarget<'_>) -> String {
        let logical = |unit: Unit| if unit.is_logical() { "logical " } else { "" };
        match *self {
            Self::Count { with } => {
                let names: Vec<String> = with.iter().map(|name| format!("`{name}`")).collect();
                format!("count of {}", names.join(" and "))
            }
            Self::Resource { path, unit } => format!("{}`{path}`", logical(unit)),
            Self::Component { target, path, unit } => {
                format!("{}`{path}` of {}", logical(unit), name_of(target))
            }
        }
    }
}

impl fmt::Display for Reading<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.worded(&as_written))
    }
}
