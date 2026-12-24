//! A plain app with two buttons, side by side from 500 pixels up and in one column below.

#![allow(
    dead_code,
    unreachable_pub,
    reason = "each test target uses some of this"
)]

use bevy::{
    prelude::*,
    ui::px,
    ui_widgets::{Activate, Button},
    window::{WindowResized, WindowScaleFactorChanged},
};

#[derive(Resource, Default)]
pub struct Clicked(pub Vec<&'static str>);

#[derive(Resource, Default)]
pub struct Rescales(pub Vec<f64>);

#[derive(Component)]
pub struct Toolbar;

pub fn spawn_toolbar(world: &mut World) {
    let toolbar = world
        .spawn((
            Toolbar,
            Node {
                position_type: PositionType::Absolute,
                flex_direction: FlexDirection::Row,
                ..Node::default()
            },
        ))
        .id();
    for label in ["First", "Second"] {
        world
            .spawn((
                Button,
                ChildOf(toolbar),
                Node {
                    width: px(200),
                    height: px(100),
                    ..Node::default()
                },
                BackgroundColor(Color::WHITE),
                children![Text::new(label)],
            ))
            .observe(move |_: On<Activate>, mut clicked: ResMut<Clicked>| clicked.0.push(label));
    }
}

fn follow_the_window(
    mut resized: MessageReader<WindowResized>,
    mut rescaled: MessageReader<WindowScaleFactorChanged>,
    mut toolbars: Query<&mut Node, With<Toolbar>>,
    mut seen: ResMut<Rescales>,
) {
    for window in resized.read() {
        for mut toolbar in &mut toolbars {
            toolbar.flex_direction = if window.width < 500.0 {
                FlexDirection::Column
            } else {
                FlexDirection::Row
            };
        }
    }
    seen.0
        .extend(rescaled.read().map(|window| window.scale_factor));
}

pub fn add_responsive_app(app: &mut App) {
    app.init_resource::<Clicked>()
        .init_resource::<Rescales>()
        .add_systems(Update, follow_the_window);
}
