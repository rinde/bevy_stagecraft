# Kinds of input

What the scripted mouse, keyboard and touch steps send. How a step waits for its
target is in [scenarios.md](scenarios.md#waiting-for-a-target-to-be-actionable).

## Positions

Scripted positions (`Screen(..)`, `MoveBurst`) are logical pixels of the
window, whatever Bevy's `UiScale` and the camera's viewport are. A widget under
either is found where it is drawn, and one whose middle lies outside its
camera's viewport is not actionable.

## Mouse motion

Each scripted pointer move (`MoveTo`, `Glide`, `Drag`, a `Type` with `into`, a `Fill`
and every position of a `MoveBurst`) also writes one `MouseMotion` with the
delta of its `CursorMoved`, so an app that reads `AccumulatedMouseMotion`, say
to orbit a camera while a button is held, sees the pointer move. The delta is in
logical pixels, and the first move of a run counts from the window's top left
corner. Touch steps write none. While a script or pick mode has the mouse, the
gallery drops the real device's motion.

## Scrolling a widget into view

`MoveTo` and `Click` never scroll: a widget whose middle is clipped away is not
actionable, as a person would have to scroll to it too.
`Step::scroll_into_view(Target::text("Row 40"))` (`ScrollIntoView(Text("Row 40"))`
in a file) triggers Bevy's `ScrollIntoView` event for it, and for each
`ScrollArea` around it from the inside out, then waits until its middle is
visible. A widget that already is stays where it is. It needs a target that
names a widget, not a position. `Timeout(..)` and `Force(..)` wrap it; forced,
it asks once and waits for nothing, also for a widget that already shows.

Only Bevy's `ScrollArea` answers the event. A step that cannot bring the widget
into view fails, saying whether there is no `ScrollArea` around it or the ones
there cannot show it. An inner area much taller than the one around it may not
come to show the widget; `Wheel` scrolls it by a distance instead.

```ron
steps: [
    ScrollIntoView(Text("Row 40")),
    MoveTo(Text("Row 40")),
    Click(Left),
],
```

It only adds a form to format version 3, so every older file still loads.

## Resizing and rescaling the window

`Step::resize(400, 600)` (`Resize(width: 400, height: 600)`) gives the primary
window a new size in logical pixels, and `Step::rescale(2.0)` (`Rescale(2.0)`)
a new scale factor, keeping the logical size, as a move to another display
does. Each takes one frame and sends the app `WindowResized` and
`WindowScaleFactorChanged` as a platform would. A rescale changes the physical
size, so it sends both. The script's pointer keeps its logical position, and in
the gallery the real pointer is not moved.

```ron
steps: [
    Resize(width: 400, height: 600),
    Rescale(2.0),
    Click(Left),
],
```

The values follow the rules of `window_size` and `scale_factor`: a width and
height above zero, and a finite scale factor above zero, or the script does not
load. A `Screen(..)` position after a resize is in the new window.

It works headless and in the gallery. In a real window the platform also
reports the change, so the app may get a message twice, and a window manager
may refuse the size. The [recorder](recording.md) takes each picture at the
window's size.

## Double clicks and press times

`Step::double_click()` (`DoubleClick(Left)` in a file) clicks twice where the
pointer is, a frame apart, so the app gets a `PointerClick` with `count` 1 and
then 2. As for a person, a click shortly before it counts too, so the counts
then carry on from that one. `Step::long_press(target, frames)`
(`LongPress(target: Text("Row 3"), frames: 40)`) is the long form of
`TouchTap`: finger 0 goes down on the target, stays `frames` frames and lifts,
so `PointerClick::duration` is that long. It takes one frame more than
`frames`. Both wait for their target as `Click` and `TouchTap` do, and
`Timeout(..)` and `Force(..)` wrap them. The session recorder writes separate
clicks and touch steps, which replay the same.

```ron
steps: [
    MoveTo(Text("Row 3")),
    DoubleClick(Left),
    LongPress(target: Text("Row 3"), frames: 40),
],
```

Click counts and press times follow the script, not the machine, in all three runners. At
Bevy's 500 ms `multi_click_interval`, a press up to 30 frames after the last
click makes a double click, and `PointerClick::duration` counts 1/60 s per
frame, less about 8 ms. A gap of exactly 30 frames can still come out as two
clicks if a busy machine stalls for more than those 8 ms, so leave a frame or
more to spare in a scenario that depends on it. In the gallery a paused script
ages nothing, and while you have taken over, while recording and between runs
they follow real time. How is in [determinism.md](../determinism.md#click-times).

## Typing text

`Step::type_text("Alpha")` (`Type(text: "Alpha")` in a file) types into
whatever has keyboard focus, like Playwright's `pressSequentially`, so a Bevy
text field (`TextInput`) ends up holding exactly that text.
`Step::type_into("Alpha", Target::text("Name"))`
(`Type(text: "Alpha", into: Text("Name"))`) first moves
to the target and clicks it, which focuses a text field (Bevy focuses a
clicked field only if it has a `TabIndex`). How a character becomes key events
is on `Step::Type` in [`scenario.rs`](../../crates/bevy_stagecraft/src/scenario.rs).

```ron
steps: [
    Type(text: "Alpha", into: Text("Name")),   // click the field, then type
    Type(text: "Smith"),                       // type into the focused widget
    Tap(key: Enter, modifiers: []),            // keys that are not text stay taps
],
```

The file syntax is the struct form `Type(text: "..")`; a bare `Type("..")` is
not read. Enter, Tab and Backspace are not text: use `Tap`. Typing with no
focused widget does nothing and does not fail. A left Shift that the scenario
already holds stays down while and after `Type` types a shifted character.
`Type` only adds a form to format version 3, so every older file still loads.

## Replacing a field's text

`Type` adds to what a field holds; `Step::fill("Alpha", Target::name("Name"))`
(`Fill(text: "Alpha", into: Name("Name"))`, Playwright's `fill`) replaces it.
It clicks the field as `Type` with `into` does, selects all of it with Bevy's
`TextEdit::SelectAll`, which needs no platform's shortcut, and types over the
selection, one character a frame. The app sees the input and the
`TextEditChange` events that typing gives. An empty text presses Backspace
instead, which clears the field. It takes two frames and one per character, at
least three.

```ron
steps: [
    Fill(text: "Alpha", into: Name("Name")),   // replace what the field holds
    Fill(text: "", into: Name("Name")),        // clear it
],
```

The target must be the text field itself (`EditableText`); any other widget fails
the step before it is clicked, and a position (`Screen`, `World`) is refused
when the scenario loads. A read-only field keeps its text. It only adds a form
to format version 3, so every older file still loads.

## Tapping keys

`Step::tap(key)` and `Step::tap_with(key, modifiers)`
(`Tap(key: KeyS, modifiers: [Ctrl])`) press the modifiers and the key in one
frame and release them on the next, so the app sees them held: a system that
asks for Control held and S just pressed sees it, and a text field deletes a
word on Control+Backspace. A `Tap` takes two frames.

`Tap`, `Key` and `KeyUp` send the logical key of a US keyboard: letters,
digits and punctuation of the main block arrive as `Key::Character`, shifted
while Shift is held (`A`, `!`). Numpad keys send their characters as with Num
Lock on (`1`, `+`, `.`), with or without Shift. These keys carry no text, so
they type nothing; that is what `Type` is for. A text field selects all,
copies, cuts and pastes on Control with A, C, X and V, but on macOS Bevy uses
Cmd (`Super`) instead. In an app with Bevy's `system_clipboard` feature, copy,
cut and paste use the real clipboard during a test.

## Held input between runs

A run that finishes or fails between a press and its release leaves that input
down, so that the app can still be looked at as the run left it. The next
`ScenarioPlayer::start`, `ScenarioPlayer::stop` or `Scenario::run_in` releases
it, as it does for a run it cuts short: buttons and keys are released where the
pointer is, and fingers are canceled. A release over the widget that was pressed
clicks it, as a real one does.

`run_in` releases in two updates of their own before the next setup, so what the
app does on a release (a state change it sets there, too) comes before it. After
`stop` or `start`, the release happens at the player's next update, before the
new run's first one. `start` comes after your own setup, so to keep the release
out of it, call `stop`, update the app twice, then set up and `start`.

## Several pointer moves in one frame

A real mouse can report several moves before the app reads them. A handler
that starts each move's delta from a value refreshed only by layout (a drag
that scrolls, say) then counts only the last one, a regression a one-move-per-
frame scenario cannot show. `Step::move_burst(positions)`
(`MoveBurst([(x, y), ..])` in a file) sends every position in one frame, in
order, and leaves the pointer at the last one. It takes one frame whatever
the number of positions, names no widget, and never waits for a target.

```ron
steps: [
    MoveTo(Name("thumb")),           // put the pointer on the widget
    Press(Left),                       // and hold it, as a drag does
    MoveBurst([(200.0, 305.0), (200.0, 310.0), (200.0, 315.0)]),
    Release(Left),
],
```

Like `Screen(..)`, a burst names fixed positions of the window (logical
pixels), so a variant that runs the scenario in another window size refuses a
script that holds one; a scale factor or a theme change does not. It only
adds a form to format version 3, so every older file still loads.

## Touch

A finger is not the mouse. The touch steps write Bevy `TouchInput` messages
for the primary window (logical positions), so `Touches` works, and a
`PointerInput` for `PointerId::Touch(finger)` so picking and the widgets see a
touch pointer, which exists from the finger going down until it lifts. The
cursor and `Hovered` never move. `finger` is 0 unless a step says, and is left
out of a file when it is 0. In Rust, `Step::touch_down_with`, `touch_move_with`,
`touch_up_with` and `touch_cancel_with` take the finger; `TouchTap`,
`LongPress` and `TouchDrag` always use finger 0.

The steps are `TouchDown`, `TouchMove`, `TouchUp`, `TouchCancel` (the system
takes the finger away: no click, `Pointer<Out>` only, see below), `TouchTap`
(down, then up on the next frame, as `Click`) and `TouchDrag` (down, along
`Glide`'s eased path, up); their fields and frame counts are on
[`Step`](../../crates/bevy_stagecraft/src/scenario.rs). `TouchTap` takes two
frames because Bevy clicks only an entity the pointer hovered the frame
before. A step that needs a finger down on one that is not, or a `TouchDown` on
one that is, fails at once. The steps that aim at a target wait for it to be
actionable like `Click` and `Drag`, and `Timeout(..)` and `Force(..)` wrap them
(not `TouchUp` or `TouchCancel`).

On Bevy 0.20 a canceled finger reaches widgets as `Pointer<Out>` and never as
`Pointer<Cancel>`: `bevy_picking` drops the hits of a pointer that has a cancel
input, so there is nobody to send it to. A real touch screen does the same, and
`TouchCancel` sends no `Pointer<Cancel>` of its own, so a scenario cannot pass
where the gesture fails on a device. An app that must react reads `Touches`
(`just_canceled`, `any_just_canceled`), which `TouchCancel` updates that frame.

```ron
steps: [
    TouchTap(Text("Pause")),
    TouchDown(at: Name("a"), finger: 1),
    TouchDown(at: Name("b"), finger: 2),
    TouchUp(finger: 1),
    TouchCancel(finger: 2),
],
```

They only add forms to format version 3, so every older file still loads.
