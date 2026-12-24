# Seeing what the script does

`CursorOverlayPlugin` draws the script's pointer for people watching: an arrow
at the cursor, a ring that expands and fades on each press, a held marker
while a button is down, a short fading trail, and a caption strip along the
bottom naming the current step ("Click: Rail", "Glide to (5, 0)", "Tap =") and
each check's pass or fail mark. For touch steps it draws a filled circle under
each finger that is down (one per finger, a different color from the arrow,
which a touch step never moves) and a short mark that shrinks and fades where
a finger went down and where it lifted or was canceled. Everything is UI with
`Pickable::IGNORE`, so it never takes a picking hit. Only the gallery and the
recorder add it; headless tests do not.

The marks follow the pointer under a `UiScale` or a camera viewport too. Their
sizes scale with `UiScale`, and they show only inside the overlay camera's
viewport.

Replace the `OverlayTheme` resource to change colors, sizes, font and marks.
The default marks are the words `PASS` and `FAIL`, because the bundled font has
no `\u{2714}` or `\u{2718}` (they render as empty boxes); set a font that has
them if you want the glyphs. The app's own targets read as their RON
(`Station("Alpha")`) and `Within(Name("Left"), Text("Save"))` reads
`Save in Left`; add describers to `TargetDescriptions` to word targets
otherwise, also inside `Within` and `Nth`. The step titles in `index.html` and
`trace.html` use them too, as do the looked-up targets in `trace.html` and the
gallery's Trace tab. So does the step named in a failure line
(`ScenarioReport::failures`), as shown by the RON runner, a recording's
`index.html` and `report.json`, and the gallery's run-all.

The overlay draws through Bevy's default UI camera, which is never a camera
that renders to an image. If your cameras have custom targets, set the
`OverlayCamera` resource to name the one the overlay should use.

