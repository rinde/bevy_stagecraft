//! Waits for the scenes the setup queued before the first step.

use bevy::{
    asset::{AssetServer, Assets, UntypedAssetId, UntypedHandle},
    ecs::world::World,
    scene::{SceneListPatch, ScenePatch},
};

use super::{Running, ScenarioReport};
use crate::check::frame_count;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SceneWait {
    Ready,
    Waiting,
    TimedOut,
}

impl Running {
    pub(super) fn await_scenes(&mut self, world: &World, report: &mut ScenarioReport) -> SceneWait {
        if self.scenes_ready {
            return SceneWait::Ready;
        }
        let unready = unready_scenes(world);
        if unready.is_empty() {
            self.scenes_ready = true;
            SceneWait::Ready
        } else if self.scenes_waited < u32::from(self.scenario.action_timeout_frames()) {
            self.scenes_waited += 1;
            SceneWait::Waiting
        } else {
            report.setup_failure = Some(format!(
                "scenes not ready after {}: {}",
                frame_count(self.scenario.action_timeout_frames()),
                unready.join(", ")
            ));
            report.finished = true;
            SceneWait::TimedOut
        }
    }
}

/// A scene is applied in the frame it resolves, so a resolved scene is a spawned one.
fn unready_scenes(world: &World) -> Vec<String> {
    let Some(server) = world.get_resource::<AssetServer>() else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    if let Some(patches) = world.get_resource::<Assets<ScenePatch>>() {
        for (id, patch) in patches.iter() {
            if patch.resolved.is_none() {
                lines.push(waiting_for(
                    server,
                    "scene",
                    id.untyped(),
                    &patch.dependencies,
                ));
            }
        }
    }
    if let Some(lists) = world.get_resource::<Assets<SceneListPatch>>() {
        for (id, list) in lists.iter() {
            if list.resolved.is_none() {
                lines.push(waiting_for(
                    server,
                    "scene list",
                    id.untyped(),
                    &list.dependencies,
                ));
            }
        }
    }
    lines.sort();
    lines
}

fn asset_name(server: &AssetServer, id: UntypedAssetId) -> String {
    server
        .get_path(id)
        .map_or_else(|| id.to_string(), |path| path.to_string())
}

fn waiting_for(
    server: &AssetServer,
    kind: &str,
    id: UntypedAssetId,
    dependencies: &[UntypedHandle],
) -> String {
    let mut missing: Vec<String> = dependencies
        .iter()
        .filter(|handle| !server.is_loaded_with_dependencies(handle.id()))
        .map(|handle| asset_name(server, handle.id()))
        .collect();
    missing.sort();
    if missing.is_empty() {
        format!("{kind} {} (not resolved)", asset_name(server, id))
    } else {
        format!(
            "{kind} {} waits for {}",
            asset_name(server, id),
            missing.join(", ")
        )
    }
}
