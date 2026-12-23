use bevy::{
    ecs::{
        resource::Resource,
        system::{Local, Res, ResMut},
    },
    picking::events::PointerState,
    platform::time::Instant,
    time::TimeUpdateStrategy,
};

use super::state::GalleryState;
use crate::{
    headless::{FRAME_STEP, age_clicks},
    player::ScenarioPlayer,
};

/// The frames of time this update gives the app, `None` while its own clock runs.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub(super) struct DrivenFrames(Option<u8>);

pub(super) fn follow_script(
    state: Res<GalleryState>,
    player: Option<Res<ScenarioPlayer>>,
    strategy: Option<ResMut<TimeUpdateStrategy>>,
    mut driven: ResMut<DrivenFrames>,
    mut own: Local<Option<TimeUpdateStrategy>>,
) {
    driven.0 = state.clock_frames(player.as_deref());
    let Some(mut strategy) = strategy else {
        return;
    };
    if let Some(frames) = driven.0 {
        let step = FRAME_STEP.saturating_mul(frames.into());
        let previous = core::mem::replace(&mut *strategy, TimeUpdateStrategy::ManualDuration(step));
        own.get_or_insert(previous);
    } else if let Some(previous) = own.take() {
        *strategy = previous;
    }
}

pub(super) fn time_clicks(
    driven: Res<DrivenFrames>,
    state: Option<ResMut<PointerState>>,
    mut last_update: Local<Option<Instant>>,
) {
    age_clicks(state, &mut last_update, driven.0);
}
