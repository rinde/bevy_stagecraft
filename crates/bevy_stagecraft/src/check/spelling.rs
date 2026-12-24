//! How a [`Check`] is written in a script, and what a misspelled one is told to write.

use ron::value::RawValue;
use serde::{Deserialize, Serialize, de::DeserializeSeed};

use super::{Check, Comparison, NO_STATE_PROBE, TextMatch, Tolerance, Unit, Value};
use crate::{
    extension::{AppCheckValue, NO_CUSTOM_TARGET},
    ron_text::{explain, ron_options},
    targets::Target,
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(remote = "Check", rename = "Check", deny_unknown_fields)]
enum Spelled {
    App(AppCheckValue),
    Shows(String),
    Hovered(Target),
    Count {
        with: Vec<String>,
        is: Comparison,
    },
    Resource {
        path: String,
        #[serde(default, skip_serializing_if = "Unit::is_physical")]
        unit: Unit,
        is: Comparison,
    },
    Component {
        target: Target,
        path: String,
        #[serde(default, skip_serializing_if = "Unit::is_physical")]
        unit: Unit,
        is: Comparison,
    },
    InState {
        state: String,
        value: Value,
    },
    Disabled(Target),
    Checked(Target),
    Selected(Target),
    Pressed(Target),
    Focused(Target),
    Visible(Target),
    OnTop(Target),
    Exists(Target),
    TextOf(Target, TextMatch),
    Tree {
        of: Target,
        matches: String,
    },
    Screenshot {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<Target>,
        #[serde(default, skip_serializing_if = "Tolerance::is_default")]
        tolerance: Tolerance,
    },
    Not(Box<Check>),
    All(Vec<Check>),
    Any(Vec<Check>),
    Within(u16, Box<Check>),
}

const FORMS: &str = "a check: App(..), Shows(..), Hovered(..), Count(..), Resource(..), \
    Component(..), InState(..), Disabled(..), Checked(..), Selected(..), Pressed(..), \
    Focused(..), Visible(..), OnTop(..), Exists(..), TextOf(..), Tree(..), Screenshot(..), Not(..), All(..), Any(..) or Within(..)";

const BY_NAME: &str = "checks are no longer looked up by name: declare the app's checks as \
    one enum with `#[derive(Reflect)]` and `#[reflect(AppCheck)]`, and write one as \
    `App(..)`, such as `Check(App(StationNamed(\"Alpha\")))`";

impl Serialize for Check {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Spelled::serialize(self, serializer)
    }
}

/// Values are kept as written, which only RON can give, so checks are read from
/// RON only.
impl<'de> Deserialize<'de> for Check {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Box::<RawValue>::deserialize(deserializer)?;
        parse(raw.trim().get_ron()).map_err(serde::de::Error::custom)
    }
}

fn parse(text: &str) -> Result<Check, String> {
    #[derive(Debug)]
    struct SpelledSeed;

    impl<'de> DeserializeSeed<'de> for SpelledSeed {
        type Value = Check;

        fn deserialize<D: serde::Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Check, D::Error> {
            Spelled::deserialize(deserializer)
        }
    }

    let options = ron_options();
    if let Ok(name) = options.from_str::<String>(text) {
        return Err(format!("`\"{name}\"`: {BY_NAME}"));
    }
    options
        .from_str_seed(text, SpelledSeed)
        .map_err(|error| explain_check(&error.code))
}

fn explain_check(code: &ron::Error) -> String {
    if let ron::Error::NoSuchEnumVariant {
        found,
        outer: Some(outer),
        ..
    } = code
        && outer == "Check"
    {
        match found.as_str() {
            "Named" | "Custom" => return format!("{code}: {BY_NAME}"),
            "State" => return format!("{code}: {NO_STATE_PROBE}"),
            _ => {}
        }
    }
    let message = explain(code);
    if message.contains(FORMS) || message.contains(BY_NAME) || message.contains(NO_CUSTOM_TARGET) {
        message
    } else {
        format!("{message} ({FORMS})")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests may panic")]

    use super::*;

    #[test]
    fn a_misspelled_target_is_not_taken_for_a_check_by_name() {
        let message = parse("Hovered(Custm(resolver: \"a\", argument: \"b\"))").unwrap_err();
        assert!(!message.contains("by name"), "{message}");
    }

    #[test]
    fn a_custom_target_inside_a_check_says_what_to_write_instead() {
        let message = parse("Hovered(Custom(resolver: \"a\", argument: \"b\"))").unwrap_err();
        assert!(message.contains(NO_CUSTOM_TARGET), "{message}");
        assert!(!message.contains(FORMS), "{message}");
    }
}
