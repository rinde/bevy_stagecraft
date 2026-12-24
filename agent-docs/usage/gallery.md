# The gallery (feature `gallery`)

Watch scenarios play in a real app, in a loop. `GalleryPlugin` goes into an
ordinary windowed app (for example `DefaultPlugins`) next to the app's own
plugins. The app under test runs untouched in the primary window; a second OS
window, **Scenarios**, with its own UI camera, holds the catalog (grouped,
with descriptions and each entry's last result), play and pause, step one
frame, step to the next step, restart, speed (1/4x, 1/2x, 1x, 2x), loop on and
off, **Take over**, **Export RON**, **Save as setup**, **Record**, **New: empty world** / **New: current state**, **Pick**, the live list of
the selected scenario's checks, and its steps (see below). Space plays and pauses, Right steps a frame, Down steps to the next
step and Left restarts, read from the Scenarios window only.
A button that is on has a light border: the selected scenario, variant, tag, tab and speed, a
ticked check, and Play, Loop, Record or another button whose mode is on.
A name that several entries have is followed, wherever the gallery writes it (catalog, status line,
details panel, run-all log), by the entry's path below its watched directory (`shop/buy.ron`), where
it has a file. Where groups still share that, as for `buy.ron` in two watched directories, all but
the catalog, which has group headings, add the group title: `buy (buy.ron) in "Bank"`.
With loop on a finished run stays for a second before it starts again (`with_loop_pause`), and with
loop off it stays finished and Play runs it again. **Pick** pauses the script, or a jump on its way.
A control that is refused (a file that does not load, Restart with nothing selected, Record when the setup cannot be captured) keeps the trace, the suggested checks and what the script holds.

`Scenario::run_in` does not play on an app with `GalleryPlugin`, which advances the player itself:
it runs nothing and reports a failed setup that says so. A [`Recorder`](recording.md) refuses
such an app too.

The **Filter** field limits the catalog to the entries whose name, description, group title or path below the watched directory contains
every word typed, ignoring case.
A group with no entry left is hidden. Click the field to type.
Backspace deletes, and Enter, Escape or a click elsewhere in the window ends typing.
While the field has focus the keys are the field's, not the shortcuts.
Typing changes what the catalog shows, and so what the next **Run all** plays.

`GalleryPlugin::with_filter("text")` starts with the field set to `text`. One match is
selected and plays at once; several are listed with nothing selected; none warns and
shows an empty list. With `.with_run_all()` the run plays only the matches and leaves the
others out of the report.

**Run all** and **Run failed**, at the top of the window, play scenarios one after another, each
once, in every variant. **Run all** plays the ones listed, so the filter and the tag apply. **Run
failed** plays the listed ones whose last finished run failed; editing a file does not take it off
that list. The status line shows the progress and totals, such as `Run all: 12 of 40, 2 failed`.
Skipped scenarios and files that do not load are counted, and changed files are read after the run;
restarting the selected one for its new file keeps the totals.
Choosing a scenario or a variant, pausing, stepping, restarting, a jump, **Take over**, **Pick** or
recording stops the run; its totals stay until the next of these. Choosing a file that does not load
stops a running one too, but leaves the totals of one already stopped or done. At the end the window stays open, paused on the last scenario played, whether loop is on or not. These
runs are not traced.

A list mark is for the variant shown; with several variants, an entry also names each variant it
failed in (`Failed in: large`). At the end of a run the gallery goes back to the variant you had
chosen: if the last one played was in another, it sets the scenario up again, paused before its
first step. A scenario you choose during a run, or while its totals are up, plays in your variant,
and a run started then goes back to it. Once the totals are gone, the variant shown is yours.

`GalleryPlugin::with_recording_only()` opens the window at `RECORDING_WINDOW_SIZE` (360x240) with
only the Record / Stop recording button (and Retry save after a failed write) and the status line,
to sit beside the app while recording.

The window's height is shared between the catalog and the details panel: half each, unless one needs less than that, when the other gets the rest, and neither gets under a fifth.

The list of steps scrolls along with the step that plays. Once you turn the wheel over it, it stays
where you put it until the scenario starts again (a restart, a jump, the next loop); it also holds
still while you press a mouse button in the window. The list of scenarios scrolls just far enough to
show a newly selected one, so **Run all** stays in view. The Trace tab has **Follow** instead.

```rust,ignore
App::new()
    .add_plugins(DefaultPlugins)
    .add_plugins(
        GalleryPlugin::new(
            Gallery::new().group("Counter", [GalleryEntry::new(scenario).described("Press +1")]),
        )
        .with_reset(|world| { /* despawn the app's UI, reset its resources */ }),
    )
    .run();
```

Clicking a step in the selected scenario's list jumps to it: the gallery
restarts the scenario, plays it up to the start of that step with nothing
stored, and pauses, so the live app can be inspected (use **Take over**, or
play on). It plays one script frame per update however the speed is set, and
lands on the same frame and world as a straight run reaches before that step,
which is the point `ScenarioTrace::before` reports. A jump is refused while
recording. The status line names the step that failed when one did on the way,
and drops what it said about the jump once playback goes on. The Trace tab looks
at the step jumped to, or at the failed one if that failure ended the run.

The details panel has two tabs, **Scenario** and **Trace**. The Scenario tab
lists the selected scenario's checks and steps, and marks them as the run goes;
with nothing selected it says so. When a setup fails, a scenario is refused or
the app panics outside any step, the reason heads the panel, worded as in
`ScenarioReport::failures` (`setup: ...`, `run: ...`). Runs in the gallery
are traced (a run of several is not), and the Trace tab shows what the run did step by
step, the same description as `trace.html` in a recording: the failure, what
each target resolved to, each check, what changed in the world's state, and the
UI tree before or after the step (**Before** / **After**). **Follow** keeps it
on the step the script is at, then on the first failing step once the run is
over; clicking a step in its list looks at that one instead, and **Jump to the
start of it** is the jump above. The trace of a finished run is kept across
jumps until another scenario is picked or the scenario restarts.

The trace holds every type, and the Trace tab leaves out of its *changes* what
a `NoiseFilter` does, applied when it draws them. It starts with the filter set
in `SessionHooks::noise_filter` (`GalleryPlugin::with_session_hooks`), by
default `NoiseFilter::default()`. A **Hide** button on a change line leaves out
that type (its full type path), the **Hidden by the filter** count says how
much is left out and **List** shows it, each with a **Show** button;
**App default** and **Everything** switch the whole filter. The line at the end,
**As code**, is the filter in force as Rust (`NoiseFilter::to_code`) to paste
into `SessionHooks::noise_filter`. The override lasts for the gallery session
and every scenario, and changes the Trace tab only, not `trace.html`, the checks
a recording suggests, or pick mode.

Picking a scenario calls the app's reset hook, then the scenario's setup and
view (when a setup fails, the run fails with every step and expected check
skipped), resizes the primary window to the scenario's window size and plays
it with the cursor overlay. A run that
[resized or rescaled](input.md#resizing-and-rescaling-the-window) the window
leaves it so until the next pick, which puts it back. The mouse pointer
also leaves what it was over, so an entity the reset keeps gets its
`PointerOut`. The reset hook must only put the app's own state back:
it must not despawn the gallery's, the overlay's or the Scenarios window's
entities. Everything the gallery spawns carries `NotUnderTest`, which target
lookups, `Probe::count` and `Probe::has_text` skip, so a script that clicks
"Reset" never finds a gallery button.

While a scenario plays the script owns the primary window: the real mouse,
keyboard and touch messages aimed at it are removed before Bevy reads them,
Bevy's own mouse picking is off, and the script's cursor position is put on the
window for each update and the real one put back afterwards (so the operating
system's pointer is never moved; an app reading `Window::cursor_position` in
`First` or `Last` sees the real one). The Scenarios window keeps working: its
mouse drives a pointer of its own. A click in it leaves the app's keyboard focus and
focus ring (`InputFocusVisible`) as they were.
The app's clock follows the script, as in the other runners: each script frame
an update plays moves it 1/60 s, so a paused script stops the app's time,
timers and animations.

Playback keeps the same pace on every monitor: the script plays 60 frames for
each second of real time, times the speed, so an update may play none. An update
never plays more than one frame, or two at 2x, so a slow machine plays slowly
rather than skipping, and time lost in a pause or a long update is not caught up.
The pace comes from the wall clock, whatever the app's `TimeUpdateStrategy` says.
Stepping and jumping do not depend on time.

The overlay's press rings, touch marks and trail age with the script frames, so they look as in a
recording at any speed, and stand still while the script is paused. Where no script moves (a
finished run, **Take over**, recording), they go by real time, as the loop pause and the
checkpoint flash and caption always do.

At 2x an update plays two frames only where both are known before it starts and
only wait or move the mouse: two of one step, or the last of a step and that of a
later one-frame `Wait` or `MoveBurst` step with nothing but captions between. A
press, release, touch, scroll or key gets an update of its own, as does the
first frame of a step that reads the app, so on a 60 Hz monitor such stretches
play slower than double. Two steps that share an update also share their changes
in the Trace tab.
While you have taken over, while recording
and between runs the app runs on its own `TimeUpdateStrategy`. With the default,
`Automatic`, the first update back gets the real time since the update before
it, and `Time<Real>::first_update` moves.

**Take over** pauses the script and hands
the window back and lifts any finger the script still holds down (as a
cancel); **Resume script** carries on. Scripted touch plays in the primary
window the same way: real touch to it is removed, the step list, the Trace tab
and run-all list the touch steps, and the overlay shows the fingers. Touch input
to the Scenarios window does not work during playback.

Try it with `cargo run --example gallery --features gallery` (needs a display).

## An app that quits

Once a scenario is selected, the gallery ignores the app's `AppExit::Success` (a Quit button) and logs that it did, as the headless runner plays on.
That lasts until **Take over** or **Record**, whether or not the script is still moving: also while it is paused or finished, or the scenario is skipped.
**Resume script** ignores it again, and a run-all ignores it throughout. A closed window or an `AppExit` with an error
still ends the gallery, and after **Take over** so does the app's own exit.

Order a system of your own that writes `AppExit` in `Last` before
`bevy::window::ExitSystems`. Otherwise the gallery may see the exit too late to
ignore it: it closes, and a run-all fails with its summary.

## A panic between runs

A gallery goes on updating after a run, and a system that the scenario set off
may keep panicking. Between runs, from the first one on, the app's own error
handler gets every error, panics and returned `Err`s included, as it would
without the gallery. Where it panics, as Bevy's default does for severity
`Panic`, the gallery catches that: each distinct one is logged as an error, up
to 32 until the next selection, and changes no result or report. The next
selection runs the reset hook; a system still panicking after that fails that
scenario's setup. See
[a panic in the app](panics.md) for one during a run.

## Export RON

**Export RON** writes the selected scenario into the export directory (`with_export_dir`)
under its name, and never replaces a file: a taken name becomes `{name}-2.ron`, and so on.
The status line shows the file. Nothing is written when one of those files already holds
exactly this scenario, even past a gap in the numbers. Nor is it when the entry was loaded
from the export directory or a subfolder of it, its file still loads and **Pick** has added
no check to it since.

## Editing scenario files while the gallery runs

`Gallery::directory(name, dir, &registry)` adds a group of the `.ron` scenarios
in a directory and its subfolders (not `*.scene.ron`; which folders are looked
in is as for [`run_ron_tests`](ron-format.md)) and watches them, as
Playwright's UI mode does. When a file is saved the gallery reads it again,
replaces its entry, and restarts the scenario if it is the selected one, so an
edited check shows its new result without restarting the app. A new file is
added to the group, also one in a new subfolder, and announced in the status
line unless the gallery wrote it itself. A file that fails to load (a
syntax error, an unknown type, a [panic](panics.md) in the closure below)
shows why under its catalog entry and in the status line, and the last version
that loaded keeps working; a file
that never loaded has an entry, named by its path below the directory, that
cannot be played (and fails **Run all**). A deleted file keeps its entry,
marked "The file is gone". Use `Gallery::prepare_files(|scenario| ..)`, set
before the directory, for what the gallery does to every scenario it reads,
such as `window_size`, so a reload gives the same result as the first load.

Files are looked at every `WATCH_INTERVAL` (30) updates by modification time
and size, with no extra dependency; this is part of feature `gallery` only.
Changes made in the gallery (a check added by **Pick**) live in the catalog
until the file is read again, so **Export RON** them first.

To run the whole catalog unattended (run-all), add `.with_run_all()` to the plugin
(the example does so with `--run-all`; `just gallery-test` is the one command).
Every entry is reset, set up and played once, in order, with the controls off.
A failing scenario does not stop the rest. At the end the outcome is logged
(a `PASS` or `FAIL` line per scenario, the failed steps and checks under each
failure, then a closing list of the failed scenarios), kept in the `GalleryRunReport` resource, and the app exits, closing
both windows. `App::run` returns the `AppExit`, so a `main` that returns it gives
a non-zero exit code on failure. Run-all fails with `AppExit::error()` when:

- a scenario fails, its setup fails, or its file does not load;
- there is nothing to play: the gallery has no scenarios (a missing or unreadable
  directory adds none), or none matches both the filter and the tag;
- the run ends before its last scenario: either window is closed (closing one at
  any other time is a success), or the app exits with an error, as Bevy does on
  Ctrl+C in the terminal (code 130, which is kept). The summary is still logged,
  and lists the unfinished and unplayed scenarios as failed.

Scenarios skipped on purpose, by annotation or variant, do not fail the run, even
when that is all of them. A directory that cannot be read is logged, but does not
fail a run that has other scenarios to play.

The gallery feature turns on the windowing backends and the renderer that draws
UI into a window, which a library test never needs.
