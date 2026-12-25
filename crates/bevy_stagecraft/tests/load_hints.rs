//! Common mistakes in a script say what to write instead.
#![allow(clippy::unwrap_used, clippy::panic, reason = "tests may panic")]

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy_stagecraft::{AppCheck, CheckResult, LoadError, Probe, ReflectAppCheck, Scenario, Target};

#[derive(Reflect, Debug, Clone)]
#[reflect(AppCheck)]
enum StationCheck {
    Named(String),
    At { platform: u32, target: Target },
    Maybe { target: Option<Target> },
    Every { targets: Vec<Target> },
    Aim(Target),
    Legs { targets: BTreeMap<String, Target> },
    Spot { spot: Spot },
    Route(Route),
    Facing { side: Side },
    Branch(Branch),
    Idle,
}

#[derive(Reflect, Debug, Clone)]
enum Side {
    Left,
}

#[derive(Reflect, Debug, Clone)]
struct Spot {
    target: Target,
}

#[derive(Reflect, Debug, Clone)]
struct Route(Vec<(Side, Option<Leg>)>);

#[derive(Reflect, Debug, Clone)]
enum Leg {
    To([Target; 1]),
}

#[derive(Reflect, Debug, Clone)]
struct Branch {
    side: Side,
    branches: Vec<Self>,
}

impl AppCheck for StationCheck {
    fn run(&self, _probe: &Probe) -> CheckResult {
        Ok(())
    }
}

fn message(text: &str) -> String {
    Scenario::from_ron(text).unwrap_err().to_string()
}

fn step(step: &str) -> String {
    message(&format!(
        "(format_version: 3, name: \"x\", steps: [\n{step},\n])"
    ))
}

const QUOTED: &str = "Expected identifier: a name is expected here (text in quotes cannot \
    stand here); a target is written as `Text(\"Add\")`, and a name such as `Left` has no quotes";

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

fn header(body: &str) -> String {
    message(&format!(
        "(format_version: 3, name: \"x\", {body}, steps: [])"
    ))
}

#[test]
fn a_mistake_in_the_setup_or_view_says_what_to_write() {
    for (body, expected) in [
        (
            "setup: Scen(\"start.scene.ron\")",
            "Unexpected variant named `Scen` in enum `Setup`; did you mean `Scene`? \
             Expected either `App` or `Scene` instead",
        ),
        (
            "setup: Scene(start)",
            "Expected string: text needs quotes, as in `\"start.scene.ron\"`",
        ),
        (
            "view: Ap(Top)",
            "Unexpected variant named `Ap` in enum `View`; did you mean `App`? \
             Expected `App` instead",
        ),
        (
            "view: ['a']",
            "Expected identifier: a name is expected here (text in quotes cannot stand \
             here); a name such as `App` has no quotes",
        ),
    ] {
        let message = header(body);
        assert!(message.ends_with(expected), "{body}: {message}");
        assert!(!message.contains("by name"), "{body}: {message}");
    }
}

#[test]
fn an_old_setup_or_view_keeps_the_hint_about_names() {
    for (body, hint) in [
        ("setup: \"start\"", "setups are no longer looked up by name"),
        (
            "setup: Named(start)",
            "setups are no longer looked up by name",
        ),
        (
            "setup: File(\"a.ron\")",
            "setups are no longer looked up by name",
        ),
        (
            "view: \"top_down\"",
            "views are no longer looked up by name",
        ),
    ] {
        let message = header(body);
        assert!(message.contains(hint), "{body}: {message}");
    }
}

fn app_message(value: &str) -> String {
    let error = Scenario::from_ron(&format!(
        "(format_version: 3, name: \"x\", steps: [], expect: [App({value})])"
    ))
    .unwrap_err();
    match error {
        LoadError::BadAppValue { message, .. } => message,
        other => panic!("{value}: {other:?}"),
    }
}

#[test]
fn a_mistake_in_an_apps_value_says_what_to_write() {
    let quoted = "Expected identifier: a name is expected here (text in quotes cannot stand \
        here); a name such as `Idle` has no quotes";
    let within = "Expected identifier: a name is expected here (text in quotes cannot stand \
        here); a name has no quotes";
    let target = "Expected identifier: a name is expected here (text in quotes cannot stand \
        here); a target is written as `Text(\"Add\")`, and a name has no quotes";
    let bare = "Expected string: text needs quotes, as in `\"Alpha\"`";
    for (value, expected) in [
        (
            "Nmaed(\"a\")",
            "unknown variant `Nmaed`; did you mean `Named`? Expected one of `Named`, `At`, \
             `Maybe`, `Every`, `Aim`, `Legs`, `Spot`, `Route`, `Facing`, `Branch`, `Idle`",
        ),
        (
            "At(platfrm: 1, target: Text(\"a\"))",
            "unknown field `platfrm`; did you mean `platform`? Expected one of `platform`, \
             `target`",
        ),
        ("\"Idle\"", quoted),
        ("At(platform: 1, target: \"a\")", target),
        ("At (platform: 1, target: \"a\")", target),
        ("Maybe(target: Some(\"a\"))", target),
        ("Every(targets: [\"a\"])", target),
        ("Aim(\"a\")", target),
        ("Legs(targets: {\"a\": \"b\"})", target),
        ("Spot(spot: (target: \"a\"))", target),
        ("Route(([(Left, Some(To((\"a\",))))]))", target),
        ("Branch((side: \"Left\", branches: []))", within),
        ("[\"Idle\"]", quoted),
        (
            "Named(['a'])",
            "Expected string: text needs quotes, as in `\"Alpha\"`",
        ),
        ("Facing(side: \"Left\")", within),
        ("Named(Alpha)", bare),
        ("At(platform: 1, target: Text(Add))", bare),
    ] {
        assert_eq!(app_message(value), expected, "{value}");
    }
    let message = app_message("At(platform: 1, target: Txt(\"a\"))");
    assert!(message.contains("did you mean `Text`"), "{message}");
}
