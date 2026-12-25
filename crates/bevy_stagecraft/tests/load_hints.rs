//! Common mistakes in a script say what to write instead.
#![allow(clippy::unwrap_used, clippy::panic, reason = "tests may panic")]
#![allow(
    clippy::option_if_let_else,
    reason = "raised in what `#[reflect(..)]` expands to"
)]

use core::{
    cmp::Ordering,
    hash::{Hash, Hasher},
};
use std::collections::BTreeMap;

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
};
use bevy_stagecraft::{
    AppCheck, AppTarget, CheckResult, LoadError, Probe, ReflectAppCheck, ReflectAppTarget,
    ResolvedTarget, Scenario, Target,
};
use serde::{Deserialize, Serialize};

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
    Hashed(HashMap<String, Spot>),
    ByPin(BTreeMap<Pin, u32>),
    Pins(HashSet<Pin>),
    Groups(HashSet<Group>),
    ByGroup(HashMap<Group, u32>),
    Labels(HashSet<Label>),
}

/// Equal and hashed by `id` alone, like `Pin`.
#[derive(Reflect, Debug, Clone)]
#[reflect(Hash, PartialEq, Clone)]
struct Group {
    id: u32,
    pins: HashSet<Pin>,
}

impl PartialEq for Group {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Group {}

impl Hash for Group {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

/// Has no `reflect(Clone)`, so reflection cannot copy it.
#[derive(Reflect, Debug, Clone, Serialize, Deserialize)]
#[reflect(opaque)]
#[reflect(Serialize, Deserialize)]
struct Tag;

#[derive(Reflect, Debug, Clone)]
#[reflect(Hash, PartialEq, Clone)]
struct Label {
    tag: Tag,
    target: Target,
}

impl PartialEq for Label {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for Label {}

impl Hash for Label {
    fn hash<H: Hasher>(&self, _state: &mut H) {}
}

#[derive(Reflect, Debug, Clone)]
#[reflect(AppTarget)]
enum Platform {
    Alpha,
}

impl AppTarget for Platform {
    fn resolve(&self, _world: &World) -> Result<ResolvedTarget, String> {
        Err("nowhere".into())
    }
}

/// Equal and ordered by `id` alone, as a `Target` is neither `Hash` nor `Ord`.
#[derive(Reflect, Debug, Clone)]
#[reflect(Hash, PartialEq, Clone)]
struct Pin {
    id: u32,
    target: Target,
}

impl PartialEq for Pin {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Pin {}

impl Hash for Pin {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl PartialOrd for Pin {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Pin {
    fn cmp(&self, other: &Self) -> Ordering {
        self.id.cmp(&other.id)
    }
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
             `Maybe`, `Every`, `Aim`, `Legs`, `Spot`, `Route`, `Facing`, `Branch`, `Idle`, `Hashed`, \
             `ByPin`, `Pins`, \
             `Groups`, `ByGroup`, `Labels`",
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

#[test]
fn a_wrong_app_target_in_a_map_or_set_is_a_load_error() {
    for value in [
        "Legs(targets: {\"a\": App(Nope)})",
        "Legs(targets: {\"a\": Within(Name(\"b\"), App(Nope))})",
        "Hashed({\"a\": (target: App(Nope))})",
        "ByPin({(id: 1, target: App(Nope)): 2})",
        "Pins([(id: 1, target: App(Nope))])",
        "Groups([(id: 1, pins: [(id: 2, target: App(Nope))])])",
        "ByGroup({(id: 1, pins: [(id: 2, target: App(Nope))]): 1})",
        "Labels([(tag: (), target: App(Nope))])",
    ] {
        let message = app_message(value);
        assert!(
            message.starts_with("unknown variant `Nope`"),
            "{value}: {message}"
        );
    }
}

#[test]
fn a_right_app_target_in_a_map_or_set_loads() {
    for value in [
        "Legs(targets: {\"a\": App(Alpha)})",
        "Hashed({\"a\": (target: App(Alpha))})",
        "ByPin({(id: 1, target: App(Alpha)): 2})",
        "Pins([(id: 1, target: App(Alpha))])",
        "Groups([(id: 1, pins: [(id: 2, target: Name(\"a\"))])])",
        "ByGroup({(id: 1, pins: [(id: 2, target: Name(\"a\"))]): 1})",
        "Labels([(tag: (), target: App(Alpha))])",
    ] {
        let loaded = Scenario::from_ron(&format!(
            "(format_version: 3, name: \"x\", steps: [], expect: [App({value})])"
        ));
        assert!(loaded.is_ok(), "{value}: {loaded:?}");
    }
}

#[test]
fn of_several_wrong_targets_in_a_hashed_map_the_same_one_is_reported() {
    let message = app_message(
        "Hashed({\"a\": (target: App(Zulu)), \"b\": (target: App(Mike)), \
         \"c\": (target: App(Yankee))})",
    );
    assert!(message.starts_with("unknown variant `Mike`"), "{message}");
}
