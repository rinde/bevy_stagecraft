//! Removes the real mouse, keyboard and touch input aimed at the primary window
//! while the script or pick mode has it, and routes the Scenarios window's.

use bevy::camera::NormalizedRenderTarget;
use bevy::{
    app::AppExit,
    asset::uuid::Uuid,
    ecs::{
        entity::{ContainsEntity, Entity},
        message::{Message, MessageReader, MessageWriter, Messages},
        observer::On,
        query::With,
        resource::Resource,
        system::{Commands, Query, Res, ResMut},
    },
    input::{
        ButtonState,
        keyboard::{KeyCode, KeyboardInput},
        mouse::{MouseButton, MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel},
        touch::TouchInput,
    },
    input_focus::{AcquireFocus, InputFocusVisible},
    log::{error, info},
    math::Vec2,
    picking::{
        input::PointerInputSettings,
        pointer::{Location, PointerAction, PointerButton, PointerId, PointerInput},
    },
    window::{CursorMoved, PrimaryWindow, Window, WindowRef},
};

use super::{
    ScenariosWindow,
    state::{FilterFocus, GalleryAction, GalleryState},
};
use crate::{input::SyntheticInput, session::SessionRecorder};

const SCENARIOS_POINTER: Uuid = Uuid::from_u128(0x7363_656e_6172_696f_732d_706f_696e_7465);

pub(super) const LINE_PIXELS: f32 = 24.0;

#[must_use]
pub const fn scenarios_pointer() -> PointerId {
    PointerId::Custom(SCENARIOS_POINTER)
}

#[derive(Resource, Debug, Default, Clone, Copy)]
pub(super) struct ScenariosScroll(pub(super) f32);

#[derive(Resource, Debug, Default, Clone, Copy)]
pub(super) struct RealCursor {
    active: bool,
    cursor: Option<Vec2>,
    /// What is put back: a position in logical pixels moves with the scale factor.
    physical: Option<Vec2>,
}

impl RealCursor {
    pub(super) const fn position(&self) -> Option<Vec2> {
        self.cursor
    }
}

#[derive(Resource, Debug, Default, Clone, Copy)]
pub(super) struct PickClicks(pub(super) u32);

pub(super) fn spawn_scenarios_pointer(mut commands: Commands) {
    commands.spawn(scenarios_pointer());
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Keep,
    Drop,
    Take,
}

fn sort_messages<T: Message>(
    messages: &mut Messages<T>,
    window: impl Fn(&T) -> Entity,
    route: impl Fn(Entity) -> Route,
) -> Vec<T> {
    // Rewriting messages gives them new ids so readers see them again: only do
    // it when something is removed, or unwanted messages replay every update.
    let needs_routing = messages
        .get_cursor()
        .read(messages)
        .any(|message| route(window(message)) != Route::Keep);
    if !needs_routing {
        return Vec::new();
    }
    let all: Vec<T> = messages.drain().collect();
    let mut taken = Vec::new();
    for message in all {
        match route(window(&message)) {
            Route::Keep => {
                messages.write(message);
            }
            Route::Drop => {}
            Route::Take => taken.push(message),
        }
    }
    taken
}

const fn shortcut(key: KeyCode) -> Option<GalleryAction> {
    match key {
        KeyCode::Space => Some(GalleryAction::TogglePlay),
        KeyCode::ArrowRight => Some(GalleryAction::StepFrame),
        KeyCode::ArrowDown => Some(GalleryAction::StepStep),
        KeyCode::ArrowLeft => Some(GalleryAction::Restart),
        _ => None,
    }
}

fn press_key(state: &mut GalleryState, key: &KeyboardInput, scenarios: Option<Entity>) {
    if Some(key.window) == scenarios && state.is_filter_focused() {
        type_into_filter(state, key);
    } else if let Some(action) = key_action(key, scenarios, state.is_picking()) {
        state.request(action);
    }
}

