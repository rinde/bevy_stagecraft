# Checks

Most questions about plain Bevy data are built in, typed in Rust and found
through Bevy's type registry (`AppTypeRegistry`), so writing app code for a
check is rare:

```rust,ignore
Check::count::<Ghost>().eq(1)                        // entities with Ghost
Check::count::<Ghost>().and::<Selected>().between(1, 3)
Check::resource::<Editor>("tool").eq(Tool::Lay)      // a reflected resource field
Check::component::<Gauge>(Target::text("Speed"), "value").gt(0.5_f32)
Check::in_state(Mode::Editing)                       // a Bevy State<S>
Check::disabled(Target::text("Save"))                // also checked, selected,
                                                     // pressed, focused, visible,
                                                     // exists
Check::text_of(Target::name("Score"), TextMatch::starts_with("Score: "))
Check::all([a, b]), Check::any([a, b])
Check::within(30, Check::shows("Saved"))             // waits up to 30 frames
```

- Comparisons are `eq`, `ne`, `lt`, `le`, `gt`, `ge` and `between` (both ends
  included; a low end above the high end is refused when a file loads, and is a
  setup failure in a Rust scenario); a failure says what was found: `count of
  `Ghost` is 2, expected 1`.
- Types must be registered in the app (`app.register_type::<T>()`, or Bevy's
  automatic registration); `Resource` and `Component` need
  `#[reflect(Resource)]` or `#[reflect(Component)]`, and `InState` needs
  `app.register_type_state::<S>()`. A short name that two registered types
  share (Bevy has two `Button`s) is refused, listing their full type paths;
  write the full path instead, such as `bevy_ui_widgets::button::Button`.
- `Disabled` holds for a widget with `InteractionDisabled` on itself or on any
  node above it, as a click sees it, so a disabled panel disables everything in
  it. Suggested and picked checks count it the same way. A tree snapshot shows
  `[disabled]` only on the node that has the component.
- What each built-in reads (which components the widget states look at, how
  `Visible` and `OnTop` differ from the others, how `TextOf` joins text and
  reads a `TextInput`) is in
  [`check/evaluate.rs`](../../crates/bevy_stagecraft/src/check/evaluate.rs),
  [`check/widget.rs`](../../crates/bevy_stagecraft/src/check/widget.rs) and
  [`probe.rs`](../../crates/bevy_stagecraft/src/probe.rs).
