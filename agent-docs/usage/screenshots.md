# Screenshot checks (feature `record`)

```ron
Check(Screenshot(name: "home")),
Check(Screenshot(name: "toolbar", of: Name("Toolbar"), tolerance: (color: 4, pixels: 0.01))),
```

`Check::screenshot("home")` and `Check::screenshot_of("toolbar", target)` (with
`.with_tolerance(Tolerance::default().with_color(4).with_pixels(0.01))`)
compare the frame, or the rectangle the target's node covers (as far as its
camera's viewport shows it), with the
baseline `<base dir>/<scenario name as a slug>/<name>.png`. The base directory
is the one set with `Scenario::with_base_dir`, and for a `.ron` file the
directory the file is in. A pixel differs when a channel is further than
`color` (default 2, of 255) from the baseline's; the check fails when more
than the share `pixels` (default 0, so none) of the pixels differ.

- Names that make the same slug (`A B` and `A-B`, or a variant label such as
  `Home [dark mode]` and `Home [dark-mode]`) would share a directory, so each
  directory records the exact scenario name that owns it in `.scenario` (commit
  it with the baselines). Another name finds it taken and its screenshot checks
  are broken, naming both: rename one of them. A scenario renamed only in
  capitals, spaces or punctuation is refused the same way, also when updating:
  write its new name into that `.scenario` file, and its baselines are used as
  they are. Migration: baselines made before
  this have no `.scenario` file; the first scenario to use the directory adopts
  it, so nothing moves, but if two scenarios were already sharing one, give them
  distinct names and move or regenerate the baselines
  (`RIN_UPDATE_SNAPSHOTS=1`).
- In one `Recorder` run, two or more scenarios with the same name, the same
  base directory and a `Screenshot` check would share baselines: their
  screenshot checks are broken, and no baseline is read or written, also when
  updating. The message counts them and names their groups. Scenarios without a
  `Screenshot` may share a name.
- A missing baseline fails the first time, inside `Within` and `Any` too, and
  is written (but see `Not` below), for you to look at, commit and run again.
  Later checks of that name in the same run fail too, and the report keeps it
  as new.
- A baseline written inside `Within(n, ..)` (missing, or being updated) is the
  picture of the last frame of the wait: the check is not asked before then, so
  such a run takes all `n` frames even if it would have held earlier. To
  picture something that goes away again, wait for it in a check of its own
  and put the screenshot after, outside `Within`.
- On a mismatch the picture taken (`<name>.actual.png`) and one of what
  differs (`<name>.diff.png`, differing pixels magenta, the rest dimmed) are
  written in `.diagnostics/` inside the baseline directory (a name may not
  start with `.`, so they can never be or overwrite a baseline, even for checks
  called `home` and `home.actual`). Migration:
  versions before this wrote them beside the baselines as `<name>.actual.png`
  and `<name>.diff.png`; those files are never read, changed or deleted now,
  because one may be a baseline. Delete the stale ones by hand (and ignore
  `.diagnostics/` in version control).
- `index.html` shows the baseline, the picture taken and what differs side by
  side, each linking to the full-size file, with how many pixels differ and the
  tolerance. If the sizes differ there is no picture of what differs, and the
  two sizes are given instead. A new baseline is shown alone.
- A difference in a check that passes, such as an unmet alternative of `Any`,
  is not listed as a mismatch and writes no pictures. Neither is one that
  `Within` waits out.
- Once a check of a name has failed on a mismatch, a later check of that name
  in the same run passes or fails as usual, but the report and the pictures
  stay those of the mismatch, and the message of a later mismatch names no
  picture file. Two mismatches in one check that read exactly the same, as in
  `Any` of one screenshot twice, both keep the names of the first's files.
- `RIN_UPDATE_SNAPSHOTS=1` (or inserting `ScreenshotSettings { update: true }`)
  rewrites every baseline with the picture taken, and the check passes. The
  report has `Updated` for a rewritten baseline, `Created` for one that was not
  there.
- A `Screenshot` anywhere inside `Not` never writes a baseline: it is compared
  with the file on disk, also when updating, and fails if there is none. An
  update run does not list that comparison in the report. A difference under
  one `Not` (or any odd number) is what the check asks for: it is not listed as
  a mismatch and writes no pictures.
- The overlay (cursor, caption, pick outlines) is hidden from the picture.
- A screenshot check takes one frame in every runner, so count it between two
  inputs that must be close, such as a double click. While the recorder waits
  for the picture the app's clock stands still and clicks do not age, but the
  app still updates: what counts updates rather than time sees more of them
  than in a headless run. A `Within` that polls the check again takes one frame
  per poll, not one more for each picture. One that waits for the screenshot
  itself to hold passes that time in the recorder only: a headless run skips it.

Pixels need the renderer, so only the recorder (feature `record`: the
`Recorder`, or `Scenario::run_in` on an app with `RecorderPlugins`) takes
them. In a plain headless run, in the gallery or anywhere else the check is
**skipped**: it is recorded as `Outcome::Skipped`, which does not fail the
scenario (`ScenarioReport::passed` only counts failed checks), and nothing is
written.

Render the baselines on the same kind of GPU as the one that checks them: CI's
`gpu` job uses lavapipe (software Vulkan), so baselines made there are the
reference. A local GPU draws edges and text a little differently; use
`just test-gpu-headless` (lavapipe) to compare, or loosen the tolerance. Text
depends on the font and the driver, so give a picture with text a tolerance.
