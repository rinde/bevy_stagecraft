#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests may panic on a broken expectation"
)]

use bevy::{
    input::{ButtonState, keyboard::KeyCode, mouse::MouseButton, touch::TouchPhase},
    math::Vec2,
};
use bevy_stagecraft::{
    Check, Modifiers, RecordedEvent, RecordedKind, Step, StepOptions, Target, read_log,
    steps_from_events,
};

const fn at(frame: u32, kind: RecordedKind) -> RecordedEvent {
    RecordedEvent { frame, kind }
}

const fn moved(frame: u32, x: f32, y: f32) -> RecordedEvent {
    at(frame, RecordedKind::Moved(Vec2::new(x, y)))
}

const fn button(frame: u32, state: ButtonState, x: f32, y: f32, target: Target) -> RecordedEvent {
    at(
        frame,
        RecordedKind::Button {
            button: MouseButton::Left,
            state,
            position: Vec2::new(x, y),
            target,
        },
    )
}

const fn key(frame: u32, key: KeyCode, state: ButtonState) -> RecordedEvent {
    at(
        frame,
        RecordedKind::Key {
            key,
            state,
            text: None,
        },
    )
}

fn typed_key(frame: u32, key: KeyCode, text: &str) -> RecordedEvent {
    at(
        frame,
        RecordedKind::Key {
            key,
            state: ButtonState::Pressed,
            text: Some(text.to_owned()),
        },
    )
}

fn convert(events: &[RecordedEvent]) -> Vec<Step> {
    let last = events.last().map_or(0, |event| event.frame);
    steps_from_events(events, last, &StepOptions::default())
}

#[test]
fn a_straight_path_of_many_samples_becomes_one_glide() {
    let mut events = vec![moved(0, 0.0, 0.0)];
    events
        .extend((1_u16..=40).map(|i| moved(u32::from(i), 5.0 * f32::from(i), 2.0 * f32::from(i))));
    let steps = convert(&events);
    let glides: Vec<_> = steps
        .iter()
        .filter(|step| matches!(step, Step::Glide { .. }))
        .collect();
    assert_eq!(glides.len(), 1, "{steps:?}");
    assert_eq!(
        glides[0],
        &Step::Glide {
            target: Target::screen(Vec2::new(200.0, 80.0)),
            frames: 40
        }
    );
}

#[test]
fn a_path_with_a_corner_keeps_the_corner() {
    let mut events = vec![moved(0, 0.0, 0.0)];
    events.extend((1_u16..=20).map(|i| moved(u32::from(i), 10.0 * f32::from(i), 0.0)));
    events.extend((1_u16..=20).map(|i| moved(20 + u32::from(i), 200.0, 10.0 * f32::from(i))));
    let glides = convert(&events)
        .into_iter()
        .filter(|step| matches!(step, Step::Glide { .. }))
        .count();
    assert_eq!(glides, 2);
}

#[test]
fn a_press_and_release_in_place_is_a_click_on_the_label() {
    let label = Target::text("+1");
    let events = [
        moved(5, 100.0, 50.0),
        button(6, ButtonState::Pressed, 100.0, 50.0, label.clone()),
        button(8, ButtonState::Released, 100.0, 50.0, label),
    ];
    let steps = convert(&events);
    assert!(steps.contains(&Step::click()), "{steps:?}");
    assert!(
        steps.iter().any(|step| matches!(
            step,
            Step::MoveTo(Target::Text(text)) if text == "+1"
        )),
        "the move to the button is by label: {steps:?}"
    );
}

#[test]
fn a_path_that_ends_on_a_button_glides_to_its_label() {
    let mut events = vec![moved(0, 0.0, 0.0), moved(1, 5.0, 0.0)];
    events
        .extend((2_u16..=30).map(|i| moved(u32::from(i), 5.0 * f32::from(i), 3.0 * f32::from(i))));
    events.push(button(
        31,
        ButtonState::Pressed,
        150.0,
        90.0,
        Target::text("Go"),
    ));
    events.push(button(
        32,
        ButtonState::Released,
        150.0,
        90.0,
        Target::text("Go"),
    ));
    let steps = convert(&events);
    assert!(
        steps.iter().any(|step| matches!(
            step,
            Step::Glide { target: Target::Text(text), .. } if text == "Go"
        )),
        "{steps:?}"
    );
}

#[test]
fn a_straight_press_move_release_is_a_drag() {
    let events = [
        moved(0, 10.0, 10.0),
        button(
            5,
            ButtonState::Pressed,
            10.0,
            10.0,
            Target::screen(Vec2::new(10.0, 10.0)),
        ),
        moved(10, 60.0, 10.0),
        moved(15, 110.0, 10.0),
        button(
            16,
            ButtonState::Released,
            110.0,
            10.0,
            Target::screen(Vec2::new(110.0, 10.0)),
        ),
    ];
    let steps = convert(&events);
    assert!(
        steps.iter().any(|step| matches!(
            step,
            Step::Drag { from: Target::Screen(from), to: Target::Screen(to), frames: 9 }
                if *from == Vec2::new(10.0, 10.0) && *to == Vec2::new(110.0, 10.0)
        )),
        "{steps:?}"
    );
}

#[test]
fn a_very_short_straight_drag_is_spelled_out_so_it_does_not_play_longer_than_needed() {
    let from = Target::screen(Vec2::new(10.0, 10.0));
    let to = Target::screen(Vec2::new(110.0, 10.0));
    // A press, a move and a release are a frame each, so 3 frames is the least a drag can take.
    for (held, takes) in [(0, 3), (1, 3), (2, 3), (3, 4), (4, 5)] {
        let events = [
            button(10, ButtonState::Pressed, 10.0, 10.0, from.clone()),
            button(10 + held, ButtonState::Released, 110.0, 10.0, to.clone()),
        ];
        let steps = convert(&events);
        let release_end = steps
            .iter()
            .rposition(|step| !matches!(step, Step::Wait(_)))
            .unwrap();
        assert_eq!(
            played_frames(steps.get(..=release_end).unwrap()),
            10 + takes,
            "released after {held} frames: {steps:?}"
        );
        assert_eq!(
            steps.iter().any(|step| matches!(step, Step::Drag { .. })),
            held >= 3,
            "released after {held} frames: {steps:?}"
        );
    }
}

