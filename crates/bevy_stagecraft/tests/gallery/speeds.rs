use crate::support::*;
use bevy::{
    input::{ButtonInput, keyboard::KeyCode},
    input_focus::tab_navigation::TabIndex,
    prelude::*,
    text::EditableText,
    ui::px,
    ui_widgets::{Activate, Button, TextInput},
};
use bevy_stagecraft::{
    Check, Gallery, GalleryAction, GalleryPlugin, Modifiers, Scenario, Speed, Step, Target,
    player::ScenarioReport,
};

/// What the app made of the input, in the order it saw it.
#[derive(Resource, Default)]
struct Seen(Vec<String>);

fn pad(name: &'static str, left: i32) -> impl Bundle {
    (
        AppRoot,
        Button,
        Node {
            position_type: PositionType::Absolute,
            left: px(left),
            top: px(100),
            width: px(100),
            height: px(60),
            ..Node::default()
        },
        BackgroundColor(Color::WHITE),
        children![Text::new(name)],
    )
}

fn spawn_pads(world: &mut World) {
    world.init_resource::<Seen>();
    world
        .spawn(pad("Press", 20))
        .observe(|_: On<Activate>, mut seen: ResMut<Seen>| seen.0.push("activated".into()))
        .observe(|click: On<PointerClick>, mut seen: ResMut<Seen>| {
            seen.0.push(format!("click {}", click.count));
        });
    world
        .spawn(pad("Handle", 200))
        .observe(|_: On<PointerDragStart>, mut seen: ResMut<Seen>| seen.0.push("drag".into()))
        .observe(|_: On<PointerDragEnd>, mut seen: ResMut<Seen>| seen.0.push("dropped".into()));
    world.spawn((
        AppRoot,
        TextInput,
        TabIndex(0),
        EditableText::new(""),
        Node {
            position_type: PositionType::Absolute,
            left: px(20),
            top: px(200),
            width: px(300),
            height: px(40),
            ..Node::default()
        },
        children![Text::new("Name")],
    ));
}

fn see_shortcut(keys: Res<ButtonInput<KeyCode>>, mut seen: Option<ResMut<Seen>>) {
    if keys.just_pressed(KeyCode::KeyS)
        && keys.pressed(KeyCode::ControlLeft)
        && let Some(seen) = seen.as_mut()
    {
        seen.0.push("shortcut".into());
    }
}

fn mixed_input() -> Scenario {
    let press = || Target::text("Press");
    Scenario::new("mixed input").setup(spawn_pads).steps([
        Step::move_to(press()),
        Step::click(),
        Step::click(),
        Step::drag(
            Target::text("Handle"),
            Target::screen(Vec2::new(500.0, 300.0)),
            6,
        ),
        Step::touch_down(press()),
        Step::wait(30),
        Step::touch_up(),
        Step::touch_tap(press()),
        Step::touch_drag(
            Target::text("Handle"),
            Target::screen(Vec2::new(500.0, 300.0)),
            5,
        ),
        Step::tap_with(KeyCode::KeyS, Modifiers::CTRL),
        // No widget to confirm a hover on, so the click is queued right before the text.
        Step::type_into("ab", Target::screen(Vec2::new(100.0, 220.0))),
        Step::type_text("cd"),
        Step::wait(3),
        Step::check(Check::shows("abcd")),
    ])
}

/// What the app saw, and the failures the scenario reported.
fn seen_at(speed: Speed) -> (Vec<String>, Vec<String>) {
    let mut app = app_with(
        GalleryPlugin::new(Gallery::new().group("All", [mixed_input()])).with_reset(reset_app),
    );
    app.add_systems(Update, see_shortcut);
    ask(&mut app, GalleryAction::SetSpeed(speed));
    ask(&mut app, GalleryAction::Select(0));
    run_until(&mut app, 1000, finished);
    let seen = app.world().resource::<Seen>().0.clone();
    let report = app.world().resource::<ScenarioReport>();
    let failures = report
        .failures()
        .iter()
        .map(|failure| format!("{failure:?}"))
        .collect();
    (seen, failures)
}

#[test]
fn every_speed_gives_the_app_the_same_clicks_drag_touches_shortcut_and_text() {
    let (normal, failures) = seen_at(Speed::Normal);
    assert!(failures.is_empty(), "at 1x: {failures:?}");
    let times = |wanted| normal.iter().filter(|seen| *seen == wanted).count();
    for (wanted, count) in [
        ("activated", 4),
        ("click 2", 2),
        ("drag", 2),
        ("dropped", 2),
        ("shortcut", 1),
    ] {
        assert_eq!(times(wanted), count, "{wanted}: {normal:?}");
    }
    for speed in Speed::ALL {
        let (seen, failures) = seen_at(speed);
        assert_eq!(seen, normal, "at {}", speed.label());
        assert!(failures.is_empty(), "at {}: {failures:?}", speed.label());
    }
}
