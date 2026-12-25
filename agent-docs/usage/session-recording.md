# Recording a scenario from a session

Use the app by hand and save what you did as a `.ron` scenario. `SessionPlugin`
(added by `GalleryPlugin` for you) logs the real mouse, keyboard and touch input
of the primary window against a frame counter at the fixed 1/60 s, so playback is
deterministic whatever frame rate the session ran at. Start and stop with the
gallery's **Record** / **Stop recording** button (**New: empty world** starts a
recording from the app's reset state with nothing selected, **New: current
state** from the app as it is; both are `GalleryAction`s too), with
`SessionRecorder::request_start` / `request_stop` (at the next update), or
straight away with `session::start(world, name)` / `session::stop(world)`; a
command-line flag is a system that calls one of them (see the example's
`--record`).

## The overlay while a person drives the app

In an app with `SessionPlugin` and `CursorOverlayPlugin`, the checkpoint flash
and caption, the press rings, the touch marks and the trail age in real time, so
they pass as fast on a 144 Hz monitor as on a 60 Hz one. With `HeadlessPlugins`
or `RecorderPlugins`, and while a script plays, they age by one frame per update
instead. A run halted by `ScenarioPlayer::pause_before` plays no script, so they
age in real time there. The gallery [paces them itself](gallery.md).

## Resizing the window