- `Tree(of: .., matches: "..")` compares the UI at and below the target's node
  with an expected tree, a snapshot in the manner of Playwright's aria
  snapshots (see [Tree snapshots](#tree-snapshots) below).
- `Within(frames, check)` holds if the check holds now or on one of the next
  `frames` frames (Playwright's `expect.poll`), so a step waits for something
  without a guessed `Wait`, and takes only the frames it waited. It works in
  the expect list too.
- `Screenshot(name: "..", of: .., tolerance: (..))` compares the frame, or the
  rectangle of the target's node, with a stored picture (see
  [screenshots.md](screenshots.md)).

### `Shows`, `Visible` and `OnTop`

| Check                    | Holds when                                                                     |
| ------------------------ | ------------------------------------------------------------------------------ |
| `Shows("Saved")`         | some text or text input with exactly this text is not hidden and takes up room |
| `Visible(Text("Saved"))` | the one node the target names is not hidden and takes up room                  |
| `OnTop(Text("Saved"))`   | that node's widget is what is painted on screen there                          |

- Use `Shows` to ask whether the app says something, wherever it says it; more
  than one match is fine.
- Use `Visible` for one node, also one with no text of its own, such as a
  dialog found by `Name`.
- Use `OnTop` for what a person can really see: `Shows` and `Visible` still
  hold for a node that is scrolled or clipped away, or covered.

Hidden means `Visibility::Hidden`, on the node or a parent; a node with
`Display::None`, or below one, takes up no room. `Not(Shows("Saved"))` holds
for such text. A `Shows` that fails over it says it is there but not seen.

### Text made of spans

The text of a text node is its `Text` joined with its `TextSpan`s, as on
screen: `Text("Score: ")` with a span `"42"` below it reads `Score: 42`.
`Shows`, `Text(..)` and `TextLike(..)` targets, `Role(..)` labels, `TextOf` and
suggested checks all read it so. `Shows`, `Text(..)` and `TextLike(..)` also
match the first part, the `Text` alone. A `Text(..)` or `TextLike(..)` target
takes that match only where no whole text matches; inside `Within(..)`, only the
nodes below the outer match count for this.

### Reading physical pixels as logical

Bevy's UI holds some numbers in **physical** pixels — `ComputedNode.size`,
`ComputedNode.scroll_position` and `UiGlobalTransform` — and some in logical
pixels — `ScrollPosition`. At a window scale factor of 2 every physical value
doubles, so a check written with the number a scale factor 1 window shows
passes only there. A `Resource(..)` or `Component(..)` check, and the matching
`Measure`, reads a physical value as logical with `unit: Logical`: the value is
divided by the primary window's scale factor, so the same number states the
size or position in logical pixels and passes at every scale factor.

```ron
// The popup is 430 logical pixels wide and its center is 225 logical pixels
// from the left edge, whatever the scale factor.
Check(Component(target: Name("popup"), path: "ComputedNode.size.x", unit: Logical, is: Eq(430.0))),
Check(Component(target: Name("popup"), path: "UiGlobalTransform.0.translation.x", unit: Logical, is: Eq(225.0))),
Capture(name: "x", value: Component(target: Name("popup"), path: "UiGlobalTransform.0.translation.x", unit: Logical)),
```

The default is `unit: Physical`, the field as it is, so an older file reads the
same. It applies to numbers and vectors of numbers; the builder is
`.logical()`, and a check and its [capture](captures.md) should name the same unit. The rules
are on `Unit` in [`check/value.rs`](../../crates/bevy_stagecraft/src/check/value.rs).

### Tree snapshots

`Tree` checks the shape of a piece of UI in one step: the node a target names
and everything below it, as indented lines of role, label and states.

```ron
Check(Tree(of: Name("Toolbar"), matches: r#"
    - panel:
      - button "Pause"
      - button "Lay" [pressed]
      - slider "Speed" [value=0.5]
      - text-input "Name" = "Alice"
"#)),
```

- A line is `- role "label" [state] [state]`, with a colon after it when lines
  follow below; a text input also shows `= "Alice"`. The roles, states and
  matching rules (the expected tree is partial: siblings that do not matter are
  left out, their order must hold, and every level from the root down is
  written) are in
  [`check/tree.rs`](../../crates/bevy_stagecraft/src/check/tree.rs). Quoted
  text writes a quote, backslash, newline or tab as `\"`, `\\`, `\n` or `\t`.
- An image or box set inline in text (`InlineImage`, `InlineBox`) is a line of
  its own, `image` or `inline-box`. The label of a widget with one is its text
  alone, with no gap or stray character, and nothing inside an inline box is
  read as text.
- A snapshot leaves out what is not on screen (`Display::None`, hidden in the
  hierarchy), what is marked `NotUnderTest`, and panels with nothing in them.
- A tree that differs fails with a line diff, `-` for what was expected and `+`
  for what is there:

  ```text
  the tree of Name("Toolbar") differs (- expected, + actual):
    - panel:
      - button "Pause"
  -   - button "Lie"
  +   - button "Lay" [disabled]
      - slider [value=0.5]
  ```

- The tree is read when the script loads, so a misspelled role (`buton`) or a
  line that is not indented properly is a load error naming the line. As
  everywhere, a target that matches several nodes is a mistake in the script
  and fails even inside `Not(..)`.
- `tree_snapshot(world, &target)` writes the current tree of a target, and
  `Check::tree(target, text)` builds the check in Rust. In pick mode the
  checks offered for a node end with `Tree(..)`, the snapshot of that node:
  click it to take the tree as it is now, then trim it to what matters.

A check step takes no frames unless it waits. A failed one fails its step but
does not stop the script. Reports name each check in words, such as `"1" is
shown`.

Targets are `Target::screen`, `Target::text` (any Bevy UI toolkit),
`Target::world` and `Target::app`, one of the app's own targets (see [extension-points.md](extension-points.md)),
and locators in the manner of Playwright's:

| Rust                                              | RON                                              | Finds                                                     |
| ------------------------------------------------- | ------------------------------------------------ | --------------------------------------------------------- |
| `Target::text_like(TextMatch::starts_with("Inbox"))` | `TextLike(StartsWith("Inbox"))`             | the text node whose text matches: `Exact`, `Contains` or `StartsWith`, as in `TextOf` |
| `Target::component::<PauseButton>()`              | `Component("PauseButton")`                       | the entity with this reflected marker component (a test id, Playwright's `getByTestId`) |
| `Target::name("pause")`                           | `Name("pause")`                                  | the entity whose Bevy `Name` is exactly this               |
| `Target::role(WidgetRole::Button, "Pause")`       | `Role(role: Button, label: "Pause")`             | the widget of this role showing exactly this text (`getByRole(.., { name })`) |
| `Target::of_role(WidgetRole::Slider)`             | `Role(role: Slider)`                             | the widget of this role, whatever it shows                 |
| `Target::within(outer, inner)`                    | `Within(Name("second row"), Text("Delete"))`     | the match of `inner` below a match of `outer`             |
| `Target::nth(1, target)`                          | `Nth(1, Text("Delete"))`                         | the match at this index, from 0, in hierarchy order        |

`Within` narrows before `Nth` counts: `Within(Name("second row"), Nth(0,
Text("Delete")))` is the first "Delete" below that row, wherever else one is.

A test id is a unit struct with `#[derive(Component, Reflect)]` and
`#[reflect(Component)]`, written by its short type path (its full one where
two registered types share the short one); a misspelled or non-component type is
a load error naming the step, with close names. Roles come from the
components of `bevy_ui_widgets`, not from AccessKit, so they work headless
(the list is `WidgetRole` in
[`targets/role.rs`](../../crates/bevy_stagecraft/src/targets/role.rs)). A label is
every text at or below the widget, joined by spaces, as `TextOf` reads it, except
that a `TextInput`'s label is the text below it and never the value it holds:
`Role(role: TextInput, label: "Name")` names a field, and `TextOf` of it (or
`Shows("Alice")`) reads what it holds.
Every target that names a widget is strict, like Playwright's strict mode: if
it matches several, the step or check fails listing each match and where it
is, unless it is wrapped in `Nth(..)`; if it matches none, the failure
suggests close matches (`no widget shows "Pasue"; did you mean "Pause"?`).
An ambiguous target is a mistake in the script, not a state of the app, so a
check over one fails even inside `Not(..)` or `Any(..)` and does not wait
inside `Within(..)`; a target that matches nothing is a state, so
`Not(Exists(Text("Quit")))` holds while nothing shows "Quit". `Hovered` also
fails inside `Not(..)` for a target that can never be hovered: an unknown
component, an entity that is not a UI node, a position, or a `World(..)` with
no active camera. "Hierarchy order" is depth first, roots by `Entity` and
children by their index: stable from run to run, but not the order on screen. A
`Name`, `Component` or `Role` that matches an entity outside the UI (a named
camera, say) is reported as not a UI node by a step and by every check of what
the UI shows (the widget states, `TextOf`, `Tree` and `Screenshot`), even
inside `Not(..)`. All but `Visible`, `OnTop`, `Tree` and `Screenshot` ask it of
the widget, so a bare entity below a button is judged as that button. `Exists`
and `Component(..)` accept any entity. A UI node is an entity with a `Node`, or with both a `ComputedNode`
and a `UiGlobalTransform`: `bevy_ui_widgets`' `ScrollbarThumb` has no `Node`
(its `Scrollbar` places it after the layout), and a step such as
`Drag(from: Name("ScrollThumb"), ..)` still finds it.
The locators work wherever a target does: in steps, in checks and in a
`Target` field of an app check.
