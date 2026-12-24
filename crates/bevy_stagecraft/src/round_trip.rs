#![allow(clippy::expect_used, reason = "tests may panic on a broken setup")]

use bevy::{
    input::{keyboard::KeyCode, mouse::MouseButton},
    math::{Vec2, Vec3},
};

use crate::{
    check::{Check, Comparison, Measure, TextMatch, Tolerance, Unit, Value},
    extension::{AppActionValue, AppCheckValue, AppSetupValue, AppTargetValue, AppViewValue},
    scenario::{Modifiers, Scenario, Step},
    script::{FORMAT_VERSION, Script, Setup, View, assert_round_trips},
    targets::{Target, WidgetRole},
};

/// One sample for each arm; the arms have no wildcard, so a new variant does not compile
/// until it is listed here.
macro_rules! samples {
    ($type:ty { $($variant:pat => $sample:expr,)+ }) => {{
        let _every_variant = |value: &$type| match value {
            $($variant => {})+
        };
        vec![$({
            let sample: $type = $sample;
            assert!(matches!(sample, $variant), "{sample:?} is under the wrong arm");
            sample
        }),+]
    }};
}

fn literal(ron: &str) -> Value {
    Value::from_ron(ron).expect("one RON value")
}

fn targets() -> Vec<Target> {
    let mut targets = samples!(Target {
        Target::Screen(_) => Target::screen(Vec2::new(1.5, -2.0)),
        Target::Text(_) => Target::text("Say \"hi\"\\\n"),
        Target::TextLike(_) => Target::text_like(TextMatch::starts_with("Inbox")),
        Target::World(_) => Target::world(Vec3::new(0.25, -1.0, 3.0)),
        Target::App(_) => Target::App(
            AppTargetValue::from_ron("Showing(\"Pause\")").expect("one RON value"),
        ),
        Target::Component(_) => Target::Component("PauseButton".into()),
        Target::Name(_) => Target::name("pause"),
        Target::Role { .. } => Target::role(WidgetRole::Button, "Pause"),
        Target::Within(..) => Target::within(
            Target::name("dialog"),
            Target::nth(0, Target::text("OK")),
        ),
        Target::Nth(..) => Target::nth(2, Target::within(Target::name("list"), Target::text("x"))),
    });
    targets.push(Target::of_role(WidgetRole::Slider));
    targets.push(Target::text_like(TextMatch::exact("Inbox")));
    targets.push(Target::text_like(TextMatch::contains("unread")));
    targets
}

fn units() -> Vec<Unit> {
    samples!(Unit {
        Unit::Physical => Unit::Physical,
        Unit::Logical => Unit::Logical,
    })
}

fn roles() -> Vec<Target> {
    samples!(WidgetRole {
        WidgetRole::Button => WidgetRole::Button,
        WidgetRole::Checkbox => WidgetRole::Checkbox,
        WidgetRole::RadioButton => WidgetRole::RadioButton,
        WidgetRole::Slider => WidgetRole::Slider,
        WidgetRole::MenuButton => WidgetRole::MenuButton,
        WidgetRole::MenuItem => WidgetRole::MenuItem,
        WidgetRole::ListItem => WidgetRole::ListItem,
        WidgetRole::Tab => WidgetRole::Tab,
        WidgetRole::TabList => WidgetRole::TabList,
        WidgetRole::TextInput => WidgetRole::TextInput,
    })
    .into_iter()
    .map(Target::of_role)
    .collect()
}

fn measures() -> Vec<Measure> {
    let mut measures = samples!(Measure {
        Measure::Count { .. } => Measure::count_of(["Ghost", "Gauge"]),
        Measure::Resource { .. } => Measure::Resource {
            path: "Editor.zoom".into(),
            unit: Unit::Physical,
        },
        Measure::Component { .. } => Measure::Component {
            target: Target::name("panel"),
            path: "ComputedNode.size.x".into(),
            unit: Unit::Physical,
        },
    });
    measures.extend(units().into_iter().flat_map(|unit| {
        [
            Measure::Resource {
                path: "Editor.zoom".into(),
                unit,
            },
            Measure::Component {
                target: Target::name("panel"),
                path: "ComputedNode.size.x".into(),
                unit,
            },
        ]
    }));
    measures
}

