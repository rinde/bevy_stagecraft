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

/// What a hint shows to write.
pub(crate) struct Examples<'a> {
    pub(crate) before_name: &'a str,
    pub(crate) name: Option<&'a str>,
    pub(crate) text: &'a str,
}

pub(crate) const TARGET_FORM: &str = "a target is written as `Text(\"Add\")`, and ";

const IN_STEPS: Examples<'static> = Examples {
    before_name: TARGET_FORM,
    name: Some("Left"),
    text: "Add",
};

/// RON's message, with what to write instead where the kind of error tells.
pub(crate) fn explain(code: &Error) -> String {
    explain_message(code.to_string(), &IN_STEPS)
}

/// Matches on text: reflection and `ReflectDeserialize` hand errors on as messages only.
pub(crate) fn explain_message(message: String, examples: &Examples<'_>) -> String {
    let Examples {
        before_name,
        name,
        text,
    } = examples;
    if message == Error::ExpectedIdentifier.to_string() {
        let such_as = name.map_or_else(String::new, |name| format!(" such as `{name}`"));
        format!(
            "{message}: a name is expected here (text in quotes cannot stand here); \
             {before_name}a name{such_as} has no quotes"
        )
    } else if message == Error::ExpectedString.to_string() {
        format!("{message}: text needs quotes, as in `\"{text}\"`")
    } else if message.starts_with("Unexpected ") || message.starts_with("unknown ") {
        suggest(message)
    } else {
        message
    }
}

fn suggest(message: String) -> String {
    let suggested = message
        .split_once(", expected ")
        .and_then(|(unknown, list)| {
            let close = close_names(backticked(unknown).next()?, backticked(list));
            (!close.is_empty())
                .then(|| format!("{unknown}{} Expected {list}", did_you_mean(&close)))
        });
    suggested.unwrap_or(message)
}

fn backticked(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
}
