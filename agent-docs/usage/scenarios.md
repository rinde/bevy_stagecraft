# Headless app and synthetic input

`HeadlessPlugins` runs a real Bevy app, UI included, with no GPU and no
display. `SyntheticInput` drives it like a mouse and keyboard:

```rust,ignore
let mut app = App::new();
app.add_plugins(HeadlessPlugins::default());
app.finish();
app.cleanup();
// ... spawn a Camera2d and a UI ...
app.world_mut().resource_mut::<SyntheticInput>().move_cursor(Vec2::new(150.0, 50.0));
app.update();
```

## Example scenario

A scenario is plain data: steps, with time counted in frames of 1/60 s, and
checks. `run_headless` builds a headless app, builds the world with the
scenario's setup, plays the steps and returns a `ScenarioReport`.

```rust,ignore
use bevy_stagecraft::{Check, Scenario, Step, Target};

#[test]
fn clicking_the_button_increments_the_counter() {
    let report = Scenario::new("counter")
        .setup(spawn_counter_ui)                 // build a plain Bevy UI
        .steps([
            Step::move_to(Target::text("Add")),  // fails if something covers it
            Step::click(),
            Step::wait(1),
            Step::check(Check::shows("1")),
            // `CounterCheck` is the app's own `#[reflect(AppCheck)]` enum (see extension-points.md)
            Step::check(Check::app(CounterCheck::Is(1))),
        ])
        .expect_check(!Check::shows("Error"))   // at the end
        .run_headless();
    assert!(report.passed(), "{:?}", report.failures());
}
```

A `Check` is the app's own (`Check::app(value)`, see
[extension-points.md](extension-points.md)), a built-in over plain Bevy data
([checks.md](checks.md)), `Check::shows(text)`, `Check::hovered(target)`, or
`!check`, which holds when the check does not. A check that cannot run at all,
such as a type nobody defined, still fails inside `!`. The variants are listed
on [`Check`](../../crates/bevy_stagecraft/src/check/mod.rs).

Every check is data: there are no check closures, so every scenario can be
written to a file, recorded over and shown in the gallery with its checks. A
check only your app can make is a variant of its own `AppCheck` enum.

## Waiting for a target to be actionable

Scripts need no `Wait` that guesses how long the UI takes to settle. As
Playwright's auto-waiting does, a step that acts on a target that names a
widget (`MoveTo`, `Glide`, `Drag`, the touch steps that put a finger on a
target, and a `Click` or `Press` right after a move to a widget) first waits,
one frame at a time, until the target exists, is visible, is stable, is
enabled (for a step that presses) and receives the pointer. The five
conditions, in order, are in
[`targets/actionable.rs`](../../crates/bevy_stagecraft/src/targets/actionable.rs).
A move only points, so it does not need the widget to be enabled: hovering a
disabled button is fine, clicking it is not. A press checks the widget the move
before it went to: still there, enabled, and still receiving the pointer.

The wait lasts at most 60 frames (`DEFAULT_ACTION_TIMEOUT`), or what the
scenario says with `Scenario::action_timeout(frames)` (`action_timeout: 120`
in a file), or what one step says with `step.with_timeout(frames)`
(`Timeout(120, MoveTo(Text("Go")))`). When it runs out the step fails, naming
the first condition that did not hold and how long it waited:

```text
no widget shows "Goo"; did you mean "Go"? (still after 60 frames)
Text("Go") is not visible: it is hidden (still after 60 frames)
Text("Go") is not stable: it moved or changed size during the last frame (still after 60 frames)
Text("Save") is disabled (still after 60 frames)
Text("Go") does not receive the pointer: it is covered by `Curtain` (still after 60 frames)
```

A target that matches several widgets, or names something that is not a UI
node, fails at once: waiting would not fix the script. Positions (`Screen`,
`World`, and an app target that reports no widget) name no widget and never
wait. `step.forced()` (`Force(Click(Left))`, Playwright's `force`) acts at
once, with none of these checks and no hover check after it, for a script that
means to click a disabled or covered widget. `Timeout(..)` and `Force(..)`
wrap one `MoveTo`, `Glide`, `Drag`, `Click` or `Press`, a `Type` that has an
`into`, or a `TouchDown`, `TouchMove`, `TouchTap` or `TouchDrag`; around
anything else the scenario is refused.

A file with a mistake in the script's shape is refused when it loads, and a
scenario built in Rust with the same mistake fails when it starts, as a setup
failure with the same message, before any step plays: a misplaced `Timeout(..)`
or `Force(..)`, a blank group name, a name captured twice or used before it is
captured, a count over no components or compared with what is not a count,
reversed `Between` bounds, a malformed `Tree`, or a bad screenshot name or
tolerance.

Frames are fixed at 1/60 s and stability is told by Bevy's change detection
over frames, not by a clock, so the wait takes the same frames on every run
and in every runner. A step waiting for its target is in the middle of its
step, so the gallery's **Step** runs until it has acted. `Check` steps do not
wait unless they say so with `Within(..)`.

A setup that spawns a BSN scene with assets (`World::queue_spawn_scene`, whose
dependencies may still be loading) needs no `Within` either: before the first
step the player waits, a frame at a time, until every scene the app holds
(`Assets<ScenePatch>` and scene lists) has loaded with its dependencies and
been applied, for at most the scenario's action timeout. This is always on,
with no script option, and costs nothing where no scene is queued: a setup that
spawns nothing, `Setup::Scene` and `World::spawn_scene` do not wait. When the
time runs out the report has a `setup_failure` naming what was not ready (for
example `scene .. waits for inner.bsn`) and no step plays. As after any setup
failure, every step and expected check is listed as skipped.

Condition 5 follows how Bevy delivers pointer events, so a node with
`Pickable { should_block_lower: false, .. }` (a floating popup or list that
lets the pointer through) never counts as covering what lies below it. To
assert what the person sees instead, check `OnTop(target)`
(`Check::on_top(Target::text("Go"))`): it holds when the named node (a text
label stands for its widget) is painted topmost at its middle, walking the UI
stack in paint order and ignoring `Pickable`. Only nodes that paint something
cover (a background that is not transparent, an image or text), so an empty
full-window container does not, and the widget's own nodes always count. A
failure says what covers it (`Text("Go") is not on top: it is covered by
`Popup``). It is a check, not a condition of the wait, so `Within(..)` polls it
like any other.

After moving onto a widget target the player also checks that the widget, or a
descendant, is under the pointer, and otherwise fails naming what covers it. A
failed step skips the rest of the script.

## A panic in the app

A panic in a system, command or observer (Bevy 0.20 sends it to the world's
`FallbackErrorHandler`) fails the step during which it happened, naming the
system and the message. The rest of the steps are skipped and the runner goes on
with the next scenario. A panic before the run starts, such as in a `Startup`
system or the first layout, is a setup failure: no step plays and the expected
checks are listed as skipped. One in a run
while no step has started, as in a scenario with no steps, is the report's
`run_error`, and the expected checks not yet finished are listed as skipped.
In a recording, one after the last step, while its pictures
arrive, fails that step, or is the `run_error` if there is none.
A panic directly inside a setup or view closure is not caught. In the gallery,
the app's own `Startup` systems run before any scenario is picked, so a panic
there still ends the gallery; for one between runs there, see
[the gallery guide](gallery.md#a-panic-between-runs). Apps that enable Bevy's
`multi_threaded` are covered too. At most 256 apps that have played a scenario
can be alive in one process; a panic in one beyond that ends its test. How the
player catches it is in
[`player/catch.rs`](../../crates/bevy_stagecraft/src/player/catch.rs).
