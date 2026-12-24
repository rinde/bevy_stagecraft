# Testing

- Test names are sentences stating the claim, for example
  `clicking_a_disabled_button_does_nothing`.
- Tests drive a plain Bevy UI, never a game.
- `crates/app_features` tests the crate with `multi_threaded` and without
  `debug`, as an app would have it. Test it only with `-p`, and exclude it from
  `--workspace` test runs: packages that are built together share features.
- Helpers that more than one test binary needs go in `tests/common`; the shared
  `App*` types are in `tests/app_types`, apart, so that a binary with its own can
  still use the helpers. Unit tests take their scratch directories from `TestDir`
  (`src/test_dir.rs`).
- RON round trips of script fields and variants are in `src/round_trip.rs`: give
  a new one its sample there instead of writing another round-trip test.
- A kind of input the session recorder handles has a test that records it,
  replays the file in a new app and compares how both end up, not only the steps
  written: see `tests/replay.rs`.
- GPU tests have `gpu` in their name, need feature `record`, are `#[ignore]`d,
  and run only via `just test-gpu` or `just test-gpu-headless` (which pass
  `--include-ignored`; CI's `gpu` job runs the latter, on lavapipe). `just test` must pass on a machine without a
  GPU.
- Look at what the recorder renders: the PNGs of a GPU test land in
  `target/tmp/` (`recorder-*`). Anything drawn with text should be viewed once;
  a glyph the bundled font lacks renders as an empty box and no assertion
  notices.
- Bevy test binaries are large; see "Disk use" in
  [running.md](running.md) for how the profiles keep them small.

