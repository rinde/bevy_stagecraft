# A panic in the app

A panic in a system, command or observer (Bevy 0.20 sends it to the world's
`FallbackErrorHandler`) fails the step during which it happened, naming the
system and the message. The name needs Bevy's `debug` feature
([how to turn it on for tests only](../../README.md#depending-on-it));
without it the report says `<Enable the debug feature to see the name>`. The
rest of the steps are skipped and the runner goes on with the next scenario. A
panic before the run starts, such as in a `Startup`
system or the first layout, is a setup failure: no step plays and the expected
checks are listed as skipped. One in a run
while no step has started, as in a scenario with no steps, is the report's
`run_error`, and the expected checks not yet finished are listed as skipped.
In a recording, one after the last step, while its pictures
arrive, fails that step, or is the `run_error` if there is none. So does one in
a buffer map callback of the app that runs while the recorder waits for the GPU
before it drops the app; a scenario that already errored keeps its error.

The player calls [an app's own check or target](extension-points.md) itself, so
a panic there is reported as that check's or target's failure, naming it and the
message. The check counts as one that cannot run: `Not` does not turn it into a
pass, and like any failed check it does not skip the rest of the steps. A step
whose target panics fails at once, without waiting. A panic in
[an app's own action](extension-points.md#the-apps-own-actions), or in a command
it queues, fails its step, naming the action, and stops the script.

A panic directly inside a setup or view, whether a closure, an `AppSetup` or an
`AppView`, is a setup failure naming it and the message, in every runner. In the
gallery, the app's own `Startup` systems run before any scenario is picked, so a
panic there still ends the gallery; for one between runs there, see
[the gallery guide](gallery.md#a-panic-between-runs). One while
**New from empty** releases the input held down is logged as a warning, and so is
one while a selection settles, if another is made before its script starts.
While you have taken over a selection that has not started its script, each
distinct panic is logged as an error, up to 32, and held as before: **Resume
script** fails the setup with them.

The crate calls more of the app's code, and a panic directly inside it is caught too:

| Code | What a panic in it does |
| ---- | ----------------------- |
| `Recorder::new`'s closure, and the `finish` and `cleanup` of the app it built | each scenario ends as `ScenarioError::Panicked` |
| `Recorder::settle`'s closure | that scenario ends as `ScenarioError::Panicked`, unless a system panic was caught first: that is reported instead |
| `GalleryPlugin::with_reset`'s closure | the setup fails and nothing of the scenario runs; **New from empty** does not record |
| `AppSetup::capture` | a session does not start, and **Save as setup** fails |
| `AppView::current` | a session does not start |
| `AppTarget::at` | no app target is offered there, with a warning |
| `AppCheck::facts` | no facts are read, with a warning; the recording goes on |
| `Gallery::prepare_files`'s closure | the file [does not load](gallery.md#editing-scenario-files-while-the-gallery-runs), at first and on a reload |
| a describer added with `TargetDescriptions::add` | it is passed over for that target, as if it had no answer; a warning is logged once |

Apps that enable Bevy's `multi_threaded` are covered too. At most 256 apps that have played a scenario
can be alive in one process; a panic in one beyond that ends its test. How the
player catches it is in
[`player/catch.rs`](../../crates/bevy_stagecraft/src/player/catch.rs).