#[test]
fn a_bent_drag_is_spelled_out_so_the_bend_is_kept() {
    let mut events = vec![
        moved(0, 0.0, 0.0),
        button(
            1,
            ButtonState::Pressed,
            0.0,
            0.0,
            Target::screen(Vec2::ZERO),
        ),
    ];
    events.extend((1_u16..=10).map(|i| moved(1 + u32::from(i), 10.0 * f32::from(i), 0.0)));
    events.extend((1_u16..=10).map(|i| moved(11 + u32::from(i), 100.0, 10.0 * f32::from(i))));
    events.push(button(
        22,
        ButtonState::Released,
        100.0,
        100.0,
        Target::screen(Vec2::new(100.0, 100.0)),
    ));
    let steps = convert(&events);
    assert!(steps.contains(&Step::press()), "{steps:?}");
    assert!(steps.contains(&Step::release()), "{steps:?}");
    assert!(!steps.iter().any(|step| matches!(step, Step::Drag { .. })));
}

#[test]
fn long_idle_time_is_shortened_to_a_short_wait() {
    let events = [
        moved(0, 10.0, 10.0),
        button(
            1,
            ButtonState::Pressed,
            10.0,
            10.0,
            Target::screen(Vec2::new(10.0, 10.0)),
        ),
        button(
            2,
            ButtonState::Released,
            10.0,
            10.0,
            Target::screen(Vec2::new(10.0, 10.0)),
        ),
        button(
            1002,
            ButtonState::Pressed,
            10.0,
            10.0,
            Target::screen(Vec2::new(10.0, 10.0)),
        ),
        button(
            1003,
            ButtonState::Released,
            10.0,
            10.0,
            Target::screen(Vec2::new(10.0, 10.0)),
        ),
    ];
    let steps = convert(&events);
    let longest = steps
        .iter()
        .filter_map(|step| match step {
            Step::Wait(frames) => Some(*frames),
            _ => None,
        })
        .max()
        .unwrap();
    assert_eq!(longest, 30, "{steps:?}");
}

#[test]
fn short_gaps_keep_their_length() {
    let events = [
        moved(0, 10.0, 10.0),
        button(
            1,
            ButtonState::Pressed,
            10.0,
            10.0,
            Target::screen(Vec2::new(10.0, 10.0)),
        ),
        button(
            2,
            ButtonState::Released,
            10.0,
            10.0,
            Target::screen(Vec2::new(10.0, 10.0)),
        ),
        button(
            32,
            ButtonState::Pressed,
            10.0,
            10.0,
            Target::screen(Vec2::new(10.0, 10.0)),
        ),
        button(
            33,
            ButtonState::Released,
            10.0,
            10.0,
            Target::screen(Vec2::new(10.0, 10.0)),
        ),
    ];
    assert!(convert(&events).contains(&Step::Wait(30)));
}

fn idle_then_click_on(end: &Target) -> Vec<RecordedEvent> {
    let here = Target::screen(Vec2::new(10.0, 10.0));
    let mut events = vec![
        moved(0, 10.0, 10.0),
        button(1, ButtonState::Pressed, 10.0, 10.0, here.clone()),
        button(2, ButtonState::Released, 10.0, 10.0, here),
    ];
    events.extend((1_u16..=20).map(|i| {
        moved(
            81 + u32::from(i),
            7.0f32.mul_add(f32::from(i), 10.0),
            4.0f32.mul_add(f32::from(i), 10.0),
        )
    }));
    events.push(button(102, ButtonState::Pressed, 150.0, 90.0, end.clone()));
    events.push(button(103, ButtonState::Released, 150.0, 90.0, end.clone()));
    events
}