The overlay's top-level nodes can be told apart from the app's own: each is
`NotUnderTest` and `OverlayRoot`, and carries a `UiTargetCamera` from the very
bundle that adds its `Node`, so an observer on `Add<Node>` (such as one that
marks the app's UI root) sees it already aimed. For that the overlay only
exists while there is a camera to aim at: it is spawned the first frame one
exists, follows the camera if it changes, and is despawned if it goes. An app
that treats every parentless node without a `UiTargetCamera` as its root can
therefore ignore the overlay.

## Recording for review (feature `record`)

```rust
use bevy_stagecraft::Recorder;

let recording = Recorder::new(|app| {
    // Your own plugins and resources go on top of `RecorderPlugins`.
    app.add_plugins(MyUiPlugin);
})
.every(10) // a picture every 10th frame, as well as at each step boundary
.settle(|world| my_world_has_settled(world)) // optional
.grouped("Buttons", click_pause_scenario())
.record("target/recordings")?;
if recording.any_failed() {
    std::process::exit(1);
}
```

Per scenario it writes `frame-NNNNN.png`, `filmstrip.png` (thumbnails with a
tick or cross band and the frame number; the step and checks are in the
pictures, drawn by the overlay) and `scenario.gif`. Touch steps are in all of
them: the fingers and marks are drawn into the pictures, and `trace.html` lists
each touch step like any other. Overall it writes
[`report.json`](#results-as-json) and `index.html`, a contact sheet grouped by
the groups you gave, groups with a failure first and failures first within
each. A failed check fails the scenario, and `any_failed()` tells the calling binary to exit non-zero.

A scenario that never settles, never finishes or gets no pictures back is
`RecordingOutcome::Errored`: it fails, the others still run, and its card says
why. Only a file that cannot be written or encoded ends the run with a
`RecordError`. After a failed setup the `.settle(..)` closure is not asked. An
app that gets `GalleryPlugin` is `Errored` too, before it plays: the gallery
advances the player itself.

A recording of many scenarios is large. `.keep_only_failed()` writes a folder
only for a scenario that failed, or that wrote a new baseline (which a
`should_fail` scenario can do and still count as passed). Every other scenario
is only listed in `index.html`, with its verdict, and in `report.json`, with no
pictures. Checks, screenshot baselines included, work the same, and it takes as
long. With `ScreenshotSettings { update: true }` a baseline that was not there is
new, and one that is rewritten is not. The recorder deletes nothing, so a folder from an earlier run in the same
directory stays.

## Results as JSON

Beside `index.html` the recorder writes `report.json`, so a CI job or a bot can
tell which scenario failed, and in which step (`Recording::report` is its
path):

```json
{
  "format_version": 1,
  "scenarios": [
    {
      "name": "click it twice",
      "variant": "default",
      "group": "Buttons",
      "status": "failed",
      "messages": ["step 6 (Check: ..): .."],
      "failed_step": { "number": 6, "group": [], "words": "Check: .." },
      "pictures": {
        "frames": ["click-it-twice/frame-00000.png"],
        "filmstrip": "click-it-twice/filmstrip.png",
        "gif": "click-it-twice/scenario.gif",
        "screenshots": []
      }
    }
  ]
}
```

- `format_version` goes up when a field changes its meaning or goes away; new
  fields may be added without it.
- `name` is the one in `index.html`, so it ends in `[variant]` for a variant.
- `status` is `passed`, `failed` (also after a failed setup), `errored` (never
  settled, never finished, no pictures or an app with `GalleryPlugin`), `skipped` (by `skip` or by its
  variant), `fixme`, `failed_as_expected` or `passed_unexpectedly` (both with
  `should_fail`). `failed`, `errored` and `passed_unexpectedly` are failures.
- `messages` says why it failed, or why it did not run; otherwise it is empty.
- `failed_step` is the first step that failed, also one that was expected to,
  or `null`. `number` counts from 1; `group` lists the names of its
  [step groups](ron-format.md#named-groups-of-steps).
- `pictures` holds paths below the recording's folder. `screenshots` are the
  baseline, actual and diff pictures copied for screenshot checks.

## Checking without recording

A CI job that only needs the checks, not the pictures, calls `check()` instead
of `record(..)`: the same real rendering and outcomes, but no PNGs, filmstrips,
GIFs, traces, `index.html` or `report.json` are made or written.

```rust
let checked = Recorder::new(|app| app.add_plugins(MyUiPlugin))
    .scenario(click_pause_scenario())
    .check()?;
for scenario in &checked.scenarios {
    for failure in scenario.failures() {
        eprintln!("{}: {failure}", scenario.name);
    }
}
if checked.any_failed() {
    std::process::exit(1);
}
```

Offer a flag to call `record(dir)` instead when someone wants to review the
recordings. Screenshot checks still take their pictures and read or write
their baselines, which are test data.

Screenshot checks and their baselines are in [screenshots.md](screenshots.md).

## Comparing with a value captured earlier

A check can only compare with a literal, which is no use for "the number of
views did not change" or "the popup moved 40 pixels to the right". A
`Capture` step reads something once and keeps it under a name; a later check
compares with it.

```ron
Capture(name: "views", value: Count(with: ["ItemView"])),
Capture(name: "x", value: Component(target: Name("popup"), path: "UiGlobalTransform.0.translation.x")),
// ... the steps that should change nothing, or one thing ...
Check(Count(with: ["ItemView"], is: Eq(Captured("views")))),
Check(Component(target: Name("popup"), path: "UiGlobalTransform.0.translation.x",
                is: Eq(Captured(name: "x", plus: 40)))),
```

```rust,ignore
Step::capture("views", Measure::count::<ItemView>()),
Step::capture("score", Measure::resource::<Score>("0")),
Step::check(Check::count::<ItemView>().is(Comparison::Eq(Value::captured("views")))),
Step::check(Check::resource::<Score>("0").is(Comparison::Ge(Value::captured("score").plus(1.0)))),
```

- `value` is `Count(with: [..])`, `Resource(path: ..)` or
  `Component(target: .., path: ..)`: the check of the same name without its
  `is`, read the same way. A capture takes no frame and sees the world as the
  step before it left it. A `Resource(..)` or `Component(..)` measure may add
  `unit: Logical` (Rust: `.logical()`) to store a physical value as its
  logical number; see "Reading physical pixels as logical" in [checks.md](checks.md#reading-physical-pixels-as-logical).
- Any value of a comparison (`Eq`, `Ne`, `Lt`, `Le`, `Gt`, `Ge`, both ends of
  `Between`, and `InState`'s value) may be `Captured("name")`, or
  `Captured(name: "name", plus: n)` to add `n` to a number. (The offset is
  written with the name as a field because RON does not allow
  `Captured("name", plus: n)`, a positional and a named field in one.) A whole
  number stays whole (and is added exactly, even above 2^53); a fractional `plus`
  on one is an error. Other numbers are added as `f64`. The long form refuses a
  key it does not know (`pluss`). Anything written `Captured(..)` is read as a
  captured operand, so an app enum's variant named `Captured` cannot be written
  as a value.
- A capture is read as RON written from the reflected field, then against the
  type of what it is compared with, as a literal is, so a count captured as `3`
  can be compared with a `u32` field.
- Names are unique in a script. A check may use a name only after its
  `Capture` (also inside `Not`, `All`, `Any` and `Within`); the `expect` list
  runs last and may use any. Loading refuses a name that is not captured
  before the check, a name captured twice, and a capture of an unknown type or
  field (with the usual close-name suggestions), each naming the step.
- At run time a capture whose target is missing, whose resource is not there or
  whose field cannot be read fails its step, naming the capture, and the rest
  of the script is skipped. A comparison that does not fit (adding to a
  non-number, an enum compared with a float) fails naming the check and the
  captured value. A failure shows the resolved value:
  `count of `Ghost` is 3, expected Captured("ghosts") = 2`.
- The trace (`trace.html`, the gallery's Trace tab) lists what a step captured.
  The session recorder and suggested checks do not write captures.

## The trace: what the world looked like at each step

Every recorded scenario is also traced (`Recorder::with_noise_filter` chooses
which reflected types the snapshots leave out; the default ignores `bevy_*` and
this crate). Between steps the player takes a point in `Last`, the moment the
recorder asks for its picture: a `WorldSnapshot` (the one suggested checks are
made from: reflected resources, counts, UI texts, widget states), the UI tree,
and the frame. Per step it also keeps the targets it looked up and where it
found them, the values it captured and the checks it ran. `trace.html` in each scenario's folder shows,
per step, the failure message, the targets, the checks, the pictures before and
after, how the snapshot changed, and the UI tree and snapshot afterwards. In
`index.html` a failed scenario's card lists its steps, each linking to its
section.

Without the recorder the same data comes from `Scenario::run_headless_traced()`
(or `run_in_traced(app, filter)`), which returns a `ScenarioTrace`:
`before(k)` and `after(k)` are the points around step `k`, and
`WorldSnapshot::changes_from` diffs two of them. A step that takes no frame (a
check, a caption) shares its world with the step before it.

`RecorderPlugins` is the render set: a headless app with the real renderer and
`bevy_ui_render`, every camera that would render to the primary window pointed
at an offscreen `Image` of the scenario's window size, and the synthetic
pointer aimed at that image. The primary window stays virtual and carries the
cursor position. The camera that would have been the default UI camera is
marked `IsDefaultUiCamera`, since Bevy never picks a camera that renders to an
image. Do not add the player or the overlay plugin yourself.

When the window changes its size or scale factor, as by a
[`Resize` or `Rescale`](input.md#resizing-and-rescaling-the-window) step, the
cameras and the pointer move to a new image of its physical size, which
`RecorderTarget` then holds. Each `frame-NNNNN.png` and
[screenshot](screenshots.md) has the size the window had at that moment. If the
sizes differ, the filmstrip and GIF show each picture unscaled in the top left
of the largest width and height, then shrink them all alike.

It needs a GPU, or lavapipe without one: `WGPU_BACKEND=vulkan` after
`sudo apt-get install -y mesa-vulkan-drivers libvulkan1`. `just test-gpu` runs
the recorder's tests on the backend wgpu picks, and `just test-gpu-headless`
forces Vulkan.
