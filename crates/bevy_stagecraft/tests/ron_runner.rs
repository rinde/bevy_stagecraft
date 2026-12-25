//! Runs the RON runner as a process: this binary starts itself, with [`DIR`] set.

#![allow(clippy::expect_used, reason = "tests may panic")]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use bevy_stagecraft::{Registry, Scenario, run_ron_tests};

const DIR: &str = "BEVY_STAGECRAFT_RON_RUNNER_DIR";

const PASSING: &str = r#"(format_version: 3, name: "passing", steps: [Wait(1)])"#;
const FAILING: &str =
    r#"(format_version: 3, name: "failing", steps: [Wait(1)], expect: [Shows("never shown")])"#;
const BROKEN: &str = "this is not a scenario";

fn main() -> ExitCode {
    if let Some(dir) = std::env::var_os(DIR) {
        return run_ron_tests(
            PathBuf::from(dir),
            &Registry::default(),
            Scenario::run_headless,
        );
    }
    a_directory_of_passing_files_succeeds();
    a_failing_file_fails_the_run();
    a_file_that_does_not_load_fails_the_run();
    a_directory_that_does_not_exist_fails_the_run();
    listing_names_the_files_without_playing_them();
    an_exact_name_plays_only_that_file();
    a_file_in_a_subfolder_is_played_under_its_path();
    a_name_filter_matches_the_path_of_a_file_in_a_subfolder();
    an_exact_path_plays_only_that_file_in_a_subfolder();
    ExitCode::SUCCESS
}

fn scratch(name: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ron_runner-{name}"))
}

fn directory(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = scratch(name);
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("a scratch directory");
    for (stem, text) in files {
        let file = dir.join(format!("{stem}.ron"));
        fs::create_dir_all(file.parent().expect("a folder")).expect("a folder");
        fs::write(file, text).expect("writes");
    }
    dir
}

struct Run {
    code: Option<i32>,
    out: String,
    err: String,
}

fn run(dir: &Path, args: &[&str]) -> Run {
    let output = Command::new(std::env::current_exe().expect("this binary"))
        .args(args)
        .env(DIR, dir)
        .env_remove("RIN_SCENARIO_TAGS")
        .output()
        .expect("starts");
    Run {
        code: output.status.code(),
        out: String::from_utf8(output.stdout).expect("text"),
        err: String::from_utf8(output.stderr).expect("text"),
    }
}

#[track_caller]
fn assert_run(run: &Run, code: i32, lines: &[&str]) {
    let Run { out, err, .. } = run;
    assert_eq!(run.code, Some(code), "stdout:\n{out}\nstderr:\n{err}");
    for line in lines {
        assert!(out.contains(line), "missing {line:?} in\n{out}");
    }
}

fn a_directory_of_passing_files_succeeds() {
    let dir = directory("passing", &[("passing", PASSING)]);
    assert_run(
        &run(&dir, &[]),
        0,
        &["test passing ... ok", "test result: ok. 1 passed; 0 failed"],
    );
}

fn a_failing_file_fails_the_run() {
    let dir = directory("failing", &[("passing", PASSING), ("failing", FAILING)]);
    assert_run(
        &run(&dir, &[]),
        1,
        &[
            "test passing ... ok",
            "test failing ... FAILED",
            "never shown",
            "test result: FAILED. 1 passed; 1 failed",
        ],
    );
}

fn a_file_that_does_not_load_fails_the_run() {
    let dir = directory("broken", &[("broken", BROKEN)]);
    assert_run(
        &run(&dir, &[]),
        1,
        &[
            "test broken ... FAILED",
            "---- broken (",
            "test result: FAILED. 0 passed; 1 failed",
        ],
    );
}

fn a_directory_that_does_not_exist_fails_the_run() {
    let dir = scratch("nothing_here");
    let result = run(&dir, &[]);
    assert_run(&result, 1, &[]);
    assert!(result.out.is_empty(), "{}", result.out);
    assert!(result.err.contains("nothing_here"), "{}", result.err);
}

fn listing_names_the_files_without_playing_them() {
    let dir = directory("list", &[("failing", FAILING), ("broken", BROKEN)]);
    let result = run(&dir, &["--list"]);
    assert_run(&result, 0, &[]);
    assert_eq!(
        result.out, "broken: test\nfailing: test\n\n2 tests, 0 benchmarks\n",
        "{}",
        result.err
    );
}

fn an_exact_name_plays_only_that_file() {
    let dir = directory("exact", &[("passing", PASSING), ("passing_too", FAILING)]);
    let result = run(&dir, &["--exact", "passing"]);
    assert_run(&result, 0, &["running 1 test\n", "test passing ... ok"]);
    assert!(!result.out.contains("passing_too"), "{}", result.out);
}

fn a_file_in_a_subfolder_is_played_under_its_path() {
    let dir = directory("subfolder", &[("shop/cart/buy", FAILING)]);
    assert_run(
        &run(&dir, &[]),
        1,
        &[
            "running 1 test\n",
            "test shop/cart/buy ... FAILED",
            "---- shop/cart/buy (",
        ],
    );
}

fn a_name_filter_matches_the_path_of_a_file_in_a_subfolder() {
    let dir = directory(
        "subfolder_filter",
        &[("shop/buy", PASSING), ("bank/buy", FAILING)],
    );
    let result = run(&dir, &["shop/"]);
    assert_run(&result, 0, &["running 1 test\n", "test shop/buy ... ok"]);
}

fn an_exact_path_plays_only_that_file_in_a_subfolder() {
    let dir = directory(
        "subfolder_exact",
        &[
            ("buy", FAILING),
            ("shop/buy", PASSING),
            ("shop/buy_too", FAILING),
        ],
    );
    let result = run(&dir, &["--exact", "shop/buy"]);
    assert_run(&result, 0, &["running 1 test\n", "test shop/buy ... ok"]);
}