A new size of the primary window becomes a
[`Resize`](input.md#resizing-and-rescaling-the-window) step. The sizes of one
drag of the window's edge make one step, with the last of them: sizes under
1.5 s apart (`StepOptions::idle_frames`) with nothing but mouse moves between.
Of those moves only the last is kept. A minimized window (0 x 0) writes nothing.

A change of the display's scale that keeps the logical size writes nothing:
positions in the script are logical, and a session fixes no `scale_factor`, so
no `Rescale` is written.

## What is logged

A key, mouse button or finger already down when the recording starts gets no
step, its release included, whether you or a script held it.

In the gallery, a mouse button that a script holds when **Record** or **New:
empty world** is pressed is canceled, not just released: each widget it pressed
gets `Pointer<Cancel>`, and nothing is clicked, dragged to an end or dropped.

The app can still act on that cancel, and on the release of any held key, button
or finger. So the recording starts two updates later, from the state those leave
behind, and **New: empty world** resets the app only then. Until the recording
has started, **Stop recording** and the controls that are off while recording
are refused. A **Record** that cannot capture the setup is refused at once and
releases nothing; should the capture fail only after the release, nothing is
recorded and the status line says why. `AppSetup::capture` therefore runs twice
where something was held, and the files of the first run are removed.

An `AppExit` during a recording (closing the window writes one) stops it, saves
it as a stop does and logs the path, or the error if it cannot be written; the
app then exits, so nothing can retry an unwritten one. An exit that writes no
`AppExit` (a killed process, `std::process::exit`) saves nothing. A system of
your own that writes `AppExit` in `Last` runs before `OnAppExitSystems`, or the
save may miss it.

On stop the log becomes steps: runs of moves become `Glide`s along a path
simplified with Ramer-Douglas-Peucker (3 px by default), a press and release in
place is a `Click`, a straight press, move and release is a `Drag` (`Press`,
`Glide`, `Release` if released within 2 frames of the press), a click is
named by the sturdiest target for the widget under it (a test id
`Component(..)`, then `Role(..)` with its label, then `Text(..)`, then
`Name(..)`; the same ranking as pick mode, `target_alternatives`), idle time
over 1.5 s is shortened
to a 30 frame `Wait`, idle time over 1 s before the pointer goes to a widget
(a target such as `Text(..)`) is shortened to a 10 frame `Wait`, as playback
waits for that widget to be actionable anyway, a modifier held around a key
folds into a `Tap` (followed by a `Wait` for the frames folded away), and
consecutive keys that typed text (as the keyboard reported it, so other layouts
record right), each released quickly, merge into one `Type(text: "..")`, a
letter still down when the next key is pressed included; Enter,
Tab, Backspace, Control, Alt and Super chords and held keys stay `Key`, `KeyUp`
and `Tap` steps. A step holds at most 65,535
frames, so a longer pause, glide or drag is written as several steps that play
the same total frames and path. A wheel turn counted in lines is saved in
pixels, at the app's `MouseScrollPixelsPerLine` (Bevy's default without it). The
thresholds are `StepOptions`. The app plugs in through its own reflected
types (see [The app's own setups, views and targets](extension-points.md#the-apps-own-setups-views-and-targets)):

- `AppSetup::capture` runs on start and turns the state into one of the app's
  setups, writing what it needs into the output directory (rails writes a save
  file); that is the script's `setup: App(..)`. An error stops the recording
  from starting.
- `AppView::current` names the view, the script's `view: App(..)`.
- `AppTarget::at` is offered every click that hit no widget it can name
  (rails turns ground clicks into lattice points); the rest stay
  `screen(..)`. Only a click on a widget with a role or on a text is named. A
  click on a slider or a text field that holds text, where the position
  matters, is always `screen(..)`: `AppTarget::at` is not asked. Drags and
  touches follow the same rule, and one that starts there keeps all its
  positions as `screen(..)`, wherever it ends, as do other mouse buttons
  pressed or released during it.

and through `SessionHooks`:

- `noise_filter` says which types the snapshots behind the suggested checks
  leave out (below).
- `checkpoint_key` picks the key that takes a checkpoint ([checkpoints.md](checkpoints.md)); F8 unless
  set.
- `checkpoint_names` says whether a checkpoint, and the gallery's [stop of a
  recording](#naming-a-recording), asks for a name (on unless set;
  see [Naming a checkpoint](checkpoints.md#naming-a-checkpoint)). The prompt is drawn by
  `CursorOverlayPlugin` only: an app with `SessionPlugin` and no overlay turns
  it off.

```ron
// Recorded from a session. Edit freely. ...
(
    format_version: 3,
    name: "Recording",
    window_size: (640, 360),
    setup: App(Counter(count: 0, switch: false)),
    steps: [
        MoveTo(Screen((22.5, 27.8))),
        Glide(target: Role(role: Button, label: "+1"), frames: 12),
        Click(Left),
        Wait(26),
        Click(Left),
        Wait(25),
    ],
    expect: [
        Resource(path: "Counter.0", is: Eq(2)),
        Shows("Count: 2"),
        Not(Shows("Count: 0")),
    ],
)
```

## The file's name

A recording takes a free name when it starts, `recording.ron` in the gallery.
Should a file of that name appear before the stop (**Export RON** can write
one), it is left as it is and the session goes to the next free name, which the
status line and `SavedSession::path` give.

## Naming a recording

The gallery's **Stop recording** saves the file and then asks for a name, with
the prompt a [checkpoint](checkpoints.md#naming-a-checkpoint) has, shown over
the app and in the status line. Type in either window. Enter keeps the name,
which becomes the scenario's `name`; the file keeps its own. Escape, or a blank
name, leaves it `Recording`. A mouse press, any other `GalleryAction` or an
`AppExit` keeps what has been typed. A file you edited meanwhile is left as it
is. **Retry save** asks too once the file is written, and pauses a playing script
so that it cannot type the name; pressed while another recording is on, it asks
nothing. `checkpoint_names(false)` turns this prompt off as well, and
`session::stop` asks nothing.

## When the file cannot be written

Stopping creates the output directory again if it is gone. If the file still
cannot be written (a full disk, say), the session ends and nothing of it is
lost: `session::stop` returns `SessionError::Unsaved` with the finished
`SavedSession`, and `SessionRecorder::last` holds the same error after
`request_stop`. The recorder also keeps every such session in
`SessionRecorder::unsaved`, whatever happens later. Once the cause is fixed,
`save_unsaved` writes them, to another name if a file has appeared at `path`; to
write elsewhere, `take_unsaved`, set `path` and call `SavedSession::save`, which
replaces a file there. A new session does not take their file names.

In the gallery, **Retry save** appears until all are written and then lists the
suggested checks of the newest one. The status line names every file it wrote,
also when another still cannot be written, and the log has a line for each.
The checklist names them too, above its checks, where a tick (which replaces the
status line) leaves them.
Pressed while another recording is on, it writes the files but lists no checks,
then or later.

The files the setup capture put in the output directory when the recording
started (`{stem}.<extension>`, say a save file) are kept in memory, and every
save of the session writes them first:

- Those gone from that directory are written again; existing ones are left as
  they are.
- With a `path` in another directory, they are also copied next to it under the
  same names. A different file already there is not replaced: the save fails and
  writes no copies. Another spelling of the recording's directory (absolute, or
  through a symlink) is not another directory.

The setup value is not rewritten: if it names a file by its full path, the
script still reads it from the recording's directory. A changed `path` saves
even when that directory cannot be written, with a warning.

## Suggested checks

While recording you know what should have changed; the world can propose the
checks. On start and on stop the recorder takes a `WorldSnapshot` through
reflection: the fields of every reflected resource, how many entities have
each reflected component, the texts of the app's UI nodes and the states of
the widgets they label, every reflected Bevy `State`, and the app's own
`AppCheck::facts`. `suggest_checks` turns the difference into built-in checks:

| What changed                   | Suggested check                              |
| ------------------------------ | -------------------------------------------- |
| a resource field               | `Resource(path: "Counter.0", is: Eq(1))`     |
| a component count              | `Count(with: ["Ghost"], is: Eq(2))`          |
| a state                        | `InState(state: "Mode", value: Editing)`     |
| text now shown / no longer     | `Shows("1")` / `Not(Shows("0"))`             |
| a labeled widget's state      | `Disabled(Text("Save"))`, `Not(Checked(..))`, also selected, pressed, focused, visible |
| an app fact now / no longer    | `App(CounterIs(1))` / `Not(App(CounterIs(0)))` |

Every suggestion is run against the world at the end and kept only if it
holds there. The order is fixed (resources, counts, states, texts, widgets,
facts; within each by name, field order or text), so the same recording gives
the same list on every run. The suggestions are the file's `expect` and are
also in `SavedSession::candidates`; `SavedSession::save_expect` writes the
file again with the ones you keep. In the gallery they appear as a checklist
in the Scenarios window when **Stop recording** is pressed, all ticked;
clicking one unticks it (or ticks it again) and rewrites the file with the
ticked ones as its `expect`.

A file you edited since the session last wrote it, `save` included, is not
rewritten. The status line says so and shows the check as RON, to paste in or
delete by hand. From code, `save_expect` and `save_checks` return
`SessionError::Edited`. A file that is gone is written again.

A `NoiseFilter` leaves out what moves without meaning: by default every type
of Bevy's own crates (`bevy_*`: layout such as `ComputedNode`, `Transform`
and `GlobalTransform`, picking, rendering, input, time) and of this crate.
The UI Bevy draws still counts through its texts and widget states. Change it
with `SessionHooks::new().noise_filter(NoiseFilter::default().ignore("my_game::debug::*").keep("Sprite"))`;
a pattern is a short or full type path, a name without generics, or a prefix
ending in `*`.
