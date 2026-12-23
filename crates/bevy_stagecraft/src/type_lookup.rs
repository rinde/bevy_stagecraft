//! Finding a type by name through Bevy's type registry, below both the checks and the targets.

#![expect(
    clippy::redundant_pub_crate,
    reason = "`unreachable_pub` forbids `pub` here"
)]

use bevy::{
    ecs::{
        component::ComponentId,
        reflect::{AppTypeRegistry, ReflectComponent, ReflectResource},
        world::World,
    },
    reflect::{TypePathTable, TypeRegistration, TypeRegistry},
    state::reflect::ReflectState,
};

use crate::problem::Problem;

const MAX_SUGGESTIONS: usize = 3;

const MIN_CLOSE_EDITS: usize = 2;

const CHARACTERS_PER_EDIT: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Counted,
    Resource,
    Component,
    State,
}

impl Role {
    pub(crate) fn fits(self, registration: &TypeRegistration) -> bool {
        match self {
            Self::Counted => true,
            Self::Resource => {
                registration.data::<ReflectResource>().is_some()
                    && registration.data::<ReflectComponent>().is_some()
            }
            Self::Component => registration.data::<ReflectComponent>().is_some(),
            Self::State => registration.data::<ReflectState>().is_some(),
        }
    }

    fn mismatch(self, name: &str) -> String {
        match self {
            Self::Counted => format!("`{name}` cannot be counted"),
            Self::Resource => {
                format!("`{name}` is not a reflected resource; add `#[reflect(Resource)]`")
            }
            Self::Component => {
                format!("`{name}` is not a reflected component; add `#[reflect(Component)]`")
            }
            Self::State => format!(
                "`{name}` is not a reflected state; register it with `app.register_type_state::<{name}>()`"
            ),
        }
    }
}

pub(crate) fn find_type<'r>(
    types: &'r TypeRegistry,
    name: &str,
    role: Role,
) -> Result<&'r TypeRegistration, Problem> {
    let found = types
        .get_with_short_type_path(name)
        .or_else(|| types.get_with_type_path(name));
    match found {
        Some(registration) if role.fits(registration) => Ok(registration),
        Some(_) => Err(Problem::Other(role.mismatch(name))),
        None if types.is_ambiguous(name) => {
            let mut paths: Vec<&str> = types
                .iter()
                .map(|registration| registration.type_info().type_path_table())
                .filter(|table| table.short_path() == name)
                .map(TypePathTable::path)
                .collect();
            paths.sort_unstable();
            let paths: Vec<String> = paths.iter().map(|path| format!("`{path}`")).collect();
            Err(Problem::Other(format!(
                "`{name}` names more than one registered type ({}); write its full type path",
                paths.join(", ")
            )))
        }
        None => Err(Problem::UnknownType {
            name: name.to_owned(),
            suggestions: close_names(
                name,
                types
                    .iter()
                    .filter(|registration| role.fits(registration))
                    .map(|registration| registration.type_info().type_path_table().short_path()),
            ),
        }),
    }
}

/// Closest first, ties by name: never hash order.
pub(crate) fn close_names<'a>(
    wanted: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    let wanted_lower = wanted.to_lowercase();
    let limit = (wanted.chars().count() / CHARACTERS_PER_EDIT).max(MIN_CLOSE_EDITS);
    let mut scored: Vec<(usize, &str)> = candidates
        .into_iter()
        .map(|candidate| {
            (
                edit_distance(&wanted_lower, &candidate.to_lowercase()),
                candidate,
            )
        })
        .filter(|(distance, _)| *distance <= limit)
        .collect();
    scored.sort_unstable();
    scored.dedup();
    scored
        .into_iter()
        .take(MAX_SUGGESTIONS)
        .map(|(_, name)| name.to_owned())
        .collect()
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (row, from) in a.chars().enumerate() {
        let mut current = Vec::with_capacity(b.len() + 1);
        current.push(row + 1);
        for (column, to) in b.iter().enumerate() {
            let substitute = previous.get(column).copied().unwrap_or(0) + usize::from(from != *to);
            let delete = previous.get(column + 1).copied().unwrap_or(0) + 1;
            let insert = current.last().copied().unwrap_or(0) + 1;
            current.push(substitute.min(delete).min(insert));
        }
        previous = current;
    }
    previous.last().copied().unwrap_or(0)
}

pub(crate) fn app_types(world: &World) -> Result<&AppTypeRegistry, String> {
    world
        .get_resource::<AppTypeRegistry>()
        .ok_or_else(|| "the world has no type registry (`AppTypeRegistry`)".to_owned())
}

/// `None` when the type is registered but no entity ever had it.
pub(crate) fn component_id(world: &World, name: &str) -> Result<Option<ComponentId>, String> {
    let registry = app_types(world)?;
    let id = find_type(&registry.read(), name, Role::Component)
        .map(TypeRegistration::type_id)
        .map_err(|problem| problem.message())?;
    Ok(world.components().get_id(id))
}

pub(crate) fn check_component_type(types: &TypeRegistry, name: &str) -> Result<(), Problem> {
    find_type(types, name, Role::Component).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_names_come_closest_first_and_leave_out_distant_ones() {
        assert_eq!(
            close_names("Gost", ["Ghost", "Host", "Score", "Ghosts"]),
            ["Ghost", "Host", "Ghosts"]
        );
        assert_eq!(close_names("Editor", ["Camera", "Window"]).len(), 0);
    }
}
