#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "tests may panic on a broken setup"
)]

mod common;

use bevy::{prelude::*, text::EditableText, ui::px, ui_widgets::TextInput};
use bevy_stagecraft::{Check, NoiseFilter, Outcome, Scenario, Step, WorldSnapshot, suggest_checks};
use common::{headless_app, outcomes};

const HIDDEN: &str = "\"Saved\" is there but is hidden";
const NO_ROOM: &str = "\"Saved\" is there but takes up no room on screen";

#[derive(Clone, Copy)]
enum Case {
    Shown,
    HiddenItself,
    HiddenByParent,
    NotDisplayed,
    ParentNotDisplayed,
    ClippedAway,
}

fn spawn(world: &mut World, case: Case, field: bool) {
    world.spawn(Camera2d);
    let mut parent = Node {
        width: px(200),
        height: px(100),
        ..Node::default()
    };
    let mut node = Node {
        width: px(100),
        height: px(30),
        ..Node::default()
    };
    let mut parent_visibility = Visibility::Inherited;
    let mut visibility = Visibility::Inherited;
    match case {
        Case::Shown => {}
        Case::HiddenItself => visibility = Visibility::Hidden,
        Case::HiddenByParent => parent_visibility = Visibility::Hidden,
        Case::NotDisplayed => node.display = Display::None,
        Case::ParentNotDisplayed => parent.display = Display::None,
        Case::ClippedAway => {
            parent.overflow = Overflow::clip();
            node.position_type = PositionType::Absolute;
            node.top = px(500);
        }
    }
    let parent = world.spawn((parent, parent_visibility)).id();
    let mut child = world.spawn((node, visibility, ChildOf(parent)));
    if field {
        let mut text = EditableText::new("Saved");
        text.visible_lines = Some(1.0);
        child.insert((TextInput, text));
    } else {
        child.insert(Text::new("Saved"));
    }
}

fn outcome(case: Case, field: bool, check: Check) -> Outcome {
    let report = Scenario::new("shows")
        .setup(move |world| spawn(world, case, field))
        .steps([Step::wait(2), Step::check(check)])
        .run_headless();
    outcomes(&report).pop().expect("one check")
}

#[test]
fn shows_follows_the_rule_of_visible() {
    for field in [false, true] {
        for (case, why) in [
            (Case::Shown, None),
            (Case::ClippedAway, None),
            (Case::HiddenItself, Some(HIDDEN)),
            (Case::HiddenByParent, Some(HIDDEN)),
            (Case::NotDisplayed, Some(NO_ROOM)),
            (Case::ParentNotDisplayed, Some(NO_ROOM)),
        ] {
            let expected = why.map_or(Outcome::Pass, |why| Outcome::Fail(why.into()));
            assert_eq!(outcome(case, field, Check::shows("Saved")), expected);
            assert_eq!(
                outcome(case, field, !Check::shows("Saved")) == Outcome::Pass,
                why.is_some()
            );
        }
    }
}

#[test]
fn one_shown_copy_is_enough() {
    let report = Scenario::new("two")
        .setup(|world| {
            spawn(world, Case::HiddenItself, false);
            world.spawn(Text::new("Saved"));
        })
        .steps([Step::wait(2), Step::check(Check::shows("Saved"))])
        .run_headless();
    assert!(report.passed(), "{:?}", report.failures());
}

#[test]
fn a_text_that_appears_or_hides_is_suggested() {
    let mut app = headless_app();
    app.world_mut().spawn(Camera2d);
    let text = app
        .world_mut()
        .spawn((Text::new("Saved"), Visibility::Hidden))
        .id();
    app.update();
    let filter = NoiseFilter::default();
    let hidden = WorldSnapshot::take(app.world(), &filter);
    app.world_mut()
        .entity_mut(text)
        .insert(Visibility::Inherited);
    app.update();
    let shown = WorldSnapshot::take(app.world(), &filter);
    assert!(suggest_checks(&hidden, &shown, app.world()).contains(&Check::shows("Saved")));
    app.world_mut().entity_mut(text).insert(Visibility::Hidden);
    app.update();
    let again = WorldSnapshot::take(app.world(), &filter);
    assert!(suggest_checks(&shown, &again, app.world()).contains(&!Check::shows("Saved")));
}
