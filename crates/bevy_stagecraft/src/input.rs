use alloc::collections::{BTreeMap, VecDeque};

use bevy::{
    app::{App, Last, Plugin, PreUpdate},
    camera::NormalizedRenderTarget,
    ecs::{
        entity::Entity,
        message::{MessageReader, MessageWriter, Messages},
        query::With,
        resource::Resource,
        schedule::{IntoScheduleConfigs, SystemSet},
        system::{Commands, Local, Query, Res, ResMut, SystemParam},
    },
    input::{
        ButtonInput, ButtonState, InputSystems,
        keyboard::{Key, KeyCode, KeyboardInput, NativeKey, NativeKeyCode},
        mouse::{MouseButton, MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel},
        touch::{TouchInput, TouchPhase},
    },
    log::warn,
    math::Vec2,
    picking::{
        PickingSystems,
        events::{Pointer, PointerCancel, PointerState},
        hover::{HoverMap, PointerCaptureMap},
        pointer::{
            Location, PointerAction, PointerButton, PointerId, PointerInput, PointerLocation,
        },
    },
    window::{CursorMoved, PrimaryWindow, Window, WindowRef},
};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SyntheticInputSystems {
    /// Runs before `InputSystems` and the picking input systems.
    Drain,
    /// Lends the mouse pointer the location the cursor was forgotten at, between
    /// `PickingSystems::Backend` and `PickingSystems::Hover`.
    LendForgottenLocation,
    /// Takes that location back, after `PickingSystems::Hover`.
    TakeBackForgottenLocation,
    /// Despawns the pointers of ended and canceled touches, in `Last`.
    DespawnEndedTouchPointers,
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SyntheticEvent {
    MoveCursor(Vec2),
    Button(MouseButton, ButtonState),
    Wheel {
        unit: MouseScrollUnit,
        x: f32,
        y: f32,
    },
    Key(KeyCode, ButtonState),
    /// Shift is a separate [`SyntheticEvent::Key`] around it; see [`keystroke`].
    Character {
        key: KeyCode,
        character: char,
        state: ButtonState,
    },
    /// Never moves the mouse.
    Touch {
        finger: u64,
        phase: TouchPhase,
        position: Vec2,
    },
}

/// Writes what `bevy_winit` would, so the app sees what real devices produce.
#[derive(Resource, Debug, Default)]
pub struct SyntheticInput {
    /// `None` forgets the cursor, after the events queued before it.
    queue: VecDeque<Option<SyntheticEvent>>,
    target: Option<NormalizedRenderTarget>,
    cursor: Option<Vec2>,
    /// A release queued before the forget must not be held.
    forgot_this_update: bool,
    /// Ahead of `ButtonInput` only while an event for the key is queued.
    shift_left_held: bool,
}

impl SyntheticInput {
    pub fn push(&mut self, event: SyntheticEvent) {
        if let SyntheticEvent::Key(KeyCode::ShiftLeft, state) = event {
            self.shift_left_held = state.is_pressed();
        }
        self.queue.push_back(Some(event));
    }

    pub fn move_cursor(&mut self, position: Vec2) {
        self.push(SyntheticEvent::MoveCursor(position));
    }

    pub fn press_button(&mut self, button: MouseButton) {
        self.push(SyntheticEvent::Button(button, ButtonState::Pressed));
    }

    pub fn release_button(&mut self, button: MouseButton) {
        self.push(SyntheticEvent::Button(button, ButtonState::Released));
    }

    /// Same frame, because Bevy needs that to see a click.
    pub fn click(&mut self, button: MouseButton) {
        self.press_button(button);
        self.release_button(button);
    }

    pub fn touch_down(&mut self, finger: u64, position: Vec2) {
        self.touch(finger, TouchPhase::Started, position);
    }

    pub fn touch_move(&mut self, finger: u64, position: Vec2) {
        self.touch(finger, TouchPhase::Moved, position);
    }

    pub fn touch_up(&mut self, finger: u64, position: Vec2) {
        self.touch(finger, TouchPhase::Ended, position);
    }

    /// Does not send `Pointer<Cancel>`: on Bevy 0.20 a device's canceled touch
    /// reaches widgets as `Pointer<Out>` only, and a scenario must fail where a
    /// device would.
    pub fn touch_cancel(&mut self, finger: u64, position: Vec2) {
        self.touch(finger, TouchPhase::Canceled, position);
    }

    fn touch(&mut self, finger: u64, phase: TouchPhase, position: Vec2) {
        self.push(SyntheticEvent::Touch {
            finger,
            phase,
            position,
        });
    }

    pub fn scroll(&mut self, unit: MouseScrollUnit, x: f32, y: f32) {
        self.push(SyntheticEvent::Wheel { unit, x, y });
    }

    pub fn press_key(&mut self, key: KeyCode) {
        self.push(SyntheticEvent::Key(key, ButtonState::Pressed));
    }

    pub fn release_key(&mut self, key: KeyCode) {
        self.push(SyntheticEvent::Key(key, ButtonState::Released));
    }

    /// Bevy sees it as just pressed and just released at once; to observe the key
    /// held, press and release in different frames.
    pub fn tap_key(&mut self, key: KeyCode) {
        self.press_key(key);
        self.release_key(key);
    }

    /// Leaves a Shift that is already held down.
    pub fn type_character(&mut self, character: char) {
        for event in character_events(character, self.shift_left_held) {
            self.push(event);
        }
    }

    pub(crate) fn queues_key(&self, key: KeyCode) -> bool {
        self.queue
            .iter()
            .any(|queued| matches!(queued, Some(SyntheticEvent::Key(queued, _)) if *queued == key))
    }

    pub(crate) const fn holds_shift_left(&self) -> bool {
        self.shift_left_held
    }

    pub fn set_target(&mut self, target: Option<NormalizedRenderTarget>) {
        self.target = target;
    }

    #[must_use]
    pub fn cursor(&self) -> Option<Vec2> {
        if self.queue.contains(&None) {
            None
        } else {
            self.cursor
        }
    }

    /// What [`Self::cursor`] will be once the queued events are sent.
    #[cfg(feature = "gallery")]
    pub(crate) fn queued_cursor(&self) -> Option<Vec2> {
        if self.queue.contains(&None) {
            return None;
        }
        let moved = self.queue.iter().rev().find_map(|queued| match queued {
            Some(SyntheticEvent::MoveCursor(position)) => Some(*position),
            _ => None,
        });
        moved.or(self.cursor)
    }

    /// The next update clears the window's cursor position and takes the mouse
    /// pointer off whatever it was over. With events already queued, that update
    /// sends them at the old position and only the one after does this, then
    /// sends what was queued after the call. A button released later, with no
    /// move in between, sends `PointerCancel` to what it pressed, unless that was
    /// dragged or is under the pointer again. One queued before the pointer is off
    /// it waits for that, as does what follows.
    pub fn forget_cursor(&mut self) {
        self.queue.push_back(None);
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.queue.iter().all(Option::is_none)
    }

    fn next_event(&mut self) -> Option<SyntheticEvent> {
        while let Some(queued) = self.queue.pop_front() {
            if queued.is_some() {
                return queued;
            }
            self.cursor = None;
            self.forgot_this_update = true;
        }
        None
    }

    fn discard(&mut self, why: &str) {
        warn!("synthetic input dropped: {why}");
        while self.next_event().is_some() {}
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SyntheticInputPlugin;

impl Plugin for SyntheticInputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SyntheticInput>()
            .init_resource::<ForgottenLocation>()
            .add_systems(
                PreUpdate,
                (forget_mouse_pointer, drain_synthetic_input)
                    .chain()
                    .in_set(SyntheticInputSystems::Drain)
                    .before(InputSystems)
                    .before(PickingSystems::ProcessInput),
            )
            .add_systems(
                PreUpdate,
                (
                    lend_forgotten_location
                        .in_set(SyntheticInputSystems::LendForgottenLocation)
                        .after(PickingSystems::Backend)
                        .before(PickingSystems::Hover),
                    take_back_forgotten_location
                        .in_set(SyntheticInputSystems::TakeBackForgottenLocation)
                        .after(PickingSystems::Hover),
                ),
            )
            .add_systems(
                Last,
                (
                    forget_released_shift,
                    despawn_ended_touch_pointers
                        .in_set(SyntheticInputSystems::DespawnEndedTouchPointers),
                ),
            );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keystroke {
    /// [`KeyCode::Unidentified`] for a character no key of the US layout types.
    pub key: KeyCode,
    pub shift: bool,
}

const LETTER_KEYS: [KeyCode; 26] = [
    KeyCode::KeyA,
    KeyCode::KeyB,
    KeyCode::KeyC,
    KeyCode::KeyD,
    KeyCode::KeyE,
    KeyCode::KeyF,
    KeyCode::KeyG,
    KeyCode::KeyH,
    KeyCode::KeyI,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::KeyM,
    KeyCode::KeyN,
    KeyCode::KeyO,
    KeyCode::KeyP,
    KeyCode::KeyQ,
    KeyCode::KeyR,
    KeyCode::KeyS,
    KeyCode::KeyT,
    KeyCode::KeyU,
    KeyCode::KeyV,
    KeyCode::KeyW,
    KeyCode::KeyX,
    KeyCode::KeyY,
    KeyCode::KeyZ,
];

const DIGIT_KEYS: [KeyCode; 10] = [
    KeyCode::Digit0,
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
];

const SHIFTED_DIGITS: [char; 10] = [')', '!', '@', '#', '$', '%', '^', '&', '*', '('];

/// Assumes the US layout on every machine so scenarios play the same everywhere.
#[must_use]
pub fn keystroke(character: char) -> Keystroke {
    let plain = |key| Keystroke { key, shift: false };
    let shifted = |key| Keystroke { key, shift: true };
    let letter = |lower: char| {
        let index = ('a'..='z').position(|candidate| candidate == lower)?;
        LETTER_KEYS.get(index).copied()
    };
    let digit = |digit: char| {
        let index = usize::try_from(digit.to_digit(10)?).ok()?;
        DIGIT_KEYS.get(index).copied()
    };
    let symbol = match character {
        ' ' => Some(plain(KeyCode::Space)),
        '-' => Some(plain(KeyCode::Minus)),
        '_' => Some(shifted(KeyCode::Minus)),
        '=' => Some(plain(KeyCode::Equal)),
        '+' => Some(shifted(KeyCode::Equal)),
        '[' => Some(plain(KeyCode::BracketLeft)),
        '{' => Some(shifted(KeyCode::BracketLeft)),
        ']' => Some(plain(KeyCode::BracketRight)),
        '}' => Some(shifted(KeyCode::BracketRight)),
        '\\' => Some(plain(KeyCode::Backslash)),
        '|' => Some(shifted(KeyCode::Backslash)),
        ';' => Some(plain(KeyCode::Semicolon)),
        ':' => Some(shifted(KeyCode::Semicolon)),
        '\'' => Some(plain(KeyCode::Quote)),
        '"' => Some(shifted(KeyCode::Quote)),
        '`' => Some(plain(KeyCode::Backquote)),
        '~' => Some(shifted(KeyCode::Backquote)),
        ',' => Some(plain(KeyCode::Comma)),
        '<' => Some(shifted(KeyCode::Comma)),
        '.' => Some(plain(KeyCode::Period)),
        '>' => Some(shifted(KeyCode::Period)),
        '/' => Some(plain(KeyCode::Slash)),
        '?' => Some(shifted(KeyCode::Slash)),
        _ => None,
    };
    if let Some(symbol) = symbol {
        return symbol;
    }
    if character.is_ascii_lowercase()
        && let Some(key) = letter(character)
    {
        return plain(key);
    }
    if character.is_ascii_uppercase()
        && let Some(key) = letter(character.to_ascii_lowercase())
    {
        return shifted(key);
    }
    if let Some(key) = digit(character) {
        return plain(key);
    }
    if let Some(index) = SHIFTED_DIGITS
        .iter()
        .position(|shifted| *shifted == character)
        && let Some(key) = DIGIT_KEYS.get(index).copied()
    {
        return shifted(key);
    }
    plain(KeyCode::Unidentified(NativeKeyCode::Unidentified))
}

pub(crate) fn character_events(character: char, shift_held: bool) -> Vec<SyntheticEvent> {
    let Keystroke { key, shift } = keystroke(character);
    let shift = shift && !shift_held;
    let character_event = |state| SyntheticEvent::Character {
        key,
        character,
        state,
    };
    let mut events = Vec::new();
    if shift {
        events.push(SyntheticEvent::Key(
            KeyCode::ShiftLeft,
            ButtonState::Pressed,
        ));
    }
    events.push(character_event(ButtonState::Pressed));
    events.push(character_event(ButtonState::Released));
    if shift {
        events.push(SyntheticEvent::Key(
            KeyCode::ShiftLeft,
            ButtonState::Released,
        ));
    }
    events
}

/// Text widgets match on it; `None` for keys that make a character.
const fn control_logical_key(key: KeyCode) -> Option<Key> {
    match key {
        KeyCode::ShiftLeft | KeyCode::ShiftRight => Some(Key::Shift),
        KeyCode::ControlLeft | KeyCode::ControlRight => Some(Key::Control),
        KeyCode::AltLeft | KeyCode::AltRight => Some(Key::Alt),
        KeyCode::SuperLeft | KeyCode::SuperRight => Some(Key::Super),
        KeyCode::Backspace | KeyCode::NumpadBackspace => Some(Key::Backspace),
        KeyCode::Delete => Some(Key::Delete),
        KeyCode::Enter | KeyCode::NumpadEnter => Some(Key::Enter),
        KeyCode::Tab => Some(Key::Tab),
        KeyCode::Space => Some(Key::Space),
        KeyCode::Escape => Some(Key::Escape),
        KeyCode::ArrowLeft => Some(Key::ArrowLeft),
        KeyCode::ArrowRight => Some(Key::ArrowRight),
        KeyCode::ArrowUp => Some(Key::ArrowUp),
        KeyCode::ArrowDown => Some(Key::ArrowDown),
        KeyCode::Home => Some(Key::Home),
        KeyCode::End => Some(Key::End),
        KeyCode::PageUp => Some(Key::PageUp),
        KeyCode::PageDown => Some(Key::PageDown),
        _ => None,
    }
}

/// Where the names differ, as `Sleep` and `Standby` do, this follows winit.
const fn other_named_key(key: KeyCode) -> Option<Key> {
    match key {
        KeyCode::F1 => Some(Key::F1),
        KeyCode::F2 => Some(Key::F2),
        KeyCode::F3 => Some(Key::F3),
        KeyCode::F4 => Some(Key::F4),
        KeyCode::F5 => Some(Key::F5),
        KeyCode::F6 => Some(Key::F6),
        KeyCode::F7 => Some(Key::F7),
        KeyCode::F8 => Some(Key::F8),
        KeyCode::F9 => Some(Key::F9),
        KeyCode::F10 => Some(Key::F10),
        KeyCode::F11 => Some(Key::F11),
        KeyCode::F12 => Some(Key::F12),
        KeyCode::F13 => Some(Key::F13),
        KeyCode::F14 => Some(Key::F14),
        KeyCode::F15 => Some(Key::F15),
        KeyCode::F16 => Some(Key::F16),
        KeyCode::F17 => Some(Key::F17),
        KeyCode::F18 => Some(Key::F18),
        KeyCode::F19 => Some(Key::F19),
        KeyCode::F20 => Some(Key::F20),
        KeyCode::F21 => Some(Key::F21),
        KeyCode::F22 => Some(Key::F22),
        KeyCode::F23 => Some(Key::F23),
        KeyCode::F24 => Some(Key::F24),
        KeyCode::F25 => Some(Key::F25),
        KeyCode::F26 => Some(Key::F26),
        KeyCode::F27 => Some(Key::F27),
        KeyCode::F28 => Some(Key::F28),
        KeyCode::F29 => Some(Key::F29),
        KeyCode::F30 => Some(Key::F30),
        KeyCode::F31 => Some(Key::F31),
        KeyCode::F32 => Some(Key::F32),
        KeyCode::F33 => Some(Key::F33),
        KeyCode::F34 => Some(Key::F34),
        KeyCode::F35 => Some(Key::F35),
        KeyCode::Insert => Some(Key::Insert),
        KeyCode::CapsLock => Some(Key::CapsLock),
        KeyCode::NumLock => Some(Key::NumLock),
        KeyCode::ScrollLock => Some(Key::ScrollLock),
        KeyCode::PrintScreen => Some(Key::PrintScreen),
        KeyCode::Pause => Some(Key::Pause),
        KeyCode::ContextMenu => Some(Key::ContextMenu),
        KeyCode::Help => Some(Key::Help),
        KeyCode::Fn => Some(Key::Fn),
        KeyCode::FnLock => Some(Key::FnLock),
        KeyCode::Meta => Some(Key::Meta),
        KeyCode::Hyper => Some(Key::Hyper),
        KeyCode::Again => Some(Key::Again),
        KeyCode::Copy => Some(Key::Copy),
        KeyCode::Cut => Some(Key::Cut),
        KeyCode::Find => Some(Key::Find),
        KeyCode::Open => Some(Key::Open),
        KeyCode::Paste => Some(Key::Paste),
        KeyCode::Props => Some(Key::Props),
        KeyCode::Select => Some(Key::Select),
        KeyCode::Undo => Some(Key::Undo),
        KeyCode::Convert => Some(Key::Convert),
        KeyCode::NonConvert => Some(Key::NonConvert),
        KeyCode::KanaMode => Some(Key::KanaMode),
        KeyCode::Hiragana => Some(Key::Hiragana),
        KeyCode::Katakana => Some(Key::Katakana),
        KeyCode::NumpadClear | KeyCode::NumpadClearEntry => Some(Key::Clear),
        KeyCode::BrowserBack => Some(Key::BrowserBack),
        KeyCode::BrowserFavorites => Some(Key::BrowserFavorites),
        KeyCode::BrowserForward => Some(Key::BrowserForward),
        KeyCode::BrowserHome => Some(Key::BrowserHome),
        KeyCode::BrowserRefresh => Some(Key::BrowserRefresh),
        KeyCode::BrowserSearch => Some(Key::BrowserSearch),
        KeyCode::BrowserStop => Some(Key::BrowserStop),
        KeyCode::Eject => Some(Key::Eject),
        KeyCode::Power => Some(Key::Power),
        KeyCode::WakeUp => Some(Key::WakeUp),
        KeyCode::Sleep => Some(Key::Standby),
        KeyCode::LaunchMail => Some(Key::LaunchMail),
        KeyCode::LaunchApp1 => Some(Key::LaunchApplication1),
        KeyCode::LaunchApp2 => Some(Key::LaunchApplication2),
        KeyCode::MediaSelect => Some(Key::LaunchMediaPlayer),
        KeyCode::MediaPlayPause => Some(Key::MediaPlayPause),
        KeyCode::MediaStop => Some(Key::MediaStop),
        KeyCode::MediaTrackNext => Some(Key::MediaTrackNext),
        KeyCode::MediaTrackPrevious => Some(Key::MediaTrackPrevious),
        KeyCode::AudioVolumeDown => Some(Key::AudioVolumeDown),
        KeyCode::AudioVolumeMute => Some(Key::AudioVolumeMute),
        KeyCode::AudioVolumeUp => Some(Key::AudioVolumeUp),
        _ => None,
    }
}

const fn pointer_button(button: MouseButton) -> Option<PointerButton> {
    match button {
        MouseButton::Left => Some(PointerButton::Primary),
        MouseButton::Right => Some(PointerButton::Secondary),
        MouseButton::Middle => Some(PointerButton::Middle),
        MouseButton::Back | MouseButton::Forward | MouseButton::Other(_) => None,
    }
}

const fn button_action(button: PointerButton, state: ButtonState) -> PointerAction {
    match state {
        ButtonState::Pressed => PointerAction::Press(button),
        ButtonState::Released => PointerAction::Release(button),
    }
}

const fn touch_input(finger: u64, phase: TouchPhase, position: Vec2, window: Entity) -> TouchInput {
    TouchInput {
        phase,
        position,
        window,
        force: None,
        id: finger,
    }
}

/// The inverse of [`keystroke`], so both assume the same layout.
fn character_logical_key(key: KeyCode, shift: bool) -> Option<Key> {
    let stroke = Keystroke { key, shift };
    (' '..='~')
        .find(|character| keystroke(*character) == stroke)
        .map(|character| Key::Character(character.to_string().into()))
}

/// As with Num Lock on. Shift is ignored: what it does on a numpad differs by system.
const fn numpad_character(key: KeyCode) -> Option<&'static str> {
    match key {
        KeyCode::Numpad0 => Some("0"),
        KeyCode::Numpad1 => Some("1"),
        KeyCode::Numpad2 => Some("2"),
        KeyCode::Numpad3 => Some("3"),
        KeyCode::Numpad4 => Some("4"),
        KeyCode::Numpad5 => Some("5"),
        KeyCode::Numpad6 => Some("6"),
        KeyCode::Numpad7 => Some("7"),
        KeyCode::Numpad8 => Some("8"),
        KeyCode::Numpad9 => Some("9"),
        KeyCode::NumpadAdd => Some("+"),
        KeyCode::NumpadSubtract => Some("-"),
        KeyCode::NumpadMultiply | KeyCode::NumpadStar => Some("*"),
        KeyCode::NumpadDivide => Some("/"),
        KeyCode::NumpadDecimal => Some("."),
        KeyCode::NumpadComma => Some(","),
        KeyCode::NumpadEqual => Some("="),
        KeyCode::NumpadHash => Some("#"),
        KeyCode::NumpadParenLeft => Some("("),
        KeyCode::NumpadParenRight => Some(")"),
        _ => None,
    }
}

fn key_input(key_code: KeyCode, shift: bool, state: ButtonState, window: Entity) -> KeyboardInput {
    KeyboardInput {
        key_code,
        logical_key: control_logical_key(key_code)
            .or_else(|| other_named_key(key_code))
            .or_else(|| numpad_character(key_code).map(|text| Key::Character(text.into())))
            .or_else(|| character_logical_key(key_code, shift))
            .unwrap_or(Key::Unidentified(NativeKey::Unidentified)),
        state,
        text: None,
        repeat: false,
        window,
    }
}

/// `InputSystems` has not seen this frame's keys yet, so Shift is followed through them.
struct ShiftKeys([(KeyCode, bool); 2]);

impl ShiftKeys {
    fn new(held: Option<&ButtonInput<KeyCode>>) -> Self {
        Self(
            [KeyCode::ShiftLeft, KeyCode::ShiftRight]
                .map(|key| (key, held.is_some_and(|held| held.pressed(key)))),
        )
    }

    fn key_input(&mut self, key: KeyCode, state: ButtonState, window: Entity) -> KeyboardInput {
        for (shift, down) in &mut self.0 {
            if *shift == key {
                *down = state.is_pressed();
            }
        }
        let shifted = self.0.iter().any(|(_, down)| *down);
        key_input(key, shifted, state, window)
    }
}

/// Spawn a finger's pointer on `Started`: Bevy's touch picking reads window
/// events a headless app never has.
fn touch_pointer_input(
    commands: &mut Commands,
    positions: &mut BTreeMap<u64, Vec2>,
    finger: u64,
    phase: TouchPhase,
    at: Location,
) -> PointerInput {
    let position = at.position;
    let pointer = PointerId::Touch(finger);
    let action = match phase {
        TouchPhase::Started => {
            commands.spawn((pointer, PointerLocation::new(at.clone())));
            PointerAction::Press(PointerButton::Primary)
        }
        TouchPhase::Moved => PointerAction::Move {
            delta: position - positions.get(&finger).copied().unwrap_or(position),
        },
        TouchPhase::Ended => PointerAction::Release(PointerButton::Primary),
        TouchPhase::Canceled => PointerAction::Cancel,
    };
    match phase {
        TouchPhase::Started | TouchPhase::Moved => {
            positions.insert(finger, position);
        }
        TouchPhase::Ended | TouchPhase::Canceled => {
            positions.remove(&finger);
        }
    }
    PointerInput::new(pointer, at, action)
}

/// Bevy sends no `Pointer<Out>` for a pointer without a location, so `Hover` gets
/// it back after the backends, which must not hit it, have run.
#[derive(Resource, Default)]
struct ForgottenLocation(Option<Location>);

fn forget_mouse_pointer(
    mut input: ResMut<SyntheticInput>,
    mut forgotten: ResMut<ForgottenLocation>,
    captures: Option<ResMut<PointerCaptureMap>>,
    mut pointers: Query<(&PointerId, &mut PointerLocation)>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    input.forgot_this_update = false;
    // Events queued before the forget need the pointer where it is, unless they are to be dropped.
    let dropped_with_forget = windows.is_empty() && input.queue.contains(&None);
    if !matches!(input.queue.front(), Some(None)) && !dropped_with_forget {
        return;
    }
    if let Some(mut captures) = captures {
        captures.release(PointerId::Mouse);
    }
    for mut window in &mut windows {
        window.set_cursor_position(None);
    }
    for (id, mut pointer) in &mut pointers {
        if *id == PointerId::Mouse {
            forgotten.0 = pointer.location.take();
        }
    }
}

fn lend_forgotten_location(
    mut forgotten: ResMut<ForgottenLocation>,
    mut pointers: Query<(&PointerId, &mut PointerLocation)>,
) {
    if forgotten.0.is_none() {
        return;
    }
    for (id, mut pointer) in &mut pointers {
        if *id != PointerId::Mouse {
            continue;
        }
        // A move queued after forgetting has already placed the pointer.
        if pointer.location.is_some() {
            forgotten.0 = None;
        } else {
            pointer.location.clone_from(&forgotten.0);
        }
    }
}

fn take_back_forgotten_location(
    mut forgotten: ResMut<ForgottenLocation>,
    mut pointers: Query<(&PointerId, &mut PointerLocation)>,
) {
    if forgotten.0.take().is_none() {
        return;
    }
    for (id, mut pointer) in &mut pointers {
        if *id == PointerId::Mouse {
            pointer.location = None;
        }
    }
}

/// Bevy releases keys on its own, for example when the window loses focus.
fn forget_released_shift(
    mut input: ResMut<SyntheticInput>,
    held: Option<Res<ButtonInput<KeyCode>>>,
) {
    if input.shift_left_held
        && held.is_some_and(|held| !held.pressed(KeyCode::ShiftLeft))
        && !input.queues_key(KeyCode::ShiftLeft)
    {
        input.shift_left_held = false;
    }
}

/// Picking releases only what the pointer is over, so a press it left without a
/// drag would never end.
#[derive(SystemParam)]
struct LeftPresses<'w> {
    state: Option<Res<'w, PointerState>>,
    hovered: Option<Res<'w, HoverMap>>,
    cancels: Option<ResMut<'w, Messages<PointerCancel>>>,
    forgotten: Res<'w, ForgottenLocation>,
}

impl LeftPresses<'_> {
    /// Bevy releases onto last frame's hover, which still has what is being left.
    fn next_due(&self, input: &mut SyntheticInput) -> Option<SyntheticEvent> {
        let event = input.next_event()?;
        if let SyntheticEvent::Button(button, ButtonState::Released) = event
            && pointer_button(button).is_some()
            && input.forgot_this_update
            && input.cursor.is_none()
            && self.forgotten.0.is_some()
            && self
                .hovered
                .as_ref()
                .and_then(|hovered| hovered.get(&PointerId::Mouse))
                .is_some_and(|hovered| !hovered.is_empty())
        {
            input.queue.push_front(Some(event));
            // The next update must see the release as behind a forget too.
            input.queue.push_front(None);
            return None;
        }
        Some(event)
    }

    fn cancel_on_release(
        &mut self,
        sent: &PointerInput,
        cursor: Option<Vec2>,
        commands: &mut Commands,
    ) {
        let PointerAction::Release(button) = sent.action else {
            return;
        };
        if cursor.is_some() {
            return;
        }
        let (Some(state), Some(cancels)) = (&self.state, &mut self.cancels) else {
            return;
        };
        let Some(state) = state.get(PointerId::Mouse, button) else {
            return;
        };
        let hovered = self
            .hovered
            .as_ref()
            .and_then(|hovered| hovered.get(&PointerId::Mouse));
        for (&entity, (_, _, hit)) in &state.pressing {
            if state.dragging.contains_key(&entity)
                || hovered.is_some_and(|hovered| hovered.contains_key(&entity))
            {
                continue;
            }
            let cancel = PointerCancel {
                entity,
                pointer: Pointer::new(PointerId::Mouse, sent.location.clone()),
                hit: hit.clone(),
            };
            commands.trigger(cancel.clone());
            cancels.write(cancel);
        }
    }
}

