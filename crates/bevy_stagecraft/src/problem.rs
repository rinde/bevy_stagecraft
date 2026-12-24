//! Why a script cannot be read against the app's types, and how that reads.

#![expect(
    clippy::redundant_pub_crate,
    reason = "`unreachable_pub` forbids `pub` here"
)]

use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Extension {
    Setup,
    View,
    Target,
    Check,
    Action,
}

impl Extension {
    #[must_use]
    pub const fn trait_name(self) -> &'static str {
        match self {
            Self::Setup => "AppSetup",
            Self::View => "AppView",
            Self::Target => "AppTarget",
            Self::Check => "AppCheck",
            Self::Action => "AppAction",
        }
    }

    #[must_use]
    pub const fn noun(self) -> &'static str {
        match self {
            Self::Setup => "app setup",
            Self::View => "app view",
            Self::Target => "app target",
            Self::Check => "app check",
            Self::Action => "app action",
        }
    }
}

impl fmt::Display for Extension {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.noun())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Problem {
    UnknownType {
        name: String,
        suggestions: Vec<String>,
    },
    UnknownPath {
        path: String,
        message: String,
        suggestions: Vec<String>,
    },
    BadValue {
        value: String,
        message: String,
    },
    SeveralAppTypes {
        extension: Extension,
        types: Vec<String>,
    },
    NoAppType(Extension),
    BadAppValue {
        extension: Extension,
        written: String,
        type_name: &'static str,
        message: String,
        variants: Vec<String>,
    },
    Other(String),
}

impl Problem {
    pub(crate) fn message(&self) -> String {
        match self {
            Self::UnknownType { name, suggestions } => {
                format!(
                    "no type `{name}` is registered{}",
                    did_you_mean(suggestions)
                )
            }
            Self::UnknownPath {
                message,
                suggestions,
                ..
            } => format!("{message}{}", did_you_mean(suggestions)),
            Self::BadValue { value, message } => format!("`{value}` does not fit: {message}"),
            Self::SeveralAppTypes { extension, types } => several_message(*extension, types),
            Self::NoAppType(extension) => no_app_type(*extension),
            Self::BadAppValue {
                written,
                type_name,
                message,
                variants,
                ..
            } => bad_app_value(written, type_name, message, variants),
            Self::Other(message) => message.clone(),
        }
    }
}

pub(crate) fn did_you_mean(suggestions: &[String]) -> String {
    if suggestions.is_empty() {
        return String::new();
    }
    let names: Vec<String> = suggestions.iter().map(|name| format!("`{name}`")).collect();
    format!("; did you mean {}?", names.join(" or "))
}

pub(crate) fn no_app_type(extension: Extension) -> String {
    let name = extension.trait_name();
    format!(
        "no type is an {extension}; derive `Reflect` on an enum, add `#[reflect({name})]` and \
         implement `{name}` for it"
    )
}

pub(crate) fn several_message(extension: Extension, types: &[String]) -> String {
    let names: Vec<String> = types.iter().map(|name| format!("`{name}`")).collect();
    format!(
        "an app has one {extension} type, but {} carry `#[reflect({})]`",
        names.join(" and "),
        extension.trait_name()
    )
}

pub(crate) fn bad_app_value(
    written: &str,
    type_name: &str,
    message: &str,
    variants: &[String],
) -> String {
    let forms: Vec<String> = variants.iter().map(|form| format!("`{form}`")).collect();
    format!(
        "`{written}` is not a `{type_name}`: {message}; `{type_name}` is one of {}",
        forms.join(", ")
    )
}