fn comparisons() -> Vec<Comparison> {
    let mut comparisons = samples!(Comparison {
        Comparison::Eq(_) => Comparison::Eq(literal("Lay")),
        Comparison::Ne(_) => Comparison::Ne(literal("\"a \\\"quoted\\\" name\"")),
        Comparison::Lt(_) => Comparison::Lt(literal("-3")),
        Comparison::Le(_) => Comparison::Le(literal("18446744073709551615")),
        Comparison::Gt(_) => Comparison::Gt(literal("0.1")),
        Comparison::Ge(_) => Comparison::Ge(literal("(x: 1.0, y: [Some(2), None])")),
        Comparison::Between(..) => Comparison::Between(literal("0.5"), literal("2.0")),
    });
    comparisons.extend([
        Comparison::Eq(Value::captured("width")),
        Comparison::Between(
            Value::captured("low").plus(-0.5),
            Value::captured("high").plus(3.0),
        ),
    ]);
    comparisons
}

fn checks() -> Vec<Check> {
    let target = || Target::name("panel");
    let is = || Comparison::Eq(literal("1"));
    let mut checks = samples!(Check {
        Check::App(_) => Check::App(
            AppCheckValue::from_ron("Activated(2)").expect("one RON value"),
        ),
        Check::Shows(_) => Check::shows("Score: 3"),
        Check::Hovered(_) => Check::hovered(target()),
        Check::Count { .. } => Check::Count {
            with: vec!["Ghost".into(), "Gauge".into()],
            is: is(),
        },
        Check::Resource { .. } => Check::Resource {
            path: "Editor.tool".into(),
            unit: Unit::Physical,
            is: is(),
        },
        Check::Component { .. } => Check::Component {
            target: target(),
            path: "Gauge.value".into(),
            unit: Unit::Physical,
            is: is(),
        },
        Check::InState { .. } => Check::InState {
            state: "Mode".into(),
            value: literal("Editing"),
        },
        Check::Disabled(_) => Check::disabled(target()),
        Check::Checked(_) => Check::checked(target()),
        Check::Selected(_) => Check::selected(target()),
        Check::Pressed(_) => Check::pressed(target()),
        Check::Focused(_) => Check::focused(target()),
        Check::Visible(_) => Check::visible(target()),
        Check::OnTop(_) => Check::on_top(target()),
        Check::Exists(_) => Check::exists(target()),
        Check::TextOf(..) => Check::text_of(target(), TextMatch::exact("Score")),
        Check::Tree { .. } => Check::tree(
            target(),
            "- panel \"Toolbar\":\n  - button \"Say \\\"hi\\\"\"\n  - slider [value=0.5]",
        ),
        Check::Screenshot { .. } => Check::screenshot("home"),
        Check::Not(_) => !Check::shows("Error"),
        Check::All(_) => Check::all([!Check::any([Check::shows("a")]), Check::within(2, Check::all([Check::shows("b")]))]),
        Check::Any(_) => Check::any([Check::shows("saved"), Check::shows("done")]),
        Check::Within(..) => Check::within(30, Check::shows("Saved")),
    });
    checks.extend(units().into_iter().flat_map(|unit| {
        [
            Check::Resource {
                path: "Editor.zoom".into(),
                unit,
                is: is(),
            },
            Check::Component {
                target: target(),
                path: "Gauge.value".into(),
                unit,
                is: is(),
            },
        ]
    }));
    checks.extend([
        Check::screenshot_of("bar", target())
            .with_tolerance(Tolerance::default().with_color(4).with_pixels(0.01)),
        Check::all(Vec::<Check>::new()),
    ]);
    checks.extend(
        samples!(TextMatch {
            TextMatch::Exact(_) => TextMatch::exact("a"),
            TextMatch::Contains(_) => TextMatch::contains("b"),
            TextMatch::StartsWith(_) => TextMatch::starts_with("c"),
        })
        .into_iter()
        .map(|matching| Check::text_of(target(), matching)),
    );
    checks.extend(comparisons().into_iter().map(|is| Check::Count {
        with: vec!["Ghost".into()],
        is,
    }));
    checks
}