fn type_into_filter(state: &mut GalleryState, key: &KeyboardInput) {
    if key.state != ButtonState::Pressed {
        return;
    }
    match key.key_code {
        KeyCode::Escape | KeyCode::Enter | KeyCode::NumpadEnter => {
            state.filter_focus = FilterFocus::Elsewhere;
        }
        KeyCode::Backspace => {
            state.filter.pop();
        }
        _ => {
            if let Some(text) = &key.text {
                state
                    .filter
                    .extend(text.chars().filter(|c| !c.is_control()));
            }
        }
    }
}

fn location(window: Entity, position: Vec2) -> Option<Location> {
    WindowRef::Entity(window)
        .normalize(Some(window))
        .map(|target| Location {
            target: NormalizedRenderTarget::Window(target),
            position,
        })
}

fn key_action(
    key: &KeyboardInput,
    scenarios: Option<Entity>,
    picking: bool,
) -> Option<GalleryAction> {
    if key.state != ButtonState::Pressed || key.repeat {
        return None;
    }
    if key.key_code == KeyCode::Escape {
        // It only ends pick mode, whichever window has it.
        picking.then_some(GalleryAction::TogglePick)
    } else if Some(key.window) == scenarios {
        shortcut(key.key_code)
    } else {
        None
    }
}

/// Counts clicks outside the Scenarios window; pick mode took them from the app.
fn app_clicks(presses: &[MouseButtonInput], scenarios: Option<Entity>) -> u32 {
    let clicks = presses
        .iter()
        .filter(|press| {
            Some(press.window) != scenarios
                && press.button == MouseButton::Left
                && press.state == ButtonState::Pressed
        })
        .count();
    u32::try_from(clicks).unwrap_or(u32::MAX)
}

/// What [`keep_app_focus`] puts back after a click has hidden the focus ring.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub(super) struct FocusRingBeforeClick(bool);

/// A press outside the Scenarios window in the same update still hides the ring.
pub(super) fn save_focus_ring(
    mut saved: ResMut<FocusRingBeforeClick>,
    visible: Option<Res<InputFocusVisible>>,
    mut inputs: MessageReader<PointerInput>,
    scenarios: Query<Entity, With<ScenariosWindow>>,
) {
    let scenarios = scenarios.iter().next();
    // Counted so that every message is consumed.
    let app_presses = inputs
        .read()
        .filter(|input| {
            matches!(input.action, PointerAction::Press(_))
                && !matches!(
                    input.location.target,
                    NormalizedRenderTarget::Window(window) if Some(window.entity()) == scenarios
                )
        })
        .count();
    saved.0 = app_presses == 0 && visible.is_some_and(|visible| visible.0);
}

/// Observes the Scenarios window's root: a click that reaches the app's window clears its focus.
pub(super) fn keep_app_focus(
    mut acquire: On<AcquireFocus>,
    saved: Res<FocusRingBeforeClick>,
    visible: Option<ResMut<InputFocusVisible>>,
) {
    acquire.propagate(false);
    if let Some(mut visible) = visible
        && visible.0 != saved.0
    {
        visible.0 = saved.0;
    }
}

/// Runs before `route_real_input`, which takes the presses.
pub(super) fn blur_filter(
    mut state: ResMut<GalleryState>,
    scenarios: Query<Entity, With<ScenariosWindow>>,
    buttons: Res<Messages<MouseButtonInput>>,
    mut seen: bevy::ecs::system::Local<bevy::ecs::message::MessageCursor<MouseButtonInput>>,
) {
    let scenarios = scenarios.iter().next();
    let pressed = seen
        .read(&buttons)
        .any(|press| Some(press.window) == scenarios && press.state == ButtonState::Pressed);
    if pressed && state.is_filter_focused() {
        state.filter_focus = FilterFocus::Elsewhere;
    }
}

