//! Turns a panic in the app under test into a failed step.
//!
//! A handler is a plain function that runs on whichever thread ran the system, so each world has
//! its own function, which keeps what it catches in its own slot.

use alloc::{boxed::Box, format, string::String, string::ToString, vec::Vec};
use core::{any::Any, panic::AssertUnwindSafe};
use std::sync::{Mutex, MutexGuard, PoisonError};

use bevy::ecs::{
    error::{
        BevyError, ErrorContext, ErrorHandler, FallbackErrorHandler, Severity, match_severity,
    },
    resource::Resource,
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

enum Slot {
    Free,
    Idle,
    Catching(Vec<String>),
    /// The app's handler gets every error; kept are the panics it lets out.
    Forwarding {
        app: ErrorHandler,
        escaped: Vec<String>,
    },
}

static SLOTS: [Mutex<Slot>; SLOT_COUNT] = [const { Mutex::new(Slot::Free) }; SLOT_COUNT];

fn lock(slot: usize) -> Option<MutexGuard<'static, Slot>> {
    SLOTS
        .get(slot)
        .map(|slot| slot.lock().unwrap_or_else(PoisonError::into_inner))
}

fn catch<const SLOT: usize>(error: BevyError, ctx: ErrorContext) {
    keep(SLOT, error, ctx);
}

fn detail(payload: Option<&Box<dyn Any + Send>>) -> String {
    payload
        .and_then(|payload| {
            payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
        })
        .map_or_else(String::new, |text| format!(": {text}"))
}

fn forward(slot: usize, app: ErrorHandler, error: BevyError, ctx: ErrorContext) {
    let origin = ctx.to_string();
    // Unlocked here: the app's handler may take any time, or panic.
    if let Err(payload) = std::panic::catch_unwind(AssertUnwindSafe(|| app(error, ctx)))
        && let Some(Slot::Forwarding { escaped, .. }) = lock(slot).as_deref_mut()
    {
        escaped.push(format!("{origin}{}", detail(Some(&payload))));
    }
}

fn keep(slot: usize, mut error: BevyError, ctx: ErrorContext) {
    let app = match lock(slot).as_deref() {
        Some(Slot::Forwarding { app, .. }) => Some(*app),
        _ => None,
    };
    if let Some(app) = app {
        forward(slot, app, error, ctx);
        return;
    }
    if matches!(error.severity(), Severity::Panic) {
        let detail = detail(error.take_payload().as_ref());
        if let Some(mut slot) = lock(slot)
            && let Slot::Catching(caught) = &mut *slot
        {
            caught.push(format!("{ctx}{detail}"));
            return;
        }
    }
    match_severity(error, ctx);
}

/// Freed only with the world: a running schedule keeps calling the handler it started with,
/// even after a restore or an unwinding panic.
#[derive(Resource, Debug)]
struct Claim(usize);

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(mut slot) = lock(self.0) {
            *slot = Slot::Free;
        }
    }
}

fn claim() -> Option<Claim> {
    (0..SLOT_COUNT).find_map(|index| {
        let mut slot = lock(index)?;
        matches!(*slot, Slot::Free).then(|| {
            *slot = Slot::Idle;
            Claim(index)
        })
    })
}

#[derive(Debug)]
pub(super) struct Catching {
    slot: usize,
    handler: ErrorHandler,
    previous: ErrorHandler,
}

impl Catching {
    /// Until [`Catching::resume`] every error goes to the app's handler, and a panic out of it
    /// is kept in place of ending the app.
    pub(super) fn forward(&self) {
        if let Some(mut slot) = lock(self.slot) {
            *slot = Slot::Forwarding {
                app: self.previous,
                escaped: Vec::new(),
            };
        }
    }

    pub(super) fn resume(&self) {
        if let Some(mut slot) = lock(self.slot) {
            *slot = Slot::Catching(Vec::new());
        }
    }

    pub(super) fn take(&self) -> Vec<String> {
        match lock(self.slot).as_deref_mut() {
            Some(
                Slot::Catching(caught)
                | Slot::Forwarding {
                    escaped: caught, ..
                },
            ) => core::mem::take(caught),
            Some(Slot::Free | Slot::Idle) | None => Vec::new(),
        }
    }

    pub(super) fn restore(self, world: &mut World) {
        if let Some(mut slot) = lock(self.slot) {
            *slot = Slot::Idle;
        }
        // A handler the app set while ours was installed stays.
        let ours = world
            .get_resource::<FallbackErrorHandler>()
            .is_some_and(|fallback| core::ptr::fn_addr_eq(fallback.0, self.handler));
        if ours {
            world.insert_resource(FallbackErrorHandler(self.previous));
        }
    }
}

/// `None` if every slot is taken, which leaves the app's handler in place.
pub(super) fn install(world: &mut World) -> Option<Catching> {
    let slot = if let Some(claimed) = world.get_resource::<Claim>() {
        claimed.0
    } else {
        let claimed = claim()?;
        let slot = claimed.0;
        world.insert_resource(claimed);
        slot
    };
    let handler = *HANDLERS.as_flattened().get(slot)?;
    *lock(slot)? = Slot::Catching(Vec::new());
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
    use bevy::{
        ecs::{
            error::{BevyError, ErrorContext, FallbackErrorHandler},
            world::World,
        },
        utils::prelude::DebugName,
    };

    use alloc::boxed::Box;

    use super::{SLOT_COUNT, install};

    #[test]
    fn a_dropped_world_frees_its_slot() {
        for _ in 0..=SLOT_COUNT * 2 {
            assert!(
                install(&mut World::new()).is_some(),
                "every earlier slot should be free again"
            );
        }
    }

    #[test]
    fn a_handler_held_across_a_reinstall_still_catches_for_its_world() {
        let mut world = World::new();
        let first = install(&mut world);
        let held = world
            .get_resource::<FallbackErrorHandler>()
            .map(|fallback| fallback.0);
        if let Some(first) = first {
            first.restore(&mut world);
        }
        let second = install(&mut world);

        if let Some(held) = held {
            held(
                BevyError::panic("System panicked", Box::new("late")),
                ErrorContext::Command {
                    name: DebugName::borrowed("late_command"),
                },
            );
        }

        let caught = second.map_or_default(|second| second.take());
        assert_eq!(caught.len(), 1, "{caught:?}");
    }
}
