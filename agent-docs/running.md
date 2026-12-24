# Running things

`just` is the entry point; the plain-cargo equivalents are below.

| Recipe             | What it does                                    | Plain cargo                                                                       |
| ------------------ | ----------------------------------------------- | --------------------------------------------------------------------------------- |
| `just build`       | Build everything                                | `cargo build --workspace --all-targets --all-features`                            |
| `just check`       | Type-check everything                           | `cargo check --workspace --all-targets --all-features`                            |
| `just check-targets` | Type-check macOS and Windows, every feature; adds the two rustup targets | `CARGO_FEATURE_PURE=1 CARGO_FEATURE_NO_NEON=1 cargo check ... --all-features --target ...` |
| `just test`        | Unit, integration and doc tests                 | `cargo test --workspace --exclude app_features --all-targets --all-features`, `--doc`, `-p app_features` |
| `just quick`       | Tests, Bevy linked dynamically                  | `cargo test --workspace --exclude app_features --all-features --features bevy/dynamic_linking` |
| `just lint`        | Format check, clippy, rustdoc, warnings denied  | `cargo fmt --all -- --check`, `cargo clippy ... -- -D warnings`, `cargo doc ...`  |
| `just fmt`         | Format in place                                 | `cargo fmt --all`                                                                 |
| `just doc`         | Rustdoc, warnings denied                        | `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps --document-private-items` |
| `just features`    | Clippy on no, `record` and `gallery` features, check on all | `cargo clippy --workspace --all-targets [feature flags] -- -D warnings`, `cargo check ...` |
| `just unused-deps` | Fail on unused dependencies                     | `cargo machete --with-metadata`                                                   |
| `just deny`        | Licenses, advisories, bans                      | `cargo deny check`                                                                |
| `just test-gpu`    | Tests needing a GPU, on the backend wgpu picks (needs a display) | `cargo test --workspace --exclude app_features --features record gpu -- --include-ignored` |
| `just test-gpu-headless` | The same on a software GPU (lavapipe), forcing Vulkan | `WGPU_BACKEND=vulkan cargo test --workspace --exclude app_features --features record gpu -- --include-ignored` |
| `just gallery-test` | Play every gallery scenario in a window; non-zero on failure (needs a display, not in `ci`) | `cargo run -p bevy_stagecraft --example gallery --features gallery -- --run-all` |
| `just gallery-test-headless` | The same on a virtual display and lavapipe (not in `ci`) | `WGPU_BACKEND=vulkan xvfb-run -a -s "-screen 0 1700x1000x24" just gallery-test` |
| `just docs`        | Docs size budgets and links (part of `test`)    | `cargo test -p bevy_stagecraft --test docs`                                       |
| `just mutants <paths>` | Mutation-test files or folders ([testing.md](testing.md#mutation-testing)); not in `ci` | `cargo mutants --all-features -f <file>` |
| `just ci`          | Everything CI runs                              | all of the above except `quick`, `mutants` and the `test-gpu` and `gallery-test` recipes |

`just test-gpu-headless` needs a Vulkan driver. On a machine without a GPU, install
lavapipe: `sudo apt-get install -y mesa-vulkan-drivers libvulkan1`.
`just gallery-test-headless` also needs `xvfb libxkbcommon-x11-0`. Linux builds also
need `libwayland-dev libx11-dev libxkbcommon-dev`. CI's `gpu` job installs all of
these packages and runs both recipes.

`.claude/hooks/session-start.sh` sets all of this up for cloud sessions; it is
registered as a `SessionStart` hook in `.claude/settings.json`, for new and
resumed sessions only (not after `/clear` or a compaction). It installs the
pinned toolchain (with `rustfmt` and `clippy`), `just`, `cargo-machete` and
`cargo-deny` (prebuilt via `cargo-binstall`), lavapipe, the virtual display and
the Linux build libraries, and warms the build cache in the background. It is
idempotent and does nothing outside cloud sessions. Run it by hand with
`.claude/hooks/session-start.sh --force` (this also waits for the cache warm-up).

## Quick rebuilds

`just quick` is for the edit and test loop. It links Bevy as one shared library,
so a test binary relinks much faster and is much smaller. The first run is slow,
because Bevy is built once more. Filters and flags are those of `cargo test`:
`just quick <name>`, `just quick --test <binary>`, `just quick -- --nocapture`.
It sets the library path for the run, and leaves out `app_features`.

The `bevy/dynamic_linking` feature stays on the command line. In a `Cargo.toml`
it would reach dependents. `just ci` does not use it.

Doc tests need the toolchain's library directory on the loader path, or they fail to
load `libstd`. On macOS the variable is `DYLD_FALLBACK_LIBRARY_PATH`.

## Disk use

`just ci` builds about 90 test binaries. With full debuginfo each was roughly
1.5 GB, which filled a 250 GB volume ("No space left on device").
The workspace `Cargo.toml` therefore sets, for the dev profile (which the
test profile inherits):

- `debug = "line-tables-only"` for our own crates: panics and backtraces keep
  file and line, but a debugger cannot inspect variables;
- `debug = false` for dependencies: their frames show symbol names only.

No environment variable is needed locally or in CI. To debug with variables,
override per run: `CARGO_PROFILE_DEV_DEBUG=2 cargo test -p bevy_stagecraft
--test <name>`, preferably for one test binary. `cargo clean` frees the rest.

The integration tests are not merged into fewer binaries. Several declare their
own `App*` types, and an app may have only one type per extension point, so two
of them in one binary would be a load error. Merging would also save little once
debuginfo is trimmed, and would slow incremental builds.
