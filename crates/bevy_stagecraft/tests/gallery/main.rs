#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::panic,
    reason = "tests may panic on a broken setup"
)]

extern crate alloc;

#[path = "../common/mod.rs"]
mod common;
#[path = "../responsive/mod.rs"]
mod responsive;

mod clock;
mod filter_tags;
mod focus;
mod follow;
mod input;
mod jump;
mod layout;
mod overlay_pace;
mod panics;
mod pick;
mod playback;
mod reasons;
mod recording;
mod resize;
mod run_all;
mod run_listed;
mod shades;
mod speeds;
mod support;
mod trace;
mod variants;
mod watch;
