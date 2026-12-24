#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::panic,
    reason = "tests may panic on a broken setup"
)]

#[path = "../common/mod.rs"]
mod common;

mod clock;
mod filter_tags;
mod focus;
mod input;
mod jump;
mod layout;
mod panics;
mod pick;
mod playback;
mod reasons;
mod recording;
mod run_all;
mod run_listed;
mod speeds;
mod support;
mod trace;
mod variants;
mod watch;
