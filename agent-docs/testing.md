# Testing

- Test names are sentences stating the claim, for example
  `clicking_a_disabled_button_does_nothing`.
- Tests drive a plain Bevy UI, never a game.
- `crates/app_features` tests the crate with `multi_threaded` and without
  `debug`, as an app would have it. Test it only with `-p`, and exclude it from
  `--workspace` test runs: packages that are built together share features.
- Helpers that more than one test binary needs go in `tests/common`; the shared
  `App*` types are in `tests/app_types`, apart, so that a binary with its own can
  still use the helpers.
- A scratch directory in the system temp directory comes from `TestDir`
  (`src/test_dir.rs`; `tests/common` includes it), which removes it on drop.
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

## Mutation testing

`just mutants <files or folders>` runs [cargo-mutants](https://mutants.rs)
(`cargo install cargo-mutants`) with every feature: it changes the code one
place at a time and reports the changes no test notices. It is not in `just ci`,
as it builds and tests once per change.

Run it on a module whose results you want checked: one you added or rewrote, or
one a bug got through. Line coverage does not show this. A folder leaves out the
module's root file beside it, so name that too (`src/targets src/targets.rs`).

- It works on a copy of the repository, which it first builds from scratch.
  `--in-place` mutates your checkout instead and reuses its build; edit nothing
  meanwhile. A large module takes hours.
- Flags after the paths go to cargo-mutants. A first pass over the unit tests
  and the test files nearest the module is much faster; a second with
  `--iterate` and no `--test` then tries only what survived against all tests:

  ```sh
  just mutants crates/bevy_stagecraft/src/targets --in-place --cargo-arg=--lib --cargo-arg=--test=locators
  just mutants crates/bevy_stagecraft/src/targets --in-place --iterate
  ```

- A survivor in `mutants.out/missed.txt` needs a test if the change would give a
  user a wrong result, message or file. If not, say why in the PR.
- Every mutant runs in the same build directory. A test that passes only when
  an earlier run left nothing behind would fail after one mutant and count all
  later ones as caught: take scratch paths from `common::dir` or `TestDir`.
- GPU tests are ignored there, so code only they check survives.
