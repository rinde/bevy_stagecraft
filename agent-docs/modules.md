# Module map

One line per module: what it is for and where it lives. Paths are under
`crates/bevy_stagecraft/src/`. The details of a module are in its rustdoc. How
the core modules fit together is in [architecture.md](architecture.md), and how
the tooling modules fit together is in
[architecture-tooling.md](architecture-tooling.md).

| Module | Purpose | Source |
| ------ | ------- | ------ |
| `headless` | A real Bevy app and UI with no GPU or display (`HeadlessPlugins`). | `headless.rs` |
| `input` | Queued synthetic mouse, keyboard and touch input (`SyntheticInput`). | `input.rs` |
| `scenario` | The `Scenario` builder and its `Step`s. | `scenario.rs` |
| `check` | Checks as data (`Check`), their values, widget states and screenshots. | `check/` |
| `check::spelling` | How a check is written in a script, and the hints for a wrong one. | `check/spelling.rs` |
| `check::constructors` | The typed Rust constructors (`CountOf`, `FieldOf`) and `!check`. | `check/constructors.rs` |
| `check::evaluate` | Judges a check against the world, frame by frame. | `check/evaluate.rs` |
| `check::pick` | Describes one picked node: targets, checks that hold, app check forms. | `check/pick.rs` |
| `check::suggest` | World snapshots and the checks suggested from their diff. | `check/suggest.rs` |
| `outcome` | `Outcome` and `CheckResult`, shared by checks and runners. | `outcome.rs` |
| `report` | What a run records (`ScenarioReport`, `StepRecord`, `ScenarioStatus`). | `report.rs` |
| `tooling` | What marks the tooling's own entities (`NotUnderTest`). | `tooling.rs` |
| `type_lookup` | Finds a type by name in Bevy's type registry, with hints for a wrong one. | `type_lookup.rs` |
| `problem` | Why a script does not load (`Problem`) and the `Extension` kinds. | `problem.rs` |
| `ron_text` | The RON options every script text is read and written with, and the hints for RON's errors. | `ron_text.rs` |
| `annotation` | Tags, skip, fixme and should-fail for scenarios, and the tag filter. | `annotation.rs` |
| `extension` | The app's extension points as reflected enums (setup, view, target, check, action). | `extension/` |
| `extension::action` | `AppAction`, the trait and type data of the app's own actions. | `extension/action.rs` |
| `extension::check` | `AppCheck`, the trait and type data of the app's own checks. | `extension/check.rs` |
| `script` | The serde data model of a scenario file (RON), `Scenario`'s conversions to and from it, and load errors. | `script.rs` |
| `trace` | The per-step trace of a run (`ScenarioTrace`, `StepView`). | `trace.rs` |
| `files` | `run_ron_tests`: one test per `.ron` file in a directory. | `files.rs` |
| `variant` | A runner's environment for a scenario (window size, scale factor, rem size). | `variant.rs` |
| `player` | Plays a scenario frame by frame into a `ScenarioReport`. | `player.rs`, `player/` |
| `player::scenes` | Waits for the queued scenes before the first step. | `player/scenes.rs` |
| `player::steps` | Plays the steps and the expectations of a run. | `player/steps.rs` |
| `player::chords` | Turns key steps into frames and keeps track of held modifiers. | `player/chords.rs` |
| `player::scroll` | Plays `ScrollIntoView` over Bevy's scroll areas. | `player/scroll.rs` |
| `player::pressed` | The input a run left down, and its release. | `player/pressed.rs` |
| `player::run` | The `Scenario::run_in` family and `run_headless`. | `player/run.rs` |
| `player::catch` | Keeps the app's panics so they fail the step. | `player/catch.rs` |
| `window_change` | Resizes and rescales the primary window and sends the platform's messages. | `window_change.rs` |
| `targets` | `Target` and how it resolves to one entity or position. | `targets.rs`, `targets/` |
| `targets::actionable` | Playwright-style auto-waiting: is a target ready for the pointer. | `targets/actionable.rs` |
| `probe` | `Probe`: generic helpers over the `World`. | `probe.rs` |
| `wording` | How steps and targets read (`describe_step`, `TargetDescriptions`). | `wording.rs` |
| `overlay` | Cursor, trail, caption and pick outlines drawn over the app. | `overlay.rs`, `overlay/` |
| `overlay::pace` | Ages the effects by real time where a person drives the app without the gallery. | `overlay/pace.rs` |
| `overlay::theme` | The colors, font and marks the overlay draws with (`OverlayTheme`). | `overlay/theme.rs` |
| `overlay::pointer` | The arrow, held ring, press rings and trail of the mouse. | `overlay/pointer.rs` |
| `overlay::touch` | The fingers and the marks where they land and lift. | `overlay/touch.rs` |
| `overlay::pick` | The outlines and tag around hovered and selected nodes. | `overlay/pick.rs` |
| `overlay::caption` | The caption strip and the checkpoint notice. | `overlay/caption.rs` |
| `recorder` | Offscreen rendering of scenarios to PNG, GIF and `index.html` (feature `record`). | `recorder.rs` |
| `recording` | Each scenario's recorded outcome and the file writes (feature `record`). | `recording.rs` |
| `capture` | Frame pixels, PNG and GIF encoding, filmstrips (feature `record`). | `capture.rs` |
| `index` | The per-scenario files, `trace.html` and `index.html` (feature `record`). | `index.rs` |
| `json_report` | A recording's results as `report.json` (feature `record`). | `json_report.rs` |
| `session` | Records real input into scenario steps and checkpoints. | `session/` |
| `session::recorder` | Starts and stops a session and logs the real input. | `session/recorder.rs` |
| `session::checkpoint_keys` | Takes the checkpoint key and typed names from the app. | `session/checkpoint_keys.rs` |
| `session::saved` | The written session (`SavedSession`) and its rewrites. | `session/saved.rs` |
| `session::log` | Turns the log of input into steps (`read_log`). | `session/log.rs`, `session/log/` |
| `scene_file` | Loads a saved world, for `save` and file setups (`SaveError`). | `scene_file.rs` |
| `save` | Saves a checkpoint as a setup other scenarios load. | `save.rs` |
| `gallery` | The window that plays, records and edits scenarios (feature `gallery`). | `gallery/` |
| `gallery::ui` | The Scenarios window, its status line and labels. | `gallery/ui.rs`, `gallery/ui/` |
| `gallery::ui::window` | The window, its camera, root and place on the screen. | `gallery/ui/window.rs` |
| `gallery::ui::widgets` | The look of the panels and the parts they are built from. | `gallery/ui/widgets.rs` |
| `gallery::ui::controls` | The buttons: their words, actions and shades. | `gallery/ui/controls.rs` |
| `gallery::ui::catalog` | The scenario list and which entries show. | `gallery/ui/catalog.rs` |
| `gallery::ui::layout` | The catalog and details panels: room and scrolling. | `gallery/ui/layout.rs` |
| `gallery::ui::follow` | Keeps the playing step and the selected scenario in view. | `gallery/ui/follow.rs` |
| `gallery::ui::details` | The details panel: the Scenario tab and the checklist. | `gallery/ui/details.rs` |
| `gallery::ui::trace` | The Trace tab. | `gallery/ui/trace.rs` |
| `gallery::ui::pick` | The pick panel. | `gallery/ui/pick.rs` |
| `gallery::control` | Applies the requests and runs the frame loop. | `gallery/control.rs`, `gallery/control/` |
| `gallery::control::playback` | Selects, plays, steps, jumps and hands the app to the user. | `gallery/control/playback.rs` |
| `gallery::control::recording` | Starts and stops a recording and its suggested checks. | `gallery/control/recording.rs` |
| `gallery::control::pick` | Pick mode and placing a picked check. | `gallery/control/pick.rs` |
| `gallery::control::listed` | **Run all** and **Run failed** in an open window. | `gallery/control/listed.rs` |
| `gallery::control::run_all` | Plays every entry once and ends the app. | `gallery/control/run_all.rs` |
