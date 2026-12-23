//! The one run the gallery shows: which entry, how far it is and who drives it.

use super::state::{GalleryPhase, PendingStep};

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
    Settling(u8),
    Running,
    Finished(u16),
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
