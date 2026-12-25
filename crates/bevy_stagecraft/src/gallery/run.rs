//! The one run the gallery shows: which entry, how far it is and who drives it.

use super::state::{GalleryPhase, PendingStep};

/// A state or message set on a release takes effect only in the next update.
pub(super) const RELEASE_UPDATES: u8 = 2;

/// Updates before the script starts, so layout and picking have seen the new
/// UI. Matches the headless runner.
pub(super) const SETTLE_UPDATES: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Run {
    None,
    Skipped {
        entry: usize,
        taken_over: bool,
    },
    Active {
        entry: usize,
        phase: RunPhase,
        drive: Drive,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RunPhase {
    /// Updates the app has left to act on a release, before the reset and setup.
    Releasing(u8),
    Settling(u8),
    Running,
    Finished(u16),
}

/// A recording that waits for the app to act on a release, so that the recording does not see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PendingRecording {
    /// Updates the app has left to act on the release.
    pub(super) left: u8,
    pub(super) from: RecordFrom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RecordFrom {
    /// The session is on already, and starts over.
    CurrentState,
    /// The app is reset and the session started.
    EmptyWorld,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Drive {
    Paused,
    Playing,
    Stepping(PendingStep),
    Jumping(usize),
    TakenOver,
}

impl Run {
    pub(super) const fn entry(self) -> Option<usize> {
        match self {
            Self::None => None,
            Self::Skipped { entry, .. } | Self::Active { entry, .. } => Some(entry),
        }
    }

    pub(super) const fn entry_mut(&mut self) -> Option<&mut usize> {
        match self {
            Self::None => None,
            Self::Skipped { entry, .. } | Self::Active { entry, .. } => Some(entry),
        }
    }

    pub(super) const fn phase(self) -> GalleryPhase {
        match self {
            Self::None | Self::Skipped { .. } => GalleryPhase::Idle,
            Self::Active { phase, .. } => match phase {
                RunPhase::Releasing(left) => {
                    GalleryPhase::Settling(left.saturating_add(SETTLE_UPDATES))
                }
                RunPhase::Settling(left) => GalleryPhase::Settling(left),
                RunPhase::Running => GalleryPhase::Running,
                RunPhase::Finished(wait) => GalleryPhase::Finished(wait),
            },
        }
    }

    pub(super) const fn drive(self) -> Option<Drive> {
        match self {
            Self::None | Self::Skipped { .. } => None,
            Self::Active { drive, .. } => Some(drive),
        }
    }

    pub(super) const fn is_releasing(self) -> bool {
        self.releasing().is_some()
    }

    /// The updates left of [`RunPhase::Releasing`].
    pub(super) const fn releasing(self) -> Option<u8> {
        match self {
            Self::Active {
                phase: RunPhase::Releasing(left),
                ..
            } => Some(left),
            _ => None,
        }
    }

    pub(super) const fn is_taken_over(self) -> bool {
        matches!(
            self,
            Self::Skipped {
                taken_over: true,
                ..
            } | Self::Active {
                drive: Drive::TakenOver,
                ..
            }
        )
    }

    pub(super) const fn jumping_to(self) -> Option<usize> {
        match self.drive() {
            Some(Drive::Jumping(step)) => Some(step),
            _ => None,
        }
    }

    pub(super) const fn is_playing(self, looping: bool) -> bool {
        matches!(self.drive(), Some(Drive::Playing | Drive::Jumping(_)))
            && (looping || !matches!(self.phase(), GalleryPhase::Finished(_)))
    }
}
