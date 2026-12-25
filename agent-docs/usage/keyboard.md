# Keyboard input

What the scripted typing and key steps send. Mouse and touch input is in
[input.md](input.md).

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
not read. Enter, Tab and Backspace are not text: use `Tap`. A left Shift that the scenario
already holds stays down while and after `Type` types a shifted character.
One that Bevy released on its own, as when the window loses focus, is not held:
a shifted character presses it again, also later in the same `Type`. A character
sent in the very frame Bevy releases it is still typed without Shift.
`Type` only adds a form to format version 3, so every older file still loads.

### When typing fails

`Type` without `into` does not check focus: with no focused widget, the text goes
nowhere and the step passes.

With `into` a text field (`EditableText`) and a text that is not empty, the step
fails when none of the text could reach the field:

- it is `ReadOnly` (`TextReadWriteMode`): the step
  [waits](scenarios.md#waiting-for-a-target-to-be-actionable) for that to end
  before it clicks;
- it is not `Editable` after the click. A `Static` field is clicked at once, as
  some, like Feathers' number input, turn editable by the click;
- it does not have focus after the click, as one without `TabIndex` does not, or
  it is gone.

What the field holds afterwards is not compared with the text, so a filter or
`max_characters` may drop some or all of it. `into` any other widget, such as an
app's own with a keyboard observer, or a position (`Screen`, `World`), clicks and
types without these checks. A forced `Type` does not ask whether the field is
editable, so force it to check that a read-only field ignores typing; the focus
failure still applies. To type wherever a click moves the focus, use a `Click`
and a `Type` without `into`.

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
when the scenario loads. It only adds a form to format version 3, so every
older file still loads.

The step also fails, as Playwright's `fill` does, when the field would keep its
text: in the [cases where `Type` fails](#when-typing-fails), even if the text is
empty, and when the field has an `EditableTextFilter`, has `max_characters` or
lacks `TextInput`, and afterwards holds something else than the text.

A field with `TextInput` and neither limit is not compared, so an app may
reformat what is typed into it. A forced `Fill` does not ask whether the field is
editable, so it can pass on a read-only field that keeps its text; the focus and
text failures still apply.

## Tapping keys

`Step::tap(key)` and `Step::tap_with(key, modifiers)`
(`Tap(key: KeyS, modifiers: [Ctrl])`) press the modifiers and the key in one
frame and release them on the next, so the app sees them held: a system that
asks for Control held and S just pressed sees it, and a text field deletes a
word on Control+Backspace. A `Tap` takes two frames.

A modifier that an earlier `Key` step holds, as its `key` or in its `modifiers`,
stays down through a `Tap` or `KeyUp` that names it in `modifiers`. Release it
with a `KeyUp` whose `key` is that modifier, or with the `KeyUp` matching the
`Key` step that names it. `modifiers` are the left keys. One that Bevy released
on its own, as when the window loses focus, is no longer held: a later `Tap` or
`Key` step that names it presses it again.

`Tap`, `Key` and `KeyUp` send the logical key of a US keyboard: letters,
digits and punctuation of the main block arrive as `Key::Character`, shifted
while Shift is held (`A`, `!`). Numpad keys send their characters as with Num
Lock on (`1`, `+`, `.`), with or without Shift. Other keys send the named key
of the same name (`F1`, `Insert`, `CapsLock`, `MediaPlayPause`), except that
`NumpadClear` and `NumpadClearEntry` send `Clear`, `Sleep` sends `Standby`,
`LaunchApp1` and `LaunchApp2` send `LaunchApplication1` and
`LaunchApplication2`, and `MediaSelect` sends `LaunchMediaPlayer`. `Turbo`,
`Abort`, `Resume`, `Suspend`, `Lang1` to `Lang5`, `IntlBackslash`, `IntlRo`,
`IntlYen` and the `NumpadMemory*` keys send `Key::Unidentified`.

No key that `Tap`, `Key` or `KeyUp` sends carries text, so none types a
character; that is what `Type` is for. A text field selects all, copies, cuts
and pastes on Control with A, C, X and V, but on macOS Bevy uses Cmd (`Super`)
instead. It also copies, cuts and pastes on the `Copy`, `Cut` and `Paste` keys
with no modifier, so `Tap(key: Paste)` inserts the clipboard's text. In an app
with Bevy's `system_clipboard` feature, copy, cut and paste use the real
clipboard during a test.