pub(super) fn route_keys(
    mut state: ResMut<GalleryState>,
    primary: Query<Entity, With<PrimaryWindow>>,
    scenarios: Query<Entity, With<ScenariosWindow>>,
    mut keys: ResMut<Messages<KeyboardInput>>,
    recorder: Option<Res<SessionRecorder>>,
) {
    // The session takes the keys of an open name prompt, from either window.
    if recorder.is_some_and(|recorder| recorder.naming_recording().is_some()) {
        return;
    }
    let picking = state.is_picking();
    let scripted = state.input_is_scripted() || picking;
    let primary = primary.iter().next();
    let scenarios = scenarios.iter().next();
    let route = |window: Entity| {
        if Some(window) == scenarios || (picking && Some(window) == primary) {
            Route::Take
        } else if scripted && Some(window) == primary {
            Route::Drop
        } else {
            Route::Keep
        }
    };
    for key in sort_messages(&mut keys, |message| message.window, route) {
        press_key(&mut state, &key, scenarios);
    }
}

pub(super) fn route_real_input(
    state: Res<GalleryState>,
    mut settings: ResMut<PointerInputSettings>,
    mut scroll: ResMut<ScenariosScroll>,
    primary: Query<Entity, With<PrimaryWindow>>,
    scenarios: Query<Entity, With<ScenariosWindow>>,
    mut cursor_moved: ResMut<Messages<CursorMoved>>,
    mut buttons: ResMut<Messages<MouseButtonInput>>,
    mut wheel: ResMut<Messages<MouseWheel>>,
    mut touches: ResMut<Messages<TouchInput>>,
    mut pointer_inputs: MessageWriter<PointerInput>,
    mut pick_clicks: ResMut<PickClicks>,
    mut last_position: bevy::ecs::system::Local<Vec2>,
) {
    let picking = state.is_picking();
    let scripted = state.input_is_scripted() || picking;
    // Bevy's mouse picking reads every window's events, so it is off throughout
    // and the Scenarios window gets a pointer of its own.
    if settings.is_mouse_enabled == scripted {
        settings.is_mouse_enabled = !scripted;
    }
    if settings.is_touch_enabled == scripted {
        settings.is_touch_enabled = !scripted;
    }
    let primary = primary.iter().next();
    let scenarios = scenarios.iter().next();
    let route_mouse = |window: Entity| {
        if !scripted {
            Route::Keep
        } else if Some(window) == primary {
            if picking { Route::Take } else { Route::Drop }
        } else if Some(window) == scenarios {
            Route::Take
        } else {
            Route::Keep
        }
    };
    // The wheel in the Scenarios window is always the gallery's: nothing else
    // scrolls the catalog.
    let route_wheel = |window: Entity| {
        if Some(window) == scenarios {
            Route::Take
        } else {
            route_mouse(window)
        }
    };
    let route_touch = |window: Entity| {
        if scripted && Some(window) == primary {
            Route::Drop
        } else {
            Route::Keep
        }
    };

    drop(sort_messages(
        &mut touches,
        |message| message.window,
        route_touch,
    ));
    let moves = sort_messages(&mut cursor_moved, |message| message.window, route_mouse);
    let presses = sort_messages(&mut buttons, |message| message.window, route_mouse);
    let turns = sort_messages(&mut wheel, |message| message.window, route_wheel);
    let pointer = scenarios_pointer();
    let in_scenarios = |window: Entity| Some(window) == scenarios;
    pick_clicks.0 = pick_clicks
        .0
        .saturating_add(app_clicks(&presses, scenarios));
    for moved in moves.into_iter().filter(|moved| in_scenarios(moved.window)) {
        let Some(at) = location(moved.window, moved.position) else {
            continue;
        };
        let delta = moved.position - *last_position;
        *last_position = moved.position;
        pointer_inputs.write(PointerInput::new(
            pointer,
            at,
            PointerAction::Move { delta },
        ));
    }
    for press in presses
        .into_iter()
        .filter(|press| in_scenarios(press.window))
    {
        let button = match press.button {
            MouseButton::Left => PointerButton::Primary,
            MouseButton::Right => PointerButton::Secondary,
            MouseButton::Middle => PointerButton::Middle,
            MouseButton::Back | MouseButton::Forward | MouseButton::Other(_) => continue,
        };
        let Some(at) = location(press.window, *last_position) else {
            continue;
        };
        let action = match press.state {
            ButtonState::Pressed => PointerAction::Press(button),
            ButtonState::Released => PointerAction::Release(button),
        };
        pointer_inputs.write(PointerInput::new(pointer, at, action));
    }
    for turn in turns.into_iter().filter(|turn| in_scenarios(turn.window)) {
        let pixels = match turn.unit {
            MouseScrollUnit::Line => turn.y * LINE_PIXELS,
            MouseScrollUnit::Pixel => turn.y,
        };
        scroll.0 += pixels;
    }
}

