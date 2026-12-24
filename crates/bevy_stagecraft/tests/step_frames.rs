#![allow(
    clippy::indexing_slicing,
    reason = "tests may panic on a broken expectation"
)]

use bevy::{
    input::keyboard::KeyCode, input::mouse::MouseButton, input_focus::tab_navigation::TabIndex,
    math::Vec2, prelude::*, text::EditableText, ui_widgets::TextInput,
};
use bevy_stagecraft::{Check, Measure, Modifiers, Scenario, ScenarioReport, Step, Target};

#[derive(Resource, Default, Reflect)]
#[reflect(Resource)]
struct Marker(u32);

fn play(steps: Vec<Step>) -> ScenarioReport {
    let report = Scenario::new("frames")
        .setup(|world: &mut World| {
            world.init_resource::<Marker>();
            world.spawn(Camera2d);
            world.spawn((
                Name::new("panel"),
                Node {
                    width: px(10),
                    height: px(10),
                    ..default()
                },
            ));
            world.spawn((
                Name::new("field"),
                TextInput,
                TabIndex(0),
                EditableText::new(""),
                Node {
                    position_type: PositionType::Absolute,
                    top: px(300),
                    width: px(100),
                    height: px(40),
                    ..default()
                },
            ));
        })
        .steps(steps)
        .run_headless();
    assert!(report.passed(), "{:?}", report.failures());
    report
}

const fn at(x: f32) -> Target {
    Target::screen(Vec2::new(x, 100.0))
}

fn every_kind_of_step() -> Vec<Step> {
    vec![
        Step::move_to(at(10.0)),
        Step::glide(at(20.0), 0),
        Step::glide(at(30.0), 4),
        Step::move_burst([Vec2::new(1.0, 1.0), Vec2::new(2.0, 2.0)]),
        Step::press(),
        Step::release(),
        Step::click(),
        Step::double_click(),
        Step::drag(at(10.0), at(50.0), 0),
        Step::drag(at(10.0), at(50.0), 5),
        Step::touch_down(at(10.0)),
        Step::touch_move(at(20.0)),
        Step::touch_up(),
        Step::touch_down(at(10.0)),
        Step::touch_cancel(),
        Step::touch_tap(at(10.0)),
        Step::long_press(at(10.0), 0),
        Step::long_press(at(10.0), 5),
        Step::touch_drag(at(10.0), at(50.0), 0),
        Step::touch_drag(at(10.0), at(50.0), 5),
        Step::wheel(0.0, 10.0),
        Step::scroll_into_view(Target::Name("panel".into())),
        Step::scroll_into_view(Target::Name("panel".into())).forced(),
        Step::Key {
            key: KeyCode::KeyA,
            modifiers: default(),
        },
        Step::KeyUp {
            key: KeyCode::KeyA,
            modifiers: default(),
        },
        Step::tap(KeyCode::KeyB),
        Step::tap_with(KeyCode::KeyB, Modifiers::CTRL),
        Step::type_text("héllo"),
        Step::type_text(""),
        Step::type_into("ab", at(10.0)),
        Step::fill("cd", Target::name("field")),
        Step::fill("", Target::name("field")),
        Step::wait(0),
        Step::wait(3),
        Step::check(Check::resource::<Marker>(".0").eq(0_u32)),
        Step::capture("marker", Measure::resource::<Marker>(".0")),
        Step::Caption("said".to_owned()),
        Step::move_to(at(10.0)).with_timeout(5),
        Step::Click(MouseButton::Left).forced(),
        Step::drag(at(10.0), at(50.0), 2).forced(),
        Step::group(
            "grouped",
            [Step::wait(2), Step::group("inner", [Step::click()])],
        ),
    ]
}

#[test]
fn every_step_takes_the_frames_it_says_it_takes() {
    let steps = every_kind_of_step();
    let said: u32 = steps.iter().map(Step::frames).sum();
    let empty = play(vec![Step::wait(0)]).frames;
    let report = play(steps);
    for pair in report.steps.windows(2) {
        assert_eq!(
            pair[1].frame - pair[0].frame,
            pair[0].step.frames(),
            "{:?}",
            pair[0].step
        );
    }
    assert_eq!(report.frames - empty, said);
}
