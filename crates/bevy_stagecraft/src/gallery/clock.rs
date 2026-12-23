use bevy::{
    ecs::system::{Local, Res, ResMut},
    time::TimeUpdateStrategy,
};

use super::state::GalleryState;
use crate::{headless::FRAME_STEP, player::ScenarioPlayer};

pub(super) fn follow_script(
    state: Res<GalleryState>,
    player: Option<Res<ScenarioPlayer>>,
    strategy: Option<ResMut<TimeUpdateStrategy>>,
    mut own: Local<Option<TimeUpdateStrategy>>,
) {
    let Some(mut strategy) = strategy else {
        return;
    };
    if let Some(frames) = state.clock_frames(player.as_deref()) {
        let step = FRAME_STEP.saturating_mul(frames.into());
        let previous = core::mem::replace(&mut *strategy, TimeUpdateStrategy::ManualDuration(step));
        own.get_or_insert(previous);
    } else if let Some(previous) = own.take() {
        *strategy = previous;
    }
}
