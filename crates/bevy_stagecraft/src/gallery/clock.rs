use core::time::Duration;

use bevy::{
    ecs::{
        resource::Resource,
        system::{Local, Res, ResMut},
    },
    picking::{PickingSettings, events::PointerState},
    platform::time::Instant,
    time::{Real, Time, TimeUpdateStrategy},
};

use super::state::{GalleryState, Speed};
use crate::{
    headless::{ClickClock, FRAME_STEP, age_clicks},
    overlay::EffectFrames,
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

/// Bounds what one stalled update takes off a pause or an effect.
const MOST_REAL_FRAMES: u8 = 6;

/// Real time not yet turned into frames of 1/60 s.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Pace {
    /// Real time times quarters of the speed, so that 1/4x loses no nanosecond.
    owed: Duration,
    due: u8,
}

impl Pace {
    #[must_use]
    pub(super) fn after(self, update: Duration, speed: Speed, sure: u8) -> Self {
        let most = speed.frames_per_update().min(sure);
        self.taking(update, speed.quarters(), most)
    }

    /// Real time itself, whatever the speed and the script.
    #[must_use]
    pub(super) fn in_real_time(self, update: Duration) -> Self {
        self.taking(update, Speed::Normal.quarters(), MOST_REAL_FRAMES)
    }

    fn taking(self, update: Duration, quarters: u32, most: u8) -> Self {
        let frame = FRAME_STEP.saturating_mul(4);
        let mut owed = self.owed.saturating_add(update.saturating_mul(quarters));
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
    mut effects: ResMut<EffectFrames>,
    mut own: Local<Option<TimeUpdateStrategy>>,
    mut last_update: Local<Option<Instant>>,
) {
    let now = Instant::now();
    let previous_update = last_update.replace(now);
    let real = previous_update.map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
    // Never the app's `TimeUpdateStrategy` or `Time<Real>`: neither says how often it updates.
    state.pace_script(paced.map_or(real, |paced| paced.0), player.as_deref());
    driven.0 = state.clock_frames(player.as_deref());
    let notice = state.real_pace.due();
    *effects = EffectFrames {
        // With no script frames to follow, the pointer is the person's or nobody's.
        pointer: driven.0.unwrap_or(notice),
        notice,
        between: None,
    };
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
    // In two steps: a system in `First` may read `delta` before `time_system` overwrites it.
    moved.advance_by(clock.elapsed().saturating_sub(clock.delta()));
    moved.advance_by(clock.delta());
    *clock = moved;
}

pub(super) fn time_clicks(
    driven: Res<DrivenFrames>,
    state: Option<ResMut<PointerState>>,
    settings: Option<Res<PickingSettings>>,
    mut clock: Local<ClickClock>,
) {
    age_clicks(state, settings, &mut clock, driven.0);
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use bevy::{
        platform::time::Instant,
        time::{Real, Time},
    };

    use super::{Pace, Speed, set_last_update};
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
    fn setting_the_last_update_keeps_delta_and_elapsed() {
        let start = Instant::now();
        let mut clock = Time::<Real>::new(start);
        clock.update_with_instant(start);
        clock.update_with_duration(FRAME_STEP * 3);
        clock.update_with_duration(FRAME_STEP);
        let at = start + Duration::from_secs(1);
        set_last_update(&mut clock, at);
        assert_eq!(clock.delta(), FRAME_STEP);
        assert_eq!(clock.elapsed(), FRAME_STEP * 4);
        assert_eq!(clock.last_update(), Some(at));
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