fn steps() -> Vec<Step> {
    let from = || Target::text("from");
    let to = || Target::text("to");
    let key = KeyCode::KeyP;
    let modifiers = Modifiers::SHIFT | Modifiers::CTRL | Modifiers::ALT | Modifiers::SUPER;
    let mut steps = samples!(Step {
        Step::MoveTo(_) => Step::move_to(from()),
        Step::Glide { .. } => Step::glide(to(), 20),
        Step::MoveBurst(_) => Step::move_burst([Vec2::new(30.0, 40.5), Vec2::new(-1.0, 0.1)]),
        Step::Press(_) => Step::Press(MouseButton::Right),
        Step::Release(_) => Step::Release(MouseButton::Middle),
        Step::Click(_) => Step::Click(MouseButton::Other(7)),
        Step::DoubleClick(_) => Step::DoubleClick(MouseButton::Right),
        Step::Drag { .. } => Step::drag(from(), to(), 5),
        Step::TouchDown { .. } => Step::touch_down(from()),
        Step::TouchMove { .. } => Step::touch_move(to()),
        Step::TouchUp { .. } => Step::touch_up(),
        Step::TouchCancel { .. } => Step::touch_cancel(),
        Step::TouchTap(_) => Step::touch_tap(from()),
        Step::LongPress { .. } => Step::long_press(from(), 40),
        Step::TouchDrag { .. } => Step::touch_drag(from(), to(), 7),
        Step::Wheel { .. } => Step::wheel(-1.5, 3.0),
        Step::ScrollIntoView(_) => Step::scroll_into_view(to()),
        Step::Key { .. } => Step::Key { key, modifiers: Modifiers::NONE },
        Step::KeyUp { .. } => Step::KeyUp { key, modifiers: Modifiers::NONE },
        Step::Tap { .. } => Step::tap(key),
        Step::Type { .. } => Step::type_text("Beta 2!\n\t\""),
        Step::Fill { .. } => Step::fill("New\n\"text\"", to()),
        Step::Wait(_) => Step::wait(u16::MAX),
        Step::Check(_) => Step::check(Check::shows("Pause")),
        Step::Capture { .. } => Step::capture("ghosts", Measure::count_of(["Ghost"])),
        Step::Caption(_) => Step::caption("done, \"really\""),
        Step::App(_) => Step::App(
            AppActionValue::from_ron("ServerSays(\"full\")").expect("one RON value"),
        ),
        Step::Resize { .. } => Step::resize(400, 600),
        Step::Rescale(_) => Step::rescale(1.5),
        Step::Timeout(..) => Step::click().with_timeout(120),
        Step::Force(_) => Step::click().with_timeout(3).forced(),
        Step::Group { .. } => Step::group(
            "outer",
            [Step::group("inner", [Step::wait(1)]), Step::group("empty", [])],
        ),
    });
    steps.extend([
        Step::touch_down_with(from(), 2),
        Step::touch_move_with(to(), 2),
        Step::touch_up_with(2),
        Step::touch_cancel_with(2),
        Step::Key { key, modifiers },
        Step::KeyUp { key, modifiers },
        Step::tap_with(key, modifiers),
        Step::type_into("Gamma", to()),
    ]);
    steps
}

#[test]
fn every_script_variant_round_trips_through_ron() {
    let targets = targets().into_iter().chain(roles()).map(Step::move_to);
    let measures = measures()
        .into_iter()
        .map(|value| Step::capture("name", value));
    let checks = checks();
    let expects = checks.iter().cloned().map(|check| {
        let mut script = Scenario::new("expect").to_script();
        script.expect.push(check);
        script
    });
    let scripts = steps()
        .into_iter()
        .chain(targets)
        .chain(measures)
        .chain(checks.iter().cloned().map(Step::Check))
        .map(|step| Scenario::new("step").step(step).to_script());
    for script in scripts.chain(expects) {
        assert_round_trips(&script);
    }
}

#[test]
fn every_script_field_round_trips_through_ron() {
    // No `..`: a new field must get a value here that is not left out when written.
    assert_round_trips(&Script {
        format_version: FORMAT_VERSION,
        name: "every field".into(),
        window_size: Some((640, 480)),
        scale_factor: Some(1.5),
        action_timeout: Some(90),
        setup: Some(Setup::App(
            AppSetupValue::from_ron("SavedWorld(\"start.ron\")").expect("one RON value"),
        )),
        view: Some(View::App(
            AppViewValue::from_ron("TopDown").expect("one RON value"),
        )),
        variants: vec!["default".into(), "compact".into()],
        tags: vec!["smoke".into(), "menu".into()],
        skip: Some("not on this runner".into()),
        fixme: Some("the label is clipped".into()),
        should_fail: Some("the count is off by one".into()),
        steps: vec![Step::wait(1)],
        expect: vec![Check::shows("Pause")],
    });
}
