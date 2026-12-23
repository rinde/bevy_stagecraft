//! The RON spelling shared by everything that reads or writes script text.

#![expect(
    clippy::redundant_pub_crate,
    reason = "`unreachable_pub` forbids `pub` here"
)]

use ron::{Options, extensions::Extensions};

pub(crate) fn ron_options() -> Options {
    Options::default().with_default_extension(Extensions::IMPLICIT_SOME)
}
