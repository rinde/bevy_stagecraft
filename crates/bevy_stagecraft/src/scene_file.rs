//! Loads a saved world, below both [`save`](crate::save), which writes one, and the setups
//! that start from one.

use core::{any::TypeId, fmt};
use std::{
    fs,
    path::{Path, PathBuf},
};

use bevy::{
    asset::{AssetPath, AssetServer, LoadFromPath, UntypedHandle},
    ecs::{entity::EntityHashMap, reflect::AppTypeRegistry, world::World},
    world_serialization::serde::WorldDeserializer,
};
use serde::de::DeserializeSeed as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveError(String);

impl SaveError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl core::error::Error for SaveError {}

/// Resources are replaced, entities are spawned anew.
///
/// # Errors
///
/// [`SaveError`] when the text is not a saved world, names a type `world` does not
/// know, or the world has no type registry.
pub fn load_scene_ron(world: &mut World, text: &str) -> Result<(), SaveError> {
    let registry = world
        .get_resource::<AppTypeRegistry>()
        .ok_or_else(|| SaveError::new("the world has no type registry"))?
        .clone();
    let mut loader = Loader(world.get_resource::<AssetServer>().cloned());
    let mut deserializer = ron::de::Deserializer::from_str(text)
        .map_err(|error| SaveError::new(format!("not a saved world: {error}")))?;
    let saved = WorldDeserializer {
        type_registry: &registry.read(),
        load_from_path: &mut loader,
    }
    .deserialize(&mut deserializer)
    .map_err(|error| SaveError::new(format!("not a saved world: {error}")))?;
    saved
        .write_to_world_with(world, &mut EntityHashMap::default(), &registry.read())
        .map_err(|error| SaveError::new(format!("the saved world cannot be loaded: {error}")))
}

struct Loader(Option<AssetServer>);

impl LoadFromPath for Loader {
    fn load_from_path_erased(
        &mut self,
        type_id: TypeId,
        path: AssetPath<'static>,
    ) -> UntypedHandle {
        self.0.as_mut().map_or_else(
            || UntypedHandle::default_for_type(type_id),
            |server| server.load_from_path_erased(type_id, path),
        )
    }
}

/// # Errors
///
/// [`SaveError`] when the file cannot be read or does not load.
pub fn load_scene_file(
    world: &mut World,
    base_dir: Option<&Path>,
    file: &str,
) -> Result<(), SaveError> {
    let path = resolve(base_dir, file);
    let text = fs::read_to_string(&path)
        .map_err(|error| SaveError::new(format!("cannot read {}: {error}", path.display())))?;
    load_scene_ron(world, &text)
        .map_err(|error| SaveError::new(format!("{}: {error}", path.display())))
}

fn resolve(base_dir: Option<&Path>, file: &str) -> PathBuf {
    let path = Path::new(file);
    match base_dir {
        Some(dir) if path.is_relative() => dir.join(path),
        _ => path.to_path_buf(),
    }
}
