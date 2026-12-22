//! Turns a panic in the app under test into a failed step.
//!
//! A handler is a plain function that runs on whichever thread ran the system, so each catching
//! world has its own function, which keeps what it catches in its own slot.

use alloc::{format, string::String, vec::Vec};
use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use bevy::ecs::{
    error::{
        BevyError, ErrorContext, ErrorHandler, FallbackErrorHandler, Severity, match_severity,
    },
    world::World,
};

macro_rules! handlers {
    ($($high:literal)*) => {
        [$(handlers!(@row $high; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15)),*]
    };
    (@row $high:literal; $($low:literal)*) => {
        [$(catch::<{ $high * 16 + $low }>),*]
    };
}

const SLOT_COUNT: usize = 256;

static HANDLERS: [[ErrorHandler; 16]; SLOT_COUNT / 16] =
    handlers!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);

/// `None` is a free slot.
static SLOTS: [Mutex<Option<Vec<String>>>; SLOT_COUNT] = [const { Mutex::new(None) }; SLOT_COUNT];

fn lock(slot: usize) -> Option<MutexGuard<'static, Option<Vec<String>>>> {
    SLOTS
        .get(slot)
        .map(|slot| slot.lock().unwrap_or_else(PoisonError::into_inner))
}

fn catch<const SLOT: usize>(error: BevyError, ctx: ErrorContext) {
    keep(SLOT, error, ctx);
}

fn keep(slot: usize, mut error: BevyError, ctx: ErrorContext) {
    if matches!(error.severity(), Severity::Panic) {
        let payload = error.take_payload();
        let detail = payload
            .as_ref()
            .and_then(|payload| {
                payload
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| payload.downcast_ref::<&str>().copied())
            })
            .map_or_else(String::new, |text| format!(": {text}"));
        let kept = lock(slot).and_then(|mut caught| {
            caught
                .as_mut()
                .map(|caught| caught.push(format!("{ctx}{detail}")))
        });
        if kept.is_some() {
            return;
        }
    }
    match_severity(error, ctx);
}

/// A world's hold on a slot, which is freed on drop.
#[derive(Debug)]
pub(super) struct Catching {
    slot: usize,
    handler: ErrorHandler,
    previous: ErrorHandler,
}

impl Catching {
    pub(super) fn take(&self) -> Vec<String> {
        lock(self.slot)
            .and_then(|mut caught| caught.as_mut().map(core::mem::take))
            .unwrap_or_default()
    }

    pub(super) fn restore(self, world: &mut World) {
        // A handler the app set while ours was installed stays.
        let ours = world
            .get_resource::<FallbackErrorHandler>()
            .is_some_and(|fallback| core::ptr::fn_addr_eq(fallback.0, self.handler));
        if ours {
            world.insert_resource(FallbackErrorHandler(self.previous));
        }
    }
}

impl Drop for Catching {
    fn drop(&mut self) {
        if let Some(mut caught) = lock(self.slot) {
            *caught = None;
        }
    }
}

fn claim() -> Option<usize> {
    // Rotates, so that a handler still held after its slot is freed rarely finds a new owner.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let first = NEXT.fetch_add(1, Ordering::Relaxed) % SLOT_COUNT;
    (first..SLOT_COUNT).chain(0..first).find(|&slot| {
        lock(slot).is_some_and(|mut caught| {
            let free = caught.is_none();
            if free {
                *caught = Some(Vec::new());
            }
            free
        })
    })
}

/// `None` if every slot is taken, which leaves the app's handler in place.
pub(super) fn install(world: &mut World) -> Option<Catching> {
    let slot = claim()?;
    let handler = *HANDLERS.as_flattened().get(slot)?;
    let mut fallback = world.get_resource_or_insert_with(FallbackErrorHandler::default);
    let previous = fallback.0;
    fallback.0 = handler;
    Some(Catching {
        slot,
        handler,
        previous,
    })
}

#[cfg(test)]
mod tests {
    use bevy::ecs::world::World;

    use super::{SLOT_COUNT, install};

    #[test]
    fn a_world_dropped_while_catching_frees_its_slot() {
        for _ in 0..=SLOT_COUNT * 2 {
            assert!(
                install(&mut World::new()).is_some(),
                "every earlier slot should be free again"
            );
        }
    }
}