fn window_target(window: Entity) -> Option<NormalizedRenderTarget> {
    WindowRef::Entity(window)
        .normalize(Some(window))
        .map(NormalizedRenderTarget::Window)
}

#[derive(SystemParam)]
struct CursorWriters<'w> {
    moved: MessageWriter<'w, CursorMoved>,
    motion: MessageWriter<'w, MouseMotion>,
}

impl CursorWriters<'_> {
    fn write(&mut self, entity: Entity, window: &mut Window, position: Vec2, delta: Vec2) {
        window.set_cursor_position(Some(position));
        self.moved.write(CursorMoved {
            window: entity,
            position,
            delta: Some(delta),
        });
        self.motion.write(MouseMotion { delta });
    }
}

fn drain_synthetic_input(
    mut input: ResMut<SyntheticInput>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    mut cursor_writers: CursorWriters,
    mut mouse_buttons: MessageWriter<MouseButtonInput>,
    mut wheel: MessageWriter<MouseWheel>,
    mut keys: MessageWriter<KeyboardInput>,
    mut touches: MessageWriter<TouchInput>,
    mut pointer_inputs: MessageWriter<PointerInput>,
    mut commands: Commands,
    mut touch_positions: Local<BTreeMap<u64, Vec2>>,
    held: Option<Res<ButtonInput<KeyCode>>>,
    mut left_presses: LeftPresses,
) {
    if input.queue.is_empty() {
        return;
    }
    let Some((window_entity, mut window)) = windows.iter_mut().next() else {
        input.discard("there is no primary window");
        return;
    };
    let target = input
        .target
        .clone()
        .or_else(|| window_target(window_entity));
    let Some(target) = target else {
        input.discard("the primary window has no render target");
        return;
    };

    let mut shifts = ShiftKeys::new(held.as_deref());
    while let Some(event) = left_presses.next_due(&mut input) {
        let location = |position: Vec2| Location {
            target: target.clone(),
            position,
        };
        match event {
            SyntheticEvent::MoveCursor(position) => {
                let delta = position - input.cursor.unwrap_or_default();
                input.cursor = Some(position);
                cursor_writers.write(window_entity, &mut window, position, delta);
                pointer_inputs.write(PointerInput::new(
                    PointerId::Mouse,
                    location(position),
                    PointerAction::Move { delta },
                ));
            }
            SyntheticEvent::Button(button, state) => {
                mouse_buttons.write(MouseButtonInput {
                    button,
                    state,
                    window: window_entity,
                });
                if let Some(pointer_button) = pointer_button(button) {
                    let sent = PointerInput::new(
                        PointerId::Mouse,
                        location(input.cursor.unwrap_or_default()),
                        button_action(pointer_button, state),
                    );
                    left_presses.cancel_on_release(&sent, input.cursor, &mut commands);
                    pointer_inputs.write(sent);
                }
            }
            SyntheticEvent::Wheel { unit, x, y } => {
                wheel.write(MouseWheel {
                    unit,
                    x,
                    y,
                    window: window_entity,
                    phase: TouchPhase::Moved,
                });
                pointer_inputs.write(PointerInput::new(
                    PointerId::Mouse,
                    location(input.cursor.unwrap_or_default()),
                    PointerAction::Scroll {
                        unit,
                        x,
                        y,
                        phase: TouchPhase::Moved,
                    },
                ));
            }
            SyntheticEvent::Key(key_code, state) => {
                keys.write(shifts.key_input(key_code, state, window_entity));
            }
            SyntheticEvent::Character {
                key,
                character,
                state,
            } => {
                keys.write(character_input(key, character, state, window_entity));
            }
            SyntheticEvent::Touch {
                finger,
                phase,
                position,
            } => {
                touches.write(touch_input(finger, phase, position, window_entity));
                pointer_inputs.write(touch_pointer_input(
                    &mut commands,
                    &mut touch_positions,
                    finger,
                    phase,
                    location(position),
                ));
            }
        }
        // The next update forgets, after picking has seen what was just sent.
        if matches!(input.queue.front(), Some(None)) {
            break;
        }
    }
}

/// Text goes with a press only, as a real keyboard reports it.
fn character_input(
    key_code: KeyCode,
    character: char,
    state: ButtonState,
    window: Entity,
) -> KeyboardInput {
    let text = character.to_string();
    let logical_key = if character == ' ' {
        Key::Space
    } else {
        Key::Character(text.clone().into())
    };
    KeyboardInput {
        key_code,
        logical_key,
        state,
        text: (state == ButtonState::Pressed).then(|| text.into()),
        repeat: false,
        window,
    }
}

/// Run after the picking systems have seen the pointer's last message.
fn despawn_ended_touch_pointers(
    mut touches: MessageReader<TouchInput>,
    pointers: Query<(Entity, &PointerId)>,
    mut commands: Commands,
) {
    for touch in touches.read() {
        if !matches!(touch.phase, TouchPhase::Ended | TouchPhase::Canceled) {
            continue;
        }
        for (entity, id) in &pointers {
            if id.get_touch_id() == Some(touch.id) {
                commands.entity(entity).try_despawn();
            }
        }
    }
}
