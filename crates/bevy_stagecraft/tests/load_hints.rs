//! Common mistakes in a script say what to write instead.
#![allow(clippy::unwrap_used, reason = "tests may panic")]

use bevy_stagecraft::Scenario;

fn message(text: &str) -> String {
    Scenario::from_ron(text).unwrap_err().to_string()
}

fn step(step: &str) -> String {
    message(&format!(
        "(format_version: 3, name: \"x\", steps: [\n{step},\n])"
    ))
}

const QUOTED: &str = "Expected identifier: text in quotes cannot stand here; a target is \
    written as `Text(\"Add\")`, and a name such as `Left` has no quotes";

const BARE: &str = "Expected string: text needs quotes, as in `\"Add\"`";

const FORMS: &str = " (a check: App(..), Shows(..), Hovered(..), Count(..), Resource(..), \
    Component(..), InState(..), Disabled(..), Checked(..), Selected(..), Pressed(..), \
    Focused(..), Visible(..), OnTop(..), Exists(..), TextOf(..), Tree(..), Screenshot(..), \
    Not(..), All(..), Any(..) or Within(..))";

#[test]
fn quoted_text_where_a_name_goes() {
    for (written, at) in [("MoveTo(\"Add\")", "2:8"), ("Click(\"Left\")", "2:7")] {
        assert_eq!(step(written), format!("invalid script: {at}: {QUOTED}"));
    }
    assert_eq!(
        step("Check(Hovered(\"Add\"))"),
        format!("invalid script: 2:21: {QUOTED}{FORMS}")
    );
}

#[test]
fn text_without_quotes() {
    assert_eq!(
        step("MoveTo(Text(Add))"),
        format!("invalid script: 2:13: {BARE}")
    );
    assert_eq!(
        step("Check(Hovered(Text(Add)))"),
        format!("invalid script: 2:25: {BARE}{FORMS}")
    );
}

#[test]
fn a_misspelled_name() {
    let message = step("Clik(Left)");
    assert!(
        message.starts_with(
            "invalid script: 2:1-2:5: Unexpected variant named `Clik` in enum `Step`; \
             did you mean `Click`? Expected one of `MoveTo`, "
        ),
        "{message}"
    );
    let message = step("Check(Showz(\"a\"))");
    assert!(
        message.starts_with(
            "invalid script: 2:17: Unexpected variant named `Showz` in enum `Check`; \
             did you mean `Shows`? Expected one of `App`, "
        ),
        "{message}"
    );
    assert!(message.ends_with(FORMS), "{message}");
}

#[test]
fn a_name_like_no_other_gets_no_suggestion() {
    let message = step("Frobnicate(Left)");
    assert!(!message.contains("did you mean"), "{message}");
    assert!(message.contains("`Step`, expected one of"), "{message}");
}

#[test]
fn no_format_version() {
    for steps in ["Click(Left)", "Check(Shows(\"a\"))"] {
        assert_eq!(
            message(&format!("(name: \"x\", steps: [{steps}])")),
            format!(
                "invalid script: 1:{}: the file needs `format_version: 3`",
                22 + steps.len()
            )
        );
    }
}