/// Device motion names no window, so all of it goes. Runs before the drain writes its own.
pub(super) fn drop_real_motion(
    state: Res<GalleryState>,
    mut motion: ResMut<Messages<MouseMotion>>,
) {
    if state.input_is_scripted() || state.is_picking() {
        motion.clear();
    }
}

/// Runs before the synthetic input is drained, which moves the cursor too.
pub(super) fn save_real_cursor(
    state: Res<GalleryState>,
    mut real: ResMut<RealCursor>,
    windows: Query<&Window, With<PrimaryWindow>>,
) {
    real.active = state.input_is_scripted() || state.is_picking();
    let window = windows.iter().next();
    real.cursor = window.and_then(Window::cursor_position);
    real.physical = window.and_then(Window::physical_cursor_position);
}

pub(super) fn assert_script_cursor(
    real: Res<RealCursor>,
    state: Res<GalleryState>,
    input: Res<SyntheticInput>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    if !real.active {
        return;
    }
    let shown = if state.input_is_scripted() {
        input.cursor()
    } else {
        None
    };
    for mut window in &mut windows {
        window.set_cursor_position(shown);
    }
}

/// Runs before the window system compares positions, so the pointer is never warped.
pub(super) fn restore_real_cursor(
    mut real: ResMut<RealCursor>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    if !real.active {
        return;
    }
    real.active = false;
    for mut window in &mut windows {
        window.set_physical_cursor_position(real.physical.map(Vec2::as_dvec2));
    }
}

/// Drops the app's own `AppExit::Success`; a closed window or an error still ends the gallery.
pub(super) fn ignore_app_exit(
    state: Res<GalleryState>,
    primary: Query<(), With<PrimaryWindow>>,
    scenarios: Query<(), With<ScenariosWindow>>,
    mut exits: ResMut<Messages<AppExit>>,
) {
    let playing = state.is_running_all() || state.input_is_scripted();
    let window_closed = primary.is_empty() || scenarios.is_empty();
    if state.exiting || !playing || window_closed || exits.is_empty() {
        return;
    }
    if exits.get_cursor().read(&exits).any(AppExit::is_error) {
        return;
    }
    exits.clear();
    if state.is_running_all() {
        info!("ignored the app's `AppExit::Success` during a run-all");
    } else {
        info!("ignored the app's `AppExit::Success`, as the gallery does until Take over");
    }
}

pub(super) fn exit_with_either_window(
    mut primary: bevy::ecs::lifecycle::RemovedComponents<PrimaryWindow>,
    mut scenarios: bevy::ecs::lifecycle::RemovedComponents<ScenariosWindow>,
    state: Res<GalleryState>,
    mut exit: MessageWriter<AppExit>,
) {
    // Both readers are drained so a stale removal cannot fire a later exit.
    let primary_closed = primary.read().next().is_some();
    let scenarios_closed = scenarios.read().next().is_some();
    if primary_closed || scenarios_closed {
        if state.is_running_all() {
            error!("a window closed before every scenario was run");
            exit.write(AppExit::error());
        } else {
            exit.write(AppExit::Success);
        }
    }
}
