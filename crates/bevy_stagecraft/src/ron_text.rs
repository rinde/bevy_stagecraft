//! The RON spelling shared by everything that reads or writes script text.

#![expect(
    clippy::redundant_pub_crate,
    reason = "`unreachable_pub` forbids `pub` here"
)]

use ron::{Error, Options, extensions::Extensions};

use crate::{problem::did_you_mean, type_lookup::close_names};

pub(crate) fn ron_options() -> Options {
    Options::default().with_default_extension(Extensions::IMPLICIT_SOME)
}

/// RON's message, with what to write instead where the kind of error tells.
pub(crate) fn explain(code: &Error) -> String {
    let message = code.to_string();
    match code {
        Error::ExpectedIdentifier => format!(
            "{message}: text in quotes cannot stand here; a target is written as \
             `Text(\"Add\")`, and a name such as `Left` has no quotes"
        ),
        Error::ExpectedString => format!("{message}: text needs quotes, as in `\"Add\"`"),
        Error::NoSuchEnumVariant {
            expected, found, ..
        }
        | Error::NoSuchStructField {
            expected, found, ..
        } => suggest(message, found, expected),
        _ => message,
    }
}

fn suggest(message: String, found: &str, expected: &[&str]) -> String {
    let close = close_names(found, expected.iter().copied());
    match message.split_once(", expected ") {
        Some((unknown, list)) if !close.is_empty() => {
            format!("{unknown}{} Expected {list}", did_you_mean(&close))
        }
        _ => message,
    }
}
