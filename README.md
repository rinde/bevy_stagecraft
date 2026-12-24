# bevy_stagecraft

A UI test driver for Bevy. It runs scripted pointer and keyboard scenarios
against a Bevy UI, headless inside `cargo test`, so interface behavior can be
asserted like any other code.

The same scenarios can be recorded offscreen for review and played back in a
gallery.

## Depending on it

In the Bevy app's `Cargo.toml`, as a dev-dependency, pinned to a revision (the
Bevy version must match the one the crate uses, `=0.20.1`):

```toml
[dev-dependencies]
bevy_stagecraft = { git = "https://github.com/rinde/bevy_stagecraft", rev = "<commit>" }
# Optional: names the system in a panic report, in tests only.
bevy = { version = "=0.20.1", default-features = false, features = ["debug"] }
```

The names of systems, commands and observers in a
[panic report](agent-docs/usage/panics.md) need Bevy's `debug` feature, which
is not one of Bevy's default features. The `bevy` line above turns it on for
tests, examples and benchmarks, not for `cargo build` or `cargo run`.
`default-features = false` there takes away none of the features the app's own
`bevy` dependency asks for.

## The three runners

1. **Headless**: `run_headless()` inside `cargo test`. No window, no GPU.
2. **Recorded**: enable feature `record` to render a scenario offscreen and
   save frames for review. Needs a GPU, or lavapipe on a machine without one.
3. **Gallery**: enable feature `gallery` to play scenarios back in a real window, in a loop.

Scenarios use fixed 1/60 s steps, so all three runners produce the same frames.

## An example scenario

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
        ])
        .expect_check(!Check::shows("Error"))   // at the end
        .run_headless();
    assert!(report.passed(), "{:?}", report.failures());
}
```

The same scenario as a RON file (`Scenario::from_ron` reads it back):

```ron
(
    format_version: 3,
    name: "counter",
    steps: [
        MoveTo(Text("Add")),
        Click(Left),
        Wait(1),
        Check(Shows("1")),
    ],
)
```

## Guides

The API is documented in rustdoc: `cargo doc --open`.

| Guide | Read it when |
| ----- | ------------ |
| [Scenarios](agent-docs/usage/scenarios.md) | you drive an app with synthetic input or wait for a target |
| [Input](agent-docs/usage/input.md) | you click, scroll or move the pointer in bursts or by touch, or your app reads `MouseMotion` |
| [Keyboard](agent-docs/usage/keyboard.md) | you type text, replace a field's text or tap keys |
| [A panic in the app](agent-docs/usage/panics.md) | a panic in the app under test fails a step, a check or the setup, or ends the test |
| [Extension points](agent-docs/usage/extension-points.md) | the app needs its own checks, setups, views, targets or actions |
| [Checks](agent-docs/usage/checks.md) | you assert on text, state, counts, targets or tree snapshots |
| [Scenarios as RON](agent-docs/usage/ron-format.md) | you write scenarios as files, or group steps by name |
| [Variants](agent-docs/usage/variants.md) | a scenario must run at other window sizes, scale factors, text sizes or themes |
| [Annotations](agent-docs/usage/annotations.md) | you tag a scenario, skip it, mark it fixme or expect it to fail |
| [Captured values](agent-docs/usage/captures.md) | a check compares with something read earlier in the script |
| [Recording](agent-docs/usage/recording.md) | you record for review or read the trace |
| [Screenshot checks](agent-docs/usage/screenshots.md) | you compare pictures with baselines |
| [Gallery](agent-docs/usage/gallery.md) | you play scenarios in a window or edit their files while it runs |
| [Recording from a session](agent-docs/usage/session-recording.md) | you save what you did by hand as a scenario, with suggested checks |
| [Checkpoints](agent-docs/usage/checkpoints.md) | you take, name or save checkpoints during a session, or pick a check by clicking |

## Working on the crate

See [`AGENTS.md`](AGENTS.md) for the repository workflow and development notes.
In short: `just ci` runs everything CI runs.
