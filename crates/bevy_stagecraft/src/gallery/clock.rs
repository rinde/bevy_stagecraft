use core::time::Duration;

use bevy::{
    ecs::{
        resource::Resource,
        system::{Local, Res, ResMut},
    },
    picking::events::PointerState,
    platform::time::Instant,
    time::{Real, Time, TimeUpdateStrategy},
};

use super::state::{GalleryState, Speed};
use crate::{
    headless::{FRAME_STEP, age_clicks},
    player::ScenarioPlayer,
};

/// The frames of time this update gives the app, `None` while its own clock runs.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub(super) struct DrivenFrames(Option<u8>);

/// Stands in for the wall clock in the gallery's pacing, so that a test can say how long an update
/// takes.
#[doc(hidden)]
#[derive(Resource, Debug, Clone, Copy)]
pub struct PacedUpdate(pub Duration);

/// Real time that playing has not yet turned into script frames.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Pace {
    /// Real time times quarters of the speed, so that 1/4x loses no nanosecond.
    owed: Duration,
    due: u8,
}

impl Pace {
    #[must_use]
    pub(super) fn after(self, update: Duration, speed: Speed, sure: u8) -> Self {
        let frame = FRAME_STEP.saturating_mul(4);
        let mut owed = self
            .owed
            .saturating_add(update.saturating_mul(speed.quarters()));
        let most = speed.frames_per_update().min(sure);
        let mut due = 0;
        while due < most && owed >= frame {
            owed = owed.saturating_sub(frame);
            due += 1;
        }
        // Drop what is too much to catch up on, keeping half a frame against jitter.
        if owed >= frame {
            owed = frame / 2;
        }
        Self { owed, due }
    }

    pub(super) const fn due(self) -> u8 {
        self.due
    }
}

pub(super) fn follow_script(
    mut state: ResMut<GalleryState>,
    player: Option<Res<ScenarioPlayer>>,
    paced: Option<Res<PacedUpdate>>,
    strategy: Option<ResMut<TimeUpdateStrategy>>,
    clock: Option<ResMut<Time<Real>>>,
    mut driven: ResMut<DrivenFrames>,
    mut own: Local<Option<TimeUpdateStrategy>>,
    mut last_update: Local<Option<Instant>>,
) {
    let now = Instant::now();
    let previous_update = last_update.replace(now);
    let real = previous_update.map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
    // Never the app's `TimeUpdateStrategy` or `Time<Real>`: neither says how often it updates.
    state.pace_script(paced.map_or(real, |paced| paced.0), player.as_deref());
    driven.0 = state.clock_frames(player.as_deref());
    let Some(mut strategy) = strategy else {
        return;
    };
    if let Some(frames) = driven.0 {
        let step = FRAME_STEP.saturating_mul(frames.into());
        let previous = core::mem::replace(&mut *strategy, TimeUpdateStrategy::ManualDuration(step));
        own.get_or_insert(previous);
    } else if let Some(previous) = own.take() {
        if matches!(previous, TimeUpdateStrategy::Automatic)
            && let (Some(mut clock), Some(at)) = (clock, previous_update)
        {
            set_last_update(&mut clock, at);
        }
        *strategy = previous;
    }
}

/// `Time<Real>` cannot move its last update without advancing, so build it anew.
fn set_last_update(clock: &mut Time<Real>, at: Instant) {
    let mut moved = Time::<Real>::new(clock.startup());
    moved.set_wrap_period(clock.wrap_period());
    moved.update_with_instant(at);
    moved.advance_by(clock.elapsed());
    *clock = moved;
}

pub(super) fn time_clicks(
    driven: Res<DrivenFrames>,
    state: Option<ResMut<PointerState>>,
    mut last_update: Local<Option<Instant>>,
) {
    age_clicks(state, &mut last_update, driven.0);
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::{Pace, Speed};
    use crate::headless::FRAME_STEP;

    fn frames(mut pace: Pace, speed: Speed, updates: &[Duration]) -> (Pace, u32) {
        let mut frames = 0;
        for update in updates {
            pace = pace.after(*update, speed, 2);
            frames += u32::from(pace.due());
        }
        (pace, frames)
    }

    #[test]
    fn a_very_long_update_is_not_caught_up_on() {
        let (pace, after_long) = frames(Pace::default(), Speed::Normal, &[Duration::from_secs(5)]);
        assert_eq!(after_long, 1);
        let short = Duration::from_millis(1);
        assert_eq!(frames(pace, Speed::Normal, &[short; 8]).1, 0);
    }

    #[test]
    fn jitter_around_a_sixtieth_of_a_second_loses_no_frame_once_it_has_settled() {
        let jitter = Duration::from_millis(1);
        let pair = [
            FRAME_STEP.saturating_sub(jitter),
            FRAME_STEP.saturating_add(jitter),
        ];
        let (pace, _) = frames(Pace::default(), Speed::Normal, &pair.repeat(5));
        assert_eq!(frames(pace, Speed::Normal, &pair.repeat(100)).1, 200);
    }
}