fn longest_wait(steps: &[Step]) -> u16 {
    steps
        .iter()
        .filter_map(|step| match step {
            Step::Wait(frames) => Some(*frames),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

#[test]
fn idle_time_before_the_pointer_goes_to_a_widget_is_shortened_further() {
    let to_widget = convert(&idle_then_click_on(&Target::text("Save")));
    assert!(
        to_widget.iter().any(|step| matches!(
            step,
            Step::Glide { target: Target::Text(text), .. } if text == "Save"
        )),
        "{to_widget:?}"
    );
    assert_eq!(
        longest_wait(&to_widget),
        StepOptions::default().widget_idle_wait,
        "playback waits for the widget itself: {to_widget:?}"
    );

    let to_position = convert(&idle_then_click_on(&Target::screen(Vec2::new(150.0, 90.0))));
    assert!(
        longest_wait(&to_position) > 60,
        "a position is not waited for, so the idle time stays: {to_position:?}"
    );
}

#[test]
fn idle_time_before_a_jump_to_a_widget_is_shortened_further() {
    let save = Target::text("Save");
    let events = [
        button(1, ButtonState::Pressed, 10.0, 10.0, save.clone()),
        button(2, ButtonState::Released, 10.0, 10.0, save.clone()),
        button(80, ButtonState::Pressed, 150.0, 90.0, save.clone()),
        button(81, ButtonState::Released, 150.0, 90.0, save),
    ];
    let steps = convert(&events);
    assert_eq!(
        longest_wait(&steps),
        StepOptions::default().widget_idle_wait,
        "{steps:?}"
    );
}

#[test]
fn a_modifier_held_around_a_key_folds_into_the_tap() {
    let events = [
        key(3, KeyCode::ControlLeft, ButtonState::Pressed),
        key(4, KeyCode::KeyS, ButtonState::Pressed),
        key(5, KeyCode::KeyS, ButtonState::Released),
        key(6, KeyCode::ControlLeft, ButtonState::Released),
    ];
    assert!(convert(&events).contains(&Step::tap_with(KeyCode::KeyS, Modifiers::CTRL)),);
}

#[test]
fn a_modifier_held_while_clicking_stays_a_held_key() {
    let at_ten = Target::screen(Vec2::new(10.0, 10.0));
    let events = [
        moved(0, 10.0, 10.0),
        key(2, KeyCode::ShiftLeft, ButtonState::Pressed),
        button(3, ButtonState::Pressed, 10.0, 10.0, at_ten.clone()),
        button(4, ButtonState::Released, 10.0, 10.0, at_ten),
        key(6, KeyCode::ShiftLeft, ButtonState::Released),
    ];
    let steps = convert(&events);
    let order: Vec<_> = steps
        .iter()
        .filter(|step| !matches!(step, Step::Wait(_) | Step::MoveTo(_)))
        .collect();
    assert!(matches!(
        order[0],
        Step::Key {
            key: KeyCode::ShiftLeft,
            ..
        }
    ));
    assert_eq!(order[1], &Step::click());
    assert!(matches!(
        order[2],
        Step::KeyUp {
            key: KeyCode::ShiftLeft,
            ..
        }
    ));
}

#[test]
fn the_session_ends_with_a_settling_wait() {
    let events = [
        key(3, KeyCode::KeyA, ButtonState::Pressed),
        key(4, KeyCode::KeyA, ButtonState::Released),
    ];
    let steps = convert(&events);
    assert!(matches!(steps.last(), Some(Step::Wait(_))), "{steps:?}");
    let settled = 4 + StepOptions::default().settle_frames;
    assert_eq!(played_frames(&steps), settled, "{steps:?}");
}

#[test]
fn wheel_messages_of_one_frame_add_up() {
    let at_ten = Vec2::new(10.0, 10.0);
    let events = [
        moved(0, 10.0, 10.0),
        at(
            4,
            RecordedKind::Wheel {
                x: 0.0,
                y: 24.0,
                position: at_ten,
            },
        ),
        at(
            4,
            RecordedKind::Wheel {
                x: 0.0,
                y: 24.0,
                position: at_ten,
            },
        ),
    ];
    assert!(convert(&events).contains(&Step::wheel(0.0, 48.0)));
}

#[test]
fn a_checkpoint_falls_between_the_steps_around_it_and_is_no_step_itself() {
    let label = Target::text("+1");
    let events = [
        moved(0, 50.0, 50.0),
        button(10, ButtonState::Pressed, 50.0, 50.0, label.clone()),
        button(11, ButtonState::Released, 50.0, 50.0, label.clone()),
        at(30, RecordedKind::Checkpoint),
        button(40, ButtonState::Pressed, 50.0, 50.0, label.clone()),
        button(41, ButtonState::Released, 50.0, 50.0, label),
        at(60, RecordedKind::Checkpoint),
    ];
    let logged = read_log(&events, 70, &StepOptions::default());
    assert_eq!(
        logged.steps,
        steps_from_events(&events, 70, &StepOptions::default())
    );
    assert_eq!(logged.checkpoints.len(), 2);
    let clicks: Vec<usize> = logged
        .steps
        .iter()
        .enumerate()
        .filter(|(_, step)| **step == Step::click())
        .map(|(index, _)| index)
        .collect();
    assert_eq!(clicks.len(), 2, "{:?}", logged.steps);
    assert!(
        clicks[0] < logged.checkpoints[0] && logged.checkpoints[0] <= clicks[1],
        "the first checkpoint is between the clicks: {logged:?}"
    );
    assert!(clicks[1] < logged.checkpoints[1], "{logged:?}");
    let before = played_frames(&logged.steps[..logged.checkpoints[0]]);
    assert_eq!(before, 30, "{logged:?}");
}

#[test]
fn a_checkpoint_while_a_button_is_held_keeps_the_press_and_release_apart() {
    let label = Target::text("+1");
    let events = [
        moved(0, 50.0, 50.0),
        button(10, ButtonState::Pressed, 50.0, 50.0, label.clone()),
        at(12, RecordedKind::Checkpoint),
        button(14, ButtonState::Released, 50.0, 50.0, label),
    ];
    let logged = read_log(&events, 20, &StepOptions::default());
    let press = logged
        .steps
        .iter()
        .position(|step| *step == Step::press())
        .unwrap();
    let release = logged
        .steps
        .iter()
        .position(|step| *step == Step::release())
        .unwrap();
    assert!(press < logged.checkpoints[0] && logged.checkpoints[0] <= release);
}

#[test]
fn a_checkpoint_inside_a_folded_chord_moves_after_it() {
    let events = [
        key(0, KeyCode::ControlLeft, ButtonState::Pressed),
        at(1, RecordedKind::Checkpoint),
        key(2, KeyCode::KeyS, ButtonState::Pressed),
        key(3, KeyCode::KeyS, ButtonState::Released),
        key(4, KeyCode::ControlLeft, ButtonState::Released),
    ];
    let logged = read_log(&events, 20, &StepOptions::default());
    let tap = logged
        .steps
        .iter()
        .position(|step| *step == Step::tap_with(KeyCode::KeyS, Modifiers::CTRL))
        .unwrap();
    assert_eq!(logged.checkpoints, vec![tap + 2], "{logged:?}");
}

#[test]
fn a_folded_chord_keeps_the_recorded_duration() {
    let events = [
        key(3, KeyCode::ControlLeft, ButtonState::Pressed),
        key(4, KeyCode::KeyS, ButtonState::Pressed),
        key(5, KeyCode::KeyS, ButtonState::Released),
        key(6, KeyCode::ControlLeft, ButtonState::Released),
        at(9, RecordedKind::Checkpoint),
    ];
    let logged = read_log(&events, 60, &StepOptions::default());
    assert!(
        logged
            .steps
            .contains(&Step::tap_with(KeyCode::KeyS, Modifiers::CTRL)),
        "{logged:?}"
    );
    assert_eq!(played_frames(&logged.steps), 60, "{logged:?}");
    let before = played_frames(&logged.steps[..logged.checkpoints[0]]);
    assert_eq!(before, 9, "{logged:?}");
}

fn typed_pair(frame: u32, code: KeyCode, text: &str) -> [RecordedEvent; 2] {
    [
        typed_key(frame, code, text),
        key(frame + 2, code, ButtonState::Released),
    ]
}

fn typed_texts(steps: &[Step]) -> Vec<&str> {
    steps
        .iter()
        .filter_map(|step| match step {
            Step::Type { text, into: None } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn consecutive_character_keys_become_one_type_step() {
    let mut events = Vec::new();
    events.push(key(3, KeyCode::ShiftLeft, ButtonState::Pressed));
    events.extend(typed_pair(4, KeyCode::KeyA, "A"));
    events.push(key(7, KeyCode::ShiftLeft, ButtonState::Released));
    events.extend(typed_pair(10, KeyCode::KeyL, "l"));
    events.extend(typed_pair(14, KeyCode::KeyP, "p"));
    events.extend(typed_pair(18, KeyCode::KeyH, "h"));
    events.extend(typed_pair(22, KeyCode::KeyA, "a"));
    let steps = convert(&events);
    assert_eq!(typed_texts(&steps), ["Alpha"], "{steps:?}");
    assert!(
        steps.iter().all(|step| !matches!(
            step,
            Step::Key { .. } | Step::KeyUp { .. } | Step::Tap { .. }
        )),
        "no key steps are left over: {steps:?}"
    );
}

#[test]
fn the_text_comes_from_what_the_keyboard_reported_not_the_us_layout() {
    let mut events = Vec::new();
    events.extend(typed_pair(3, KeyCode::KeyQ, "a"));
    events.extend(typed_pair(6, KeyCode::KeyZ, "y"));
    let steps = convert(&events);
    assert_eq!(typed_texts(&steps), ["ay"], "{steps:?}");
}

#[test]
fn a_pause_between_characters_that_is_not_idle_does_not_split_the_run() {
    let mut events = Vec::new();
    events.extend(typed_pair(3, KeyCode::KeyA, "a"));
    events.extend(typed_pair(60, KeyCode::KeyB, "b"));
    let steps = convert(&events);
    assert_eq!(typed_texts(&steps), ["ab"], "{steps:?}");
}

#[test]
fn a_long_idle_pause_splits_the_run_in_two() {
    let mut events = Vec::new();
    events.extend(typed_pair(3, KeyCode::KeyA, "a"));
    events.extend(typed_pair(400, KeyCode::KeyB, "b"));
    let steps = convert(&events);
    assert_eq!(typed_texts(&steps), ["a", "b"], "{steps:?}");
}

#[test]
fn enter_after_typing_stays_a_tap() {
    let mut events = Vec::new();
    events.extend(typed_pair(3, KeyCode::KeyH, "h"));
    events.extend(typed_pair(6, KeyCode::KeyI, "i"));
    events.push(typed_key(9, KeyCode::Enter, "\r"));
    events.push(key(11, KeyCode::Enter, ButtonState::Released));
    let steps = convert(&events);
    assert_eq!(typed_texts(&steps), ["hi"], "{steps:?}");
    assert!(steps.contains(&Step::tap(KeyCode::Enter)), "{steps:?}");
}

/// The steps without the waits.
fn actions(steps: &[Step]) -> Vec<Step> {
    steps
        .iter()
        .filter(|step| !matches!(step, Step::Wait(_)))
        .cloned()
        .collect()
}

#[test]
fn letters_still_down_at_enter_are_typed_and_enter_stays_a_tap() {
    let up = ButtonState::Released;
    let events = [
        typed_key(3, KeyCode::KeyH, "h"),
        typed_key(5, KeyCode::KeyI, "i"),
        key(6, KeyCode::KeyH, up),
        typed_key(7, KeyCode::Enter, "\r"),
        key(8, KeyCode::KeyI, up),
        key(9, KeyCode::Enter, up),
    ];
    let steps = convert(&events);
    assert_eq!(
        actions(&steps),
        [Step::type_text("hi"), Step::tap(KeyCode::Enter)],
        "{steps:?}"
    );
}

#[test]
fn a_letter_held_long_across_tab_is_not_typed() {
    let up = ButtonState::Released;
    let events = [
        typed_key(3, KeyCode::KeyA, "a"),
        typed_key(5, KeyCode::Tab, "\t"),
        key(6, KeyCode::Tab, up),
        key(60, KeyCode::KeyA, up),
    ];
    let steps = convert(&events);
    assert!(typed_texts(&steps).is_empty(), "{steps:?}");
    assert!(
        steps.iter().any(|step| matches!(
            step,
            Step::KeyUp {
                key: KeyCode::KeyA,
                ..
            }
        )),
        "{steps:?}"
    );
}

#[test]
fn a_key_never_released_and_held_until_a_later_end_is_not_typed() {
    let events = [typed_key(3, KeyCode::KeyA, "a")];
    let steps = steps_from_events(&events, 100, &StepOptions::default());
    assert!(typed_texts(&steps).is_empty(), "{steps:?}");
}

#[test]
fn a_key_without_text_is_not_typing() {
    let events = [
        key(3, KeyCode::KeyA, ButtonState::Pressed),
        key(5, KeyCode::KeyA, ButtonState::Released),
    ];
    let steps = convert(&events);
    assert!(typed_texts(&steps).is_empty(), "{steps:?}");
    assert!(steps.contains(&Step::tap(KeyCode::KeyA)));
}

#[test]
fn a_control_chord_is_not_typing() {
    let events = [
        key(3, KeyCode::ControlLeft, ButtonState::Pressed),
        typed_key(4, KeyCode::KeyS, "s"),
        key(5, KeyCode::KeyS, ButtonState::Released),
        key(6, KeyCode::ControlLeft, ButtonState::Released),
    ];
    let steps = convert(&events);
    assert!(typed_texts(&steps).is_empty(), "{steps:?}");
    assert!(steps.contains(&Step::tap_with(KeyCode::KeyS, Modifiers::CTRL)));
}

#[test]
fn a_key_held_down_is_not_typing() {
    let events = [
        typed_key(3, KeyCode::KeyA, "a"),
        key(200, KeyCode::KeyA, ButtonState::Released),
    ];
    let steps = convert(&events);
    assert!(typed_texts(&steps).is_empty(), "{steps:?}");
}

#[test]
fn a_click_between_two_runs_keeps_them_apart() {
    let at_ten = Target::screen(Vec2::new(10.0, 10.0));
    let mut events = vec![moved(0, 10.0, 10.0)];
    events.extend(typed_pair(3, KeyCode::KeyA, "a"));
    events.push(button(8, ButtonState::Pressed, 10.0, 10.0, at_ten.clone()));
    events.push(button(9, ButtonState::Released, 10.0, 10.0, at_ten));
    events.extend(typed_pair(12, KeyCode::KeyB, "b"));
    let steps = convert(&events);
    assert_eq!(typed_texts(&steps), ["a", "b"], "{steps:?}");
}

#[test]
fn shift_held_across_several_characters_still_makes_one_type_step() {
    let mut events = vec![key(1, KeyCode::ShiftLeft, ButtonState::Pressed)];
    events.extend(typed_pair(3, KeyCode::KeyA, "A"));
    events.extend(typed_pair(6, KeyCode::KeyB, "B"));
    events.push(key(10, KeyCode::ShiftLeft, ButtonState::Released));
    let steps = convert(&events);
    assert_eq!(typed_texts(&steps), ["AB"], "{steps:?}");
}

#[test]
fn a_key_still_down_when_the_log_ends_is_typed() {
    let mut events = Vec::new();
    events.extend(typed_pair(3, KeyCode::KeyA, "a"));
    events.extend(typed_pair(6, KeyCode::KeyB, "b"));
    events.push(typed_key(9, KeyCode::KeyC, "c"));
    let steps = convert(&events);
    assert_eq!(typed_texts(&steps), ["abc"], "{steps:?}");
}

#[test]
fn shift_left_down_after_typing_is_not_part_of_the_run() {
    let mut events = Vec::new();
    events.extend(typed_pair(3, KeyCode::KeyA, "a"));
    events.push(key(6, KeyCode::ShiftLeft, ButtonState::Pressed));
    events.push(typed_key(8, KeyCode::KeyB, "B"));
    let steps = convert(&events);
    assert_eq!(typed_texts(&steps), ["a", "B"], "{steps:?}");
}

#[test]
fn a_long_run_of_single_keystrokes_becomes_one_exact_type_step() {
    let mut events = Vec::new();
    let mut expected = String::new();
    for index in 0..20_000_u32 {
        events.extend(typed_pair(index * 4, KeyCode::KeyA, "x"));
        expected.push('x');
    }
    events.push(typed_key(20_000 * 4, KeyCode::KeyB, "tail"));
    expected.push_str("tail");
    let steps = convert(&events);
    assert_eq!(typed_texts(&steps), [expected.as_str()], "{steps:?}");
}

fn played_frames(steps: &[Step]) -> u32 {
    steps.iter().map(Step::frames).sum()
}

fn tap_at(frame: u32, x: f32, y: f32) -> [RecordedEvent; 2] {
    let target = Target::screen(Vec2::new(x, y));
    [
        button(frame, ButtonState::Pressed, x, y, target.clone()),
        button(frame + 1, ButtonState::Released, x, y, target),
    ]
}

#[test]
fn a_pause_longer_than_a_u16_is_several_waits_that_add_up() {
    let options = StepOptions {
        idle_frames: 200_000,
        idle_wait: 30,
        ..StepOptions::default()
    };
    let mut events = vec![moved(0, 10.0, 10.0)];
    events.extend(tap_at(1, 10.0, 10.0));
    events.extend(tap_at(70_001, 10.0, 10.0));
    let steps = steps_from_events(&events, 70_002, &options);
    let waited: u32 = steps
        .iter()
        .filter_map(|step| match step {
            Step::Wait(frames) => Some(u32::from(*frames)),
            _ => None,
        })
        .sum();
    assert!(waited >= 70_000, "{steps:?}");
    assert!(
        steps.iter().all(|step| !matches!(step, Step::Wait(0))),
        "{steps:?}"
    );
}

#[test]
fn a_glide_longer_than_a_u16_keeps_its_length_and_its_end() {
    let events = [moved(0, 0.0, 0.0), moved(70_000, 100.0, 0.0)];
    // A pause between samples this long would end the run, so lift the limit.
    let options = StepOptions {
        idle_frames: 200_000,
        ..StepOptions::default()
    };
    let steps = steps_from_events(&events, 70_000, &options);
    let glides: Vec<_> = steps
        .iter()
        .filter_map(|step| match step {
            Step::Glide { target, frames } => Some((target, u32::from(*frames))),
            _ => None,
        })
        .collect();
    assert_eq!(glides.iter().map(|(_, frames)| frames).sum::<u32>(), 70_000);
    assert!(glides.len() >= 2, "{steps:?}");
    assert!(
        matches!(glides.last(), Some((Target::Screen(end), _)) if *end == Vec2::new(100.0, 0.0)),
        "{steps:?}"
    );
}

#[test]
fn a_drag_longer_than_a_u16_is_spelled_out_and_events_after_it_stay_in_time() {
    let from = Target::screen(Vec2::new(10.0, 10.0));
    let to = Target::screen(Vec2::new(110.0, 10.0));
    let mut events = vec![
        moved(0, 10.0, 10.0),
        button(5, ButtonState::Pressed, 10.0, 10.0, from),
        moved(70_005, 110.0, 10.0),
        button(70_006, ButtonState::Released, 110.0, 10.0, to),
    ];
    events.push(key(70_020, KeyCode::KeyA, ButtonState::Pressed));
    events.push(key(70_021, KeyCode::KeyA, ButtonState::Released));
    let options = StepOptions {
        idle_frames: 200_000,
        ..StepOptions::default()
    };
    let steps = steps_from_events(&events, 70_030, &options);
    assert!(
        steps.iter().all(|step| !matches!(step, Step::Drag { .. })),
        "{steps:?}"
    );
    let tap = steps
        .iter()
        .position(|step| matches!(step, Step::Tap { .. }))
        .unwrap();
    let before = played_frames(steps.get(..tap).unwrap());
    assert!(
        (70_019..=70_024).contains(&before),
        "the tap plays at frame {before}: {steps:?}"
    );
}

fn overlapping(first: KeyCode, second: KeyCode, released: KeyCode) -> Vec<RecordedEvent> {
    let kept = if released == first { second } else { first };
    let mut events = vec![
        key(0, first, ButtonState::Pressed),
        key(1, second, ButtonState::Pressed),
        key(2, released, ButtonState::Released),
    ];
    events.extend(typed_pair(4, KeyCode::KeyA, "a"));
    events.push(key(8, kept, ButtonState::Released));
    events
}

#[test]
fn text_stays_a_key_step_while_the_other_side_of_a_modifier_is_held() {
    let pairs = [
        (KeyCode::ControlLeft, KeyCode::ControlRight),
        (KeyCode::AltLeft, KeyCode::AltRight),
        (KeyCode::SuperLeft, KeyCode::SuperRight),
    ];
    for (left, right) in pairs {
        for released in [left, right] {
            let steps = convert(&overlapping(left, right, released));
            assert!(
                typed_texts(&steps).is_empty(),
                "{released:?} released first: {steps:?}"
            );
            assert!(
                steps.contains(&Step::tap(KeyCode::KeyA)),
                "{released:?} released first: {steps:?}"
            );
        }
    }
}

#[test]
fn text_is_typed_again_once_both_sides_of_a_modifier_are_released() {
    for released in [KeyCode::ControlLeft, KeyCode::ControlRight] {
        let mut events = overlapping(KeyCode::ControlLeft, KeyCode::ControlRight, released);
        events.extend(typed_pair(12, KeyCode::KeyB, "b"));
        let steps = convert(&events);
        assert_eq!(typed_texts(&steps), ["b"], "{steps:?}");
    }
}

#[test]
fn a_chord_folds_while_the_other_control_key_is_still_held() {
    for released in [KeyCode::ControlLeft, KeyCode::ControlRight] {
        let kept = if released == KeyCode::ControlLeft {
            KeyCode::ControlRight
        } else {
            KeyCode::ControlLeft
        };
        let events = [
            key(0, KeyCode::ControlLeft, ButtonState::Pressed),
            key(1, KeyCode::ControlRight, ButtonState::Pressed),
            key(2, released, ButtonState::Released),
            typed_key(4, KeyCode::KeyS, "s"),
            key(5, KeyCode::KeyS, ButtonState::Released),
            key(6, kept, ButtonState::Released),
        ];
        let steps = convert(&events);
        assert!(typed_texts(&steps).is_empty(), "{steps:?}");
        assert!(
            steps.contains(&Step::tap(KeyCode::KeyS)),
            "{released:?} released first: {steps:?}"
        );
    }
}

const fn touch(
    frame: u32,
    finger: u8,
    phase: TouchPhase,
    x: f32,
    y: f32,
    target: Target,
) -> RecordedEvent {
    at(
        frame,
        RecordedKind::Touch {
            finger,
            phase,
            position: Vec2::new(x, y),
            target,
        },
    )
}

const fn at_point(x: f32, y: f32) -> Target {
    Target::screen(Vec2::new(x, y))
}

fn without_waits(steps: Vec<Step>) -> Vec<Step> {
    steps
        .into_iter()
        .filter(|step| !matches!(step, Step::Wait(_)))
        .collect()
}

#[test]
fn a_finger_down_and_up_in_place_is_a_touch_tap_on_the_label() {
    let label = Target::text("+1");
    let steps = convert(&[
        touch(5, 0, TouchPhase::Started, 50.0, 50.0, label.clone()),
        touch(8, 0, TouchPhase::Ended, 50.0, 50.0, label.clone()),
    ]);
    assert_eq!(without_waits(steps), vec![Step::touch_tap(label)]);
}

#[test]
fn a_straight_finger_drag_is_one_touch_drag() {
    let mut events = vec![touch(
        10,
        0,
        TouchPhase::Started,
        0.0,
        0.0,
        at_point(0.0, 0.0),
    )];
    for step in 1_u8..=20 {
        let i = f32::from(step);
        events.push(touch(
            10 + u32::from(step),
            0,
            TouchPhase::Moved,
            5.0 * i,
            2.0 * i,
            at_point(5.0 * i, 2.0 * i),
        ));
    }
    events.push(touch(
        31,
        0,
        TouchPhase::Ended,
        100.0,
        40.0,
        at_point(100.0, 40.0),
    ));
    let steps = without_waits(convert(&events));
    assert_eq!(
        steps,
        vec![Step::touch_drag(
            at_point(0.0, 0.0),
            at_point(100.0, 40.0),
            20
        )]
    );
}

#[test]
fn a_straight_finger_drag_with_no_frame_to_move_in_is_spelled_out() {
    for held in 0_u32..=1 {
        let events = [
            touch(10, 0, TouchPhase::Started, 0.0, 0.0, at_point(0.0, 0.0)),
            touch(
                10 + held,
                0,
                TouchPhase::Ended,
                100.0,
                40.0,
                at_point(100.0, 40.0),
            ),
        ];
        let steps = without_waits(convert(&events));
        assert_eq!(
            steps,
            vec![
                Step::touch_down(at_point(0.0, 0.0)),
                Step::touch_move(at_point(100.0, 40.0)),
                Step::touch_up(),
            ],
            "held {held} frames"
        );
    }
}

#[test]
fn a_straight_finger_drag_lifting_two_frames_after_it_lands_moves_for_one() {
    let events = [
        touch(10, 0, TouchPhase::Started, 0.0, 0.0, at_point(0.0, 0.0)),
        touch(12, 0, TouchPhase::Ended, 100.0, 40.0, at_point(100.0, 40.0)),
    ];
    let steps = without_waits(convert(&events));
    assert_eq!(
        steps,
        vec![Step::touch_drag(
            at_point(0.0, 0.0),
            at_point(100.0, 40.0),
            1
        )]
    );
}

#[test]
fn a_bent_finger_path_keeps_its_corner_as_touch_moves() {
    let events = [
        touch(1, 0, TouchPhase::Started, 0.0, 0.0, at_point(0.0, 0.0)),
        touch(5, 0, TouchPhase::Moved, 20.0, 0.0, at_point(20.0, 0.0)),
        touch(10, 0, TouchPhase::Moved, 40.0, 0.0, at_point(40.0, 0.0)),
        touch(15, 0, TouchPhase::Moved, 40.0, 20.0, at_point(40.0, 20.0)),
        touch(20, 0, TouchPhase::Moved, 40.0, 40.0, at_point(40.0, 40.0)),
        touch(22, 0, TouchPhase::Ended, 40.0, 40.0, at_point(40.0, 40.0)),
    ];
    let steps = without_waits(convert(&events));
    assert_eq!(
        steps,
        vec![
            Step::touch_down(at_point(0.0, 0.0)),
            Step::touch_move(at_point(40.0, 0.0)),
            Step::touch_move(at_point(40.0, 40.0)),
            Step::touch_up(),
        ]
    );
}

#[test]
fn a_canceled_finger_is_a_touch_cancel() {
    let events = [
        touch(1, 0, TouchPhase::Started, 9.0, 9.0, at_point(9.0, 9.0)),
        touch(30, 0, TouchPhase::Canceled, 9.0, 9.0, at_point(9.0, 9.0)),
    ];
    let steps = without_waits(convert(&events));
    assert_eq!(
        steps,
        vec![Step::touch_down(at_point(9.0, 9.0)), Step::touch_cancel()]
    );
}

#[test]
fn two_fingers_at_once_are_spelled_out_with_their_finger_numbers() {
    let events = [
        touch(1, 0, TouchPhase::Started, 10.0, 10.0, at_point(10.0, 10.0)),
        touch(2, 1, TouchPhase::Started, 90.0, 10.0, at_point(90.0, 10.0)),
        touch(6, 1, TouchPhase::Ended, 90.0, 10.0, at_point(90.0, 10.0)),
        touch(8, 0, TouchPhase::Ended, 10.0, 10.0, at_point(10.0, 10.0)),
    ];
    let steps = without_waits(convert(&events));
    assert_eq!(
        steps,
        vec![
            Step::touch_down(at_point(10.0, 10.0)),
            Step::touch_down_with(at_point(90.0, 10.0), 1),
            Step::touch_up_with(1),
            Step::touch_up(),
        ]
    );
}

#[test]
fn touch_leaves_the_scripts_mouse_pointer_alone() {
    let steps = convert(&[
        moved(1, 5.0, 5.0),
        touch(10, 0, TouchPhase::Started, 70.0, 70.0, at_point(70.0, 70.0)),
        touch(12, 0, TouchPhase::Ended, 70.0, 70.0, at_point(70.0, 70.0)),
        button(20, ButtonState::Pressed, 5.0, 5.0, at_point(5.0, 5.0)),
        button(21, ButtonState::Released, 5.0, 5.0, at_point(5.0, 5.0)),
    ]);
    let steps = without_waits(steps);
    assert!(
        steps.contains(&Step::Click(MouseButton::Left)),
        "no extra MoveTo needed for the click: {steps:?}"
    );
    assert_eq!(
        steps
            .iter()
            .filter(|step| matches!(step, Step::MoveTo(_)))
            .count(),
        1,
        "{steps:?}"
    );
}

const fn resized(frame: u32, width: u32, height: u32) -> RecordedEvent {
    at(frame, RecordedKind::Resized { width, height })
}

#[test]
fn a_drag_of_the_windows_edge_is_one_resize() {
    let steps = convert(&[
        resized(1, 700, 600),
        moved(3, 690.0, 10.0),
        resized(4, 500, 600),
        moved(6, 500.0, 10.0),
        resized(60, 400, 600),
    ]);

    assert_eq!(
        steps,
        [
            Step::Wait(60),
            Step::resize(400, 600),
            Step::MoveTo(Target::screen(Vec2::new(500.0, 10.0))),
            Step::Wait(8),
        ]
    );
}

#[test]
fn a_press_or_a_long_pause_ends_a_resize() {
    for between in [&[key(10, KeyCode::Enter, ButtonState::Pressed)][..], &[]] {
        let mut events = vec![resized(1, 700, 600)];
        events.extend_from_slice(between);
        events.push(resized(100, 400, 600));

        let resizes: Vec<Step> = convert(&events)
            .into_iter()
            .filter(|step| matches!(step, Step::Resize { .. }))
            .collect();

        assert_eq!(
            resizes,
            [Step::resize(700, 600), Step::resize(400, 600)],
            "{between:?}"
        );
    }
}

#[test]
fn a_checkpoint_splits_a_resize() {
    let events = [
        resized(1, 700, 600),
        at(2, RecordedKind::Checkpoint),
        resized(3, 400, 600),
    ];

    let logged = read_log(&events, 3, &StepOptions::default());

    let before = &logged.steps[..logged.checkpoints[0]];
    assert_eq!(before, [Step::Wait(1), Step::resize(700, 600)]);
}

#[test]
fn a_modifier_held_long_around_a_key_is_not_folded_into_the_tap() {
    let events = [
        key(3, KeyCode::ControlLeft, ButtonState::Pressed),
        key(4, KeyCode::KeyS, ButtonState::Pressed),
        key(5, KeyCode::KeyS, ButtonState::Released),
        key(40, KeyCode::ControlLeft, ButtonState::Released),
    ];
    let steps = convert(&events);
    assert!(
        !steps.contains(&Step::tap_with(KeyCode::KeyS, Modifiers::CTRL)),
        "{steps:?}"
    );
}

#[test]
fn a_folded_chord_leaves_no_release_of_its_modifier_behind() {
    let events = [
        key(3, KeyCode::ControlLeft, ButtonState::Pressed),
        key(4, KeyCode::KeyS, ButtonState::Pressed),
        key(5, KeyCode::KeyS, ButtonState::Released),
        key(6, KeyCode::ControlLeft, ButtonState::Released),
    ];
    assert_eq!(
        without_waits(convert(&events)),
        [Step::tap_with(KeyCode::KeyS, Modifiers::CTRL)]
    );
}

#[test]
fn a_modifier_tapped_while_another_is_held_is_not_folded_into_a_chord() {
    let events = [
        key(3, KeyCode::ControlLeft, ButtonState::Pressed),
        key(4, KeyCode::ShiftLeft, ButtonState::Pressed),
        key(5, KeyCode::ShiftLeft, ButtonState::Released),
        key(6, KeyCode::ControlLeft, ButtonState::Released),
    ];
    let steps = convert(&events);
    assert!(
        !steps.contains(&Step::tap_with(KeyCode::ShiftLeft, Modifiers::CTRL)),
        "{steps:?}"
    );
}

#[test]
fn another_keys_release_after_a_tap_is_not_swallowed_by_a_chord() {
    let events = [
        key(1, KeyCode::ArrowUp, ButtonState::Pressed),
        key(3, KeyCode::ControlLeft, ButtonState::Pressed),
        key(4, KeyCode::KeyS, ButtonState::Pressed),
        key(5, KeyCode::KeyS, ButtonState::Released),
        key(6, KeyCode::ArrowUp, ButtonState::Released),
        key(7, KeyCode::ControlLeft, ButtonState::Released),
    ];
    let steps = convert(&events);
    assert!(
        steps.iter().any(|step| matches!(
            step,
            Step::KeyUp {
                key: KeyCode::ArrowUp,
                ..
            }
        )),
        "{steps:?}"
    );
}

#[test]
fn a_modifier_tapped_alone_does_not_count_as_held_afterwards() {
    let events = [
        key(3, KeyCode::ControlLeft, ButtonState::Pressed),
        key(4, KeyCode::ControlLeft, ButtonState::Released),
        typed_key(6, KeyCode::KeyA, "a"),
        key(7, KeyCode::KeyA, ButtonState::Released),
    ];
    let steps = convert(&events);
    assert_eq!(typed_texts(&steps), ["a"], "{steps:?}");
}

#[test]
fn a_button_still_down_at_the_end_of_the_log_is_pressed_once() {
    let events = [
        moved(0, 10.0, 10.0),
        button(1, ButtonState::Pressed, 10.0, 10.0, at_point(10.0, 10.0)),
    ];
    let steps = convert(&events);
    let presses = steps.iter().filter(|step| **step == Step::press()).count();
    assert_eq!(presses, 1, "{steps:?}");
}

#[test]
fn a_pause_in_the_moves_is_a_wait_between_two_glides_and_not_one_slow_glide() {
    let events = [
        moved(0, 0.0, 0.0),
        moved(1, 50.0, 0.0),
        moved(500, 100.0, 0.0),
    ];
    let steps = convert(&events);
    let expected = [
        Step::glide(at_point(50.0, 0.0), 1),
        Step::Wait(30),
        Step::glide(at_point(100.0, 0.0), 1),
    ];
    assert!(
        steps.windows(expected.len()).any(|three| three == expected),
        "{steps:?}"
    );
}

#[test]
fn a_path_from_nowhere_to_a_button_jumps_to_where_it_began_and_then_glides() {
    let label = Target::text("Go");
    let events = [
        moved(1, 10.0, 10.0),
        moved(2, 100.0, 50.0),
        button(3, ButtonState::Pressed, 100.0, 50.0, label.clone()),
        button(4, ButtonState::Released, 100.0, 50.0, label.clone()),
    ];
    let steps = convert(&events);
    assert!(
        steps.contains(&Step::MoveTo(at_point(10.0, 10.0))),
        "{steps:?}"
    );
    assert!(steps.contains(&Step::glide(label, 1)), "{steps:?}");
}

#[test]
fn a_pointer_reported_where_it_already_is_makes_no_glide() {
    let events = [
        moved(0, 10.0, 10.0),
        button(1, ButtonState::Pressed, 10.0, 10.0, at_point(10.0, 10.0)),
        button(2, ButtonState::Released, 10.0, 10.0, at_point(10.0, 10.0)),
        moved(20, 10.0, 10.0),
    ];
    let steps = convert(&events);
    assert!(
        !steps.iter().any(|step| matches!(step, Step::Glide { .. })),
        "{steps:?}"
    );
}

#[test]
fn a_bent_drag_that_ends_off_its_last_move_keeps_the_corner_and_the_end() {
    let events = [
        moved(0, 0.0, 0.0),
        button(1, ButtonState::Pressed, 0.0, 0.0, at_point(0.0, 0.0)),
        moved(5, 100.0, 0.0),
        button(
            10,
            ButtonState::Released,
            100.0,
            100.0,
            at_point(100.0, 100.0),
        ),
    ];
    let glides: Vec<Target> = convert(&events)
        .into_iter()
        .filter_map(|step| match step {
            Step::Glide { target, .. } => Some(target),
            _ => None,
        })
        .collect();
    assert_eq!(glides, [at_point(100.0, 0.0), at_point(100.0, 100.0)]);
}

#[test]
fn a_release_read_after_a_key_ends_its_path_on_the_label() {
    let drop = Target::text("Drop");
    let events = [
        moved(0, 0.0, 0.0),
        button(1, ButtonState::Pressed, 0.0, 0.0, at_point(0.0, 0.0)),
        key(2, KeyCode::ShiftLeft, ButtonState::Pressed),
        moved(10, 200.0, 50.0),
        button(11, ButtonState::Released, 200.0, 50.0, drop.clone()),
    ];
    let steps = convert(&events);
    assert!(
        steps
            .iter()
            .any(|step| matches!(step, Step::Glide { target, .. } if *target == drop)),
        "{steps:?}"
    );
}

#[test]
fn the_legs_of_a_glide_longer_than_a_u16_meet_on_the_straight_line() {
    let events = [moved(0, 0.0, 0.0), moved(131_070, 100.0, 0.0)];
    let options = StepOptions {
        idle_frames: 200_000,
        ..StepOptions::default()
    };
    let steps = steps_from_events(&events, 131_070, &options);
    let glides: Vec<_> = steps
        .iter()
        .filter(|step| matches!(step, Step::Glide { .. }))
        .collect();
    assert_eq!(
        glides,
        [
            &Step::glide(at_point(50.0, 0.0), u16::MAX),
            &Step::glide(at_point(100.0, 0.0), u16::MAX),
        ]
    );
}

#[test]
fn wheel_messages_of_one_frame_add_up_sideways_too() {
    let position = Vec2::new(10.0, 10.0);
    let turn = |x| {
        at(
            4,
            RecordedKind::Wheel {
                x,
                y: 1.0,
                position,
            },
        )
    };
    let events = [moved(0, 10.0, 10.0), turn(8.0), turn(4.0)];
    assert!(convert(&events).contains(&Step::wheel(12.0, 2.0)));
}

#[test]
fn a_logged_check_is_a_step_in_its_place() {
    let check = Check::shows("Saved");
    let events = [
        key(1, KeyCode::ArrowUp, ButtonState::Pressed),
        at(5, RecordedKind::Check(check.clone())),
        key(9, KeyCode::ArrowUp, ButtonState::Released),
    ];
    let steps = without_waits(convert(&events));
    assert_eq!(steps.get(1), Some(&Step::check(check)), "{steps:?}");
}

#[test]
fn another_fingers_move_during_a_gesture_is_not_taken_for_this_fingers() {
    let events = [
        touch(1, 1, TouchPhase::Started, 90.0, 10.0, at_point(90.0, 10.0)),
        touch(2, 0, TouchPhase::Started, 10.0, 10.0, at_point(10.0, 10.0)),
        touch(3, 1, TouchPhase::Moved, 90.0, 80.0, at_point(90.0, 80.0)),
        touch(4, 0, TouchPhase::Ended, 10.0, 10.0, at_point(10.0, 10.0)),
        touch(5, 1, TouchPhase::Ended, 90.0, 80.0, at_point(90.0, 80.0)),
    ];
    let steps = convert(&events);
    assert!(
        steps.contains(&Step::touch_move_with(at_point(90.0, 80.0), 1)),
        "{steps:?}"
    );
}
