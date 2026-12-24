# Determinism

A scenario must produce the same frames in every runner. So: fixed 1/60 s
steps, no wall clock (the gallery only paces playback by it), and no
`HashMap`/`HashSet` iteration where the order reaches behavior (use ordered
collections or sort first).

## Click times

Bevy's picking stamps each press and click with `Instant::now()`, not the app's
clock, and takes from those the click count (`multi_click_interval`) and
`PointerClick::duration`. Wherever the crate moves the clock, a system moves
the stamps in `PointerState` forward on every update, so that their age counts
script frames: one per update in headless and recorded runs (none in an update
that [waits for a picture](#waiting-for-a-picture)), and in the gallery the
frames its clock got (`gallery::clock`), none while paused. It rounds each
age to whole frames, so that jitter does not add up from update to update.
While the gallery leaves the app its own clock, the stamps follow real time.

Real time that passes between that system and `pointer_events` reading the clock
counts too, however busy the machine is. So a click that is within the interval
by its script age is stamped with the present, and the system keeps its age: it
takes a stall as long as the whole interval to split a double click. An older
click is stamped by its age, which a stall only makes older. A press has no
such slack, so the system runs right before `pointer_events` and takes
`CLICK_MARGIN` (8 ms) off each age, which `PointerClick::duration` gets back as
far as the stall goes. `tests/click_times.rs` plays at full speed and with a
pause in each update, and `tests/gallery/clock.rs` does the same in the gallery.

## Waiting for a picture

Only the recorder takes a `Screenshot` check's picture, and it arrives some
updates after it is asked for (4 per picture on lavapipe; do not count on the
number). So that app time is the same everywhere, a screenshot check takes one
frame in every runner: the player asks, or in a world without `Pictures` only
ends the update, and resolves the check in a later one, which also plays what
follows.

That frame is for the first poll only. A check that a `Within` polls again takes
one frame per poll: the recorder asks for the next picture in the update that
found the check pending.

Bevy advances time before the player runs, so the update that asks has had its
frame. The recorder moves the clock by nothing until the picture is there
(`stop_clock_for_picture`), clicks do not age in those updates, and the check
resolves only in an update with a running clock, where the input after it lands.

The waiting updates still run: the report's frame numbers and anything that
counts updates rather than time differ from a headless run. So does a `Within`
that waits for a screenshot to hold, which the recorder waits out and the others
skip at once.

## System order

Nor may a scenario depend on the order of systems nothing orders. Bevy 0.20
can shuffle those (`ScheduleBuildSettings::shuffle_seed`, behind Bevy's `debug`
feature, enabled for this crate's dev-dependencies only). `tests/determinism.rs`
plays a scenario headless with each of `PreUpdate`, `Update`, `PostUpdate` and
`Last` shuffled in turn, and all at once, under the fixed seeds
`SHUFFLE_SEEDS` (`tests/common`) on the single-threaded executor, and compares
reports and traces with the unshuffled run; the recorder's
`gpu_shuffling_the_order_of_unordered_systems_changes_no_recorded_frame`
compares the recorded frames. A failure names the schedule and the seed:
reproduce it with `common::shuffle(&mut app, schedule, seed)`, and fix it with
an explicit `.before`/`.after`, never by dropping the test. A new schedule the
crate adds to goes in `common::shuffled_schedules`.

Bevy's ambiguity report does not show every order that matters. Unordered
`commands` move entities between tables in either order, which changes what
order a later query gives them in, and `text_system` puts glyphs into the font
atlas in that order. A glyph elsewhere in the atlas can change a pixel, so the
recorder orders the two UI camera propagations of `bevy_ui`.
