//! Call [`run_ron_tests`] from the `main` of a `harness = false` test target:
//!
//! ```toml
//! [[test]]
//! name = "ron_scenarios"
//! harness = false
//! ```
//!
//! ```ignore
//! fn main() -> std::process::ExitCode {
//!     bevy_stagecraft::run_ron_tests("tests/scenarios", &registry(), |scenario| {
//!         let mut app = scenario.headless_app();
//!         registry().install(app.world_mut());
//!         scenario.run_in(&mut app)
//!     })
//! }
//! ```

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

use crate::{
    annotation::{Disabled, TagFilter},
    player::{ScenarioReport, ScenarioStatus},
    save::is_scene_file,
    scenario::Scenario,
    script::{LoadError, Registry},
    variant::{Variant, repeated_name, repeated_name_text},
};

#[derive(Debug, Clone, PartialEq)]
pub enum FileOutcome {
    /// `Err` is why it did not load, or why the variant refused it.
    Ran(Result<ScenarioReport, LoadError>),
    Skipped,
    Disabled(Disabled),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileResult {
    pub name: String,
    pub variant: String,
    pub path: PathBuf,
    pub outcome: FileOutcome,
    pub should_fail: Option<String>,
}

impl FileResult {
    /// A skipped file counts as passed.
    #[must_use]
    pub fn passed(&self) -> bool {
        match &self.outcome {
            FileOutcome::Skipped | FileOutcome::Disabled(_) => true,
            FileOutcome::Ran(Ok(report)) => report.status(self.should_fail.is_some()).is_success(),
            FileOutcome::Ran(Err(_)) => false,
        }
    }

    #[must_use]
    pub const fn skipped(&self) -> bool {
        matches!(self.outcome, FileOutcome::Skipped)
    }

    #[must_use]
    pub const fn ignored(&self) -> bool {
        matches!(self.outcome, FileOutcome::Disabled(_))
    }

    #[must_use]
    pub const fn disabled(&self) -> Option<&Disabled> {
        match &self.outcome {
            FileOutcome::Disabled(disabled) => Some(disabled),
            _ => None,
        }
    }

    #[must_use]
    pub fn failed_as_expected(&self) -> bool {
        matches!(&self.outcome, FileOutcome::Ran(Ok(report))
            if report.status(self.should_fail.is_some()) == ScenarioStatus::FailedAsExpected)
    }

    #[must_use]
    pub fn failures(&self) -> Vec<String> {
        match &self.outcome {
            FileOutcome::Skipped | FileOutcome::Disabled(_) => Vec::new(),
            FileOutcome::Ran(Ok(report)) => report.failure_lines(self.should_fail.as_deref()),
            FileOutcome::Ran(Err(error)) => vec![error.to_string()],
        }
    }
}

/// Looks in subfolders too, sorted by path, but not in a folder whose name starts
/// with a dot or one behind a symbolic link. Skips `*.scene.ron`: saved worlds
/// are setups, not scenarios.
///
/// # Errors
///
/// [`LoadError::Io`] if the directory or one of those subfolders cannot be read.
pub fn ron_files(dir: impl AsRef<Path>) -> Result<Vec<PathBuf>, LoadError> {
    let mut files = Vec::new();
    let mut folders = vec![dir.as_ref().to_path_buf()];
    while let Some(folder) = folders.pop() {
        let io = |error: std::io::Error| LoadError::Io {
            path: folder.display().to_string(),
            message: error.to_string(),
        };
        for entry in fs::read_dir(&folder).map_err(io)? {
            let entry = entry.map_err(io)?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let path = entry.path();
            // `file_type` does not follow a symbolic link; `path.is_dir()` would.
            if entry.file_type().map_err(io)?.is_dir() {
                if !name.starts_with('.') {
                    folders.push(path);
                }
            } else if path.extension().is_some_and(|extension| extension == "ron")
                && !is_scene_file(&name)
            {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// The path below `dir` without the extension, with `/` on every platform.
pub(crate) fn name_below(dir: &Path, path: &Path) -> String {
    path_below(dir, &path.with_extension(""))
}

pub(crate) fn path_below(dir: &Path, path: &Path) -> String {
    let below = path.strip_prefix(dir).unwrap_or(path);
    let parts: Vec<_> = below
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

/// A setup that names a file looks for it next to this one.
///
/// # Errors
///
/// [`LoadError`] if it cannot be read or does not load.
pub fn load_ron_file(path: impl AsRef<Path>, registry: &Registry) -> Result<Scenario, LoadError> {
    let path = path.as_ref();
    let text = fs::read_to_string(path).map_err(|error| LoadError::Io {
        path: path.display().to_string(),
        message: error.to_string(),
    })?;
    let scenario = Scenario::from_ron_with(&text, registry)?;
    Ok(match path.parent() {
        Some(dir) => scenario.with_base_dir(dir),
        None => scenario,
    })
}

/// Plays the default variant only.
///
/// # Errors
///
/// [`LoadError::Io`] if the directory cannot be read. A file that does not
/// load is a failed [`FileResult`], not an error here.
pub fn run_ron_files(
    dir: impl AsRef<Path>,
    registry: &Registry,
    filter: &str,
    run: impl FnMut(&Scenario) -> ScenarioReport,
) -> Result<Vec<FileResult>, LoadError> {
    run_ron_variants(dir, registry, filter, &[Variant::default()], run)
}

/// Include [`Variant::default`] to play the file as written too. A file that
/// names the variants it runs in is skipped in the others.
///
/// # Errors
///
/// [`LoadError::Invalid`] if two variants have the same name, before any file
/// is read, and [`LoadError::Io`] if the directory cannot be read. A file that
/// does not load is a failed [`FileResult`] per variant, not an error here.
pub fn run_ron_variants(
    dir: impl AsRef<Path>,
    registry: &Registry,
    filter: &str,
    variants: &[Variant],
    run: impl FnMut(&Scenario) -> ScenarioReport,
) -> Result<Vec<FileResult>, LoadError> {
    run_ron_tagged(dir, registry, filter, &TagFilter::default(), variants, run)
}

/// A file that does not load is always kept, so its error shows.
///
/// # Errors
///
/// [`LoadError::Invalid`] if two variants have the same name, and
/// [`LoadError::Io`] if the directory cannot be read.
pub fn run_ron_tagged(
    dir: impl AsRef<Path>,
    registry: &Registry,
    filter: &str,
    tags: &TagFilter,
    variants: &[Variant],
    run: impl FnMut(&Scenario) -> ScenarioReport,
) -> Result<Vec<FileResult>, LoadError> {
    let keep = |name: &str| name.contains(filter);
    let files = select_files(dir.as_ref(), registry, keep, tags, variants)?;
    Ok(run_ron_named(files, run))
}

struct RonFile<'a> {
    path: PathBuf,
    loaded: Result<Scenario, LoadError>,
    wanted: Vec<(&'a Variant, String)>,
}

/// Lazy, so each file is read just before it plays.
fn select_files<'a>(
    dir: &Path,
    registry: &'a Registry,
    keep: impl Fn(&str) -> bool + 'a,
    tags: &'a TagFilter,
    variants: &'a [Variant],
) -> Result<impl Iterator<Item = RonFile<'a>>, LoadError> {
    if let Some(name) = repeated_name(variants) {
        return Err(LoadError::Invalid {
            used_by: "the list of variants".to_owned(),
            message: repeated_name_text(&name),
        });
    }
    let dir = dir.to_path_buf();
    Ok(ron_files(&dir)?.into_iter().filter_map(move |path| {
        let file = name_below(&dir, &path);
        let wanted: Vec<(&Variant, String)> = variants
            .iter()
            .map(|variant| (variant, variant.label(&file)))
            .filter(|(_, name)| keep(name))
            .collect();
        // A file the filter leaves nothing of may be broken; do not read it.
        if wanted.is_empty() {
            return None;
        }
        let loaded = load_ron_file(&path, registry);
        if loaded
            .as_ref()
            .is_ok_and(|scenario| !tags.matches(scenario.tag_names()))
        {
            return None;
        }
        Some(RonFile {
            path,
            loaded,
            wanted,
        })
    }))
}

impl RonFile<'_> {
    fn is_disabled(&self) -> bool {
        self.loaded
            .as_ref()
            .is_ok_and(|scenario| scenario.disabled().is_some())
    }
}

fn run_ron_named<'a>(
    files: impl Iterator<Item = RonFile<'a>>,
    mut run: impl FnMut(&Scenario) -> ScenarioReport,
) -> Vec<FileResult> {
    let mut results = Vec::new();
    for RonFile {
        path,
        loaded,
        wanted,
    } in files
    {
        let should_fail = loaded
            .as_ref()
            .ok()
            .and_then(|scenario| scenario.should_fail_reason().map(str::to_owned));
        for (variant, name) in wanted {
            let outcome = match &loaded {
                Ok(scenario) if scenario.disabled().is_some() => FileOutcome::Disabled(
                    scenario.disabled().unwrap_or(Disabled::Skip(String::new())),
                ),
                Ok(scenario) if variant.skips(scenario) => FileOutcome::Skipped,
                Ok(scenario) => {
                    FileOutcome::Ran(variant.apply(scenario).map(|scenario| run(&scenario)))
                }
                Err(error) => FileOutcome::Ran(Err(error.clone())),
            };
            results.push(FileResult {
                name,
                variant: variant.name().to_owned(),
                path: path.clone(),
                outcome,
                should_fail: should_fail.clone(),
            });
        }
    }
    results
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum ListFormat {
    #[default]
    Pretty,
    Terse,
}

#[derive(Debug, Default, PartialEq)]
struct TestArgs {
    filters: Vec<String>,
    skips: Vec<String>,
    exact: bool,
    list: bool,
    ignored: bool,
    format: ListFormat,
}

impl TestArgs {
    /// Takes the arguments of a test binary, without the program name.
    fn from_args(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut parsed = Self::default();
        let mut args = args.into_iter();
        while let Some(argument) = args.next() {
            let (flag, inline) = match argument.split_once('=') {
                Some((flag, value)) => (flag, Some(value.to_owned())),
                None => (argument.as_str(), None),
            };
            match flag {
                "--exact" => parsed.exact = true,
                "--list" => parsed.list = true,
                "--ignored" => parsed.ignored = true,
                "-q" | "--quiet" => parsed.format = ListFormat::Terse,
                "--format" => {
                    if inline.or_else(|| args.next()).as_deref() == Some("terse") {
                        parsed.format = ListFormat::Terse;
                    }
                }
                "--skip" => parsed.skips.push(
                    inline
                        .or_else(|| args.next())
                        .ok_or("--skip needs a value")?,
                ),
                "--color" | "--logfile" | "--shuffle-seed" | "--test-threads" | "-Z" => {
                    if inline.is_none() {
                        args.next();
                    }
                }
                _ if !argument.starts_with('-') => parsed.filters.push(argument),
                _ => {}
            }
        }
        Ok(parsed)
    }

    fn keeps(&self, name: &str) -> bool {
        let matches = |pattern: &String| {
            if self.exact {
                name == pattern
            } else {
                name.contains(pattern.as_str())
            }
        };
        (self.filters.is_empty() || self.filters.iter().any(matches))
            && !self.skips.iter().any(matches)
    }
}

/// Takes `cargo test`'s name filters, `--skip` and `--exact`.
///
/// They match the file's path below `dir` without `.ron` (`shop/buy`). `--list`
/// names the tests and plays none; `--ignored` keeps only the skip and fixme
/// ones, which are never played.
pub fn run_ron_tests(
    dir: impl AsRef<Path>,
    registry: &Registry,
    run: impl FnMut(&Scenario) -> ScenarioReport,
) -> ExitCode {
    run_ron_tests_with_variants(dir, registry, &[Variant::default()], run)
}

/// Like [`run_ron_tests`], matched against `file [variant]`, so
/// `cargo test narrow` plays the narrow variant of every file.
pub fn run_ron_tests_with_variants(
    dir: impl AsRef<Path>,
    registry: &Registry,
    variants: &[Variant],
    run: impl FnMut(&Scenario) -> ScenarioReport,
) -> ExitCode {
    let args = match TestArgs::from_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(error) => {
            // A closed pipe is not worth failing over.
            writeln!(std::io::stderr().lock(), "{error}").ok();
            return ExitCode::FAILURE;
        }
    };
    let all_passed = run_and_print(
        dir.as_ref(),
        registry,
        &args,
        &TagFilter::from_env(),
        variants,
        run,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    if all_passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run_and_print(
    dir: &Path,
    registry: &Registry,
    args: &TestArgs,
    tags: &TagFilter,
    variants: &[Variant],
    run: impl FnMut(&Scenario) -> ScenarioReport,
    out: &mut impl Write,
    err: &mut impl Write,
) -> bool {
    let keep = |name: &str| args.keeps(name);
    match select_files(dir, registry, keep, tags, variants) {
        Ok(files) => {
            let files = files.filter(|file| !args.ignored || file.is_disabled());
            if args.list {
                print_list(out, files, args.format);
                true
            } else {
                print_results(out, &run_ron_named(files, run))
            }
        }
        Err(error) => {
            // A closed pipe is not worth failing over.
            writeln!(err, "{error}").ok();
            false
        }
    }
}

/// libtest's format, which test runners parse.
fn print_list<'a>(
    out: &mut impl Write,
    files: impl Iterator<Item = RonFile<'a>>,
    format: ListFormat,
) {
    // A closed pipe is not worth failing over.
    let mut say = |line: String| writeln!(out, "{line}").ok();
    let mut count = 0;
    for (_, name) in files.flat_map(|file| file.wanted) {
        say(format!("{name}: test"));
        count += 1;
    }
    if format == ListFormat::Pretty {
        if count > 0 {
            say(String::new());
        }
        let plural = if count == 1 { "" } else { "s" };
        say(format!("{count} test{plural}, 0 benchmarks"));
    }
}

fn verdict(result: &FileResult) -> String {
    match result.disabled() {
        Some(disabled) => format!("ignored, {}", disabled.describe()),
        None if result.skipped() => "skipped".to_owned(),
        None if result.failed_as_expected() => "ok (failed as expected)".to_owned(),
        None if result.passed() => "ok".to_owned(),
        None => "FAILED".to_owned(),
    }
}

fn print_results(out: &mut impl Write, results: &[FileResult]) -> bool {
    // A closed pipe is not worth failing over.
    let mut say = |line: String| writeln!(out, "{line}").ok();
    say(format!("\nrunning {} tests", results.len()));
    for result in results {
        let verdict = verdict(result);
        say(format!("test {} ... {verdict}", result.name));
    }
    let failed: Vec<_> = results.iter().filter(|result| !result.passed()).collect();
    for result in &failed {
        say(format!(
            "\n---- {} ({}) ----",
            result.name,
            result.path.display()
        ));
        for line in result.failures() {
            say(line);
        }
    }
    let skipped = results.iter().filter(|result| result.skipped()).count();
    let fixme = results
        .iter()
        .filter(|result| matches!(result.disabled(), Some(Disabled::Fixme(_))))
        .count();
    let ignored = results.iter().filter(|result| result.ignored()).count() - fixme;
    say(format!(
        "\ntest result: {}. {} passed; {} failed; {} ignored; {} fixme; {} skipped\n",
        if failed.is_empty() { "ok" } else { "FAILED" },
        results.len() - failed.len() - skipped - ignored - fixme,
        failed.len(),
        ignored,
        fixme,
        skipped
    ));
    failed.is_empty()
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        reason = "tests may panic"
    )]

    use bevy::prelude::*;

    use super::*;
    use crate::{scenario::Step, script::assert_round_trips, targets::Target, test_dir::TestDir};

    fn write_scenario(dir: &Path, name: &str, scenario: &Scenario) {
        fs::write(
            dir.join(format!("{name}.ron")),
            scenario.to_ron().expect("exports"),
        )
        .expect("writes");
    }

    fn names(dir: &Path) -> Vec<String> {
        ron_files(dir)
            .expect("lists")
            .iter()
            .map(|path| name_below(dir, path))
            .collect()
    }

    fn touch(dir: &Path, file: &str) {
        let file = dir.join(file);
        fs::create_dir_all(file.parent().expect("a folder")).expect("a folder");
        fs::write(file, "").expect("writes");
    }

    #[test]
    fn subfolders_are_listed_in_path_order_but_not_dot_folders_or_saved_worlds() {
        let dir = TestDir::new("files-subfolders");
        for file in [
            "shop/buy.ron",
            "shop/cart/add.v2.ron",
            "shop/world.scene.ron",
            "shop/notes.txt",
            "shop/.hidden/a.ron",
            ".git/b.ron",
            "shop.ron",
            "a.ron",
        ] {
            touch(&dir, file);
        }
        assert_eq!(names(&dir), ["a", "shop/buy", "shop/cart/add.v2", "shop"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_behind_a_symbolic_link_is_not_looked_in() {
        let dir = TestDir::new("files-linked");
        let other = TestDir::new("files-link-target");
        touch(&other, "a.ron");
        std::os::unix::fs::symlink(&*other, dir.join("linked")).expect("links");
        std::os::unix::fs::symlink(&*dir, dir.join("loop")).expect("links");
        assert_eq!(names(&dir), Vec::<String>::new());
    }

    #[test]
    fn a_file_in_a_subfolder_looks_for_its_files_next_to_itself() {
        let dir = TestDir::new("files-base-dir");
        fs::create_dir_all(dir.join("shop")).expect("a folder");
        write_scenario(&dir.join("shop"), "buy", &Scenario::new("buy"));
        let found = ron_files(&dir).expect("lists");
        let scenario =
            load_ron_file(found.first().expect("a file"), &Registry::default()).expect("loads");
        assert_eq!(scenario.base_dir(), Some(dir.join("shop").as_path()));
    }

    fn print_for(dir: &Path, filter: &str, variants: &[Variant]) -> (bool, String, String) {
        print_tagged(dir, filter, &TagFilter::default(), variants)
    }

    fn print_tagged(
        dir: &Path,
        filter: &str,
        tags: &TagFilter,
        variants: &[Variant],
    ) -> (bool, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let passed = run_and_print(
            dir,
            &Registry::default(),
            &TestArgs::from_args(Some(filter.to_owned()).filter(|word| !word.is_empty()))
                .expect("parses"),
            tags,
            variants,
            Scenario::run_headless,
            &mut out,
            &mut err,
        );
        (
            passed,
            String::from_utf8(out).expect("text"),
            String::from_utf8(err).expect("text"),
        )
    }

    /// One step aims at a screen position, which only the default variant may run.
    fn write_pair(dir: &Path) {
        write_scenario(dir, "fine", &Scenario::new("fine").step(Step::wait(1)));
        write_scenario(
            dir,
            "fixed",
            &Scenario::new("fixed")
                .step(Step::move_to(Target::screen(Vec2::new(10.0, 10.0))))
                .step(Step::wait(1)),
        );
    }

    fn parse(line: &str) -> Result<TestArgs, String> {
        TestArgs::from_args(line.split_whitespace().map(str::to_owned))
    }

    fn terse(args: TestArgs) -> TestArgs {
        TestArgs {
            format: ListFormat::Terse,
            ..args
        }
    }

    fn filtering(filters: &[&str], skips: &[&str]) -> TestArgs {
        let owned = |words: &[&str]| words.iter().map(ToString::to_string).collect();
        TestArgs {
            filters: owned(filters),
            skips: owned(skips),
            ..TestArgs::default()
        }
    }

    #[test]
    fn the_arguments_give_the_name_filter_without_flags_and_their_values() {
        for (line, expected) in [
            ("", filtering(&[], &[])),
            ("narrow", filtering(&["narrow"], &[])),
            ("narrow wide", filtering(&["narrow", "wide"], &[])),
            ("--test-threads 1", filtering(&[], &[])),
            ("--test-threads=1", filtering(&[], &[])),
            ("--skip foo", filtering(&[], &["foo"])),
            ("--skip=foo --skip bar", filtering(&[], &["foo", "bar"])),
            ("--test-threads 1 narrow", filtering(&["narrow"], &[])),
            (
                "--color never --format terse -Z unstable-options --logfile log --shuffle-seed 3 narrow",
                terse(filtering(&["narrow"], &[])),
            ),
            (
                "-Zunstable-options --nocapture -q narrow",
                terse(filtering(&["narrow"], &[])),
            ),
        ] {
            assert_eq!(parse(line), Ok(expected), "{line:?}");
        }
        assert!(parse("narrow --skip").is_err());
    }

    #[test]
    fn a_name_is_kept_when_a_filter_matches_it_and_no_skip_does() {
        for (line, kept) in [
            ("", &["fine", "fine [narrow]", "fixed"][..]),
            ("fine", &["fine", "fine [narrow]"]),
            ("fixed narrow", &["fine [narrow]", "fixed"]),
            ("--skip narrow", &["fine", "fixed"]),
            ("fine --skip narrow", &["fine"]),
            ("--exact fine", &["fine"]),
            ("--exact --skip fine", &["fine [narrow]", "fixed"]),
        ] {
            let names = parse(line).expect("parses");
            let left: Vec<&str> = ["fine", "fine [narrow]", "fixed"]
                .into_iter()
                .filter(|name| names.keeps(name))
                .collect();
            assert_eq!(left, kept, "{line:?}");
        }
    }

    #[test]
    fn the_arguments_say_whether_to_list_and_what_to_keep() {
        use ListFormat::{Pretty, Terse};
        for (line, list, ignored, format) in [
            ("", false, false, Pretty),
            ("--list", true, false, Pretty),
            ("--list --format terse --ignored", true, true, Terse),
            ("--list --format=terse", true, false, Terse),
            ("--list -q", true, false, Terse),
            ("--list --format pretty", true, false, Pretty),
            ("--include-ignored", false, false, Pretty),
        ] {
            let args = parse(line).expect("parses");
            assert_eq!(
                (args.list, args.ignored, args.format),
                (list, ignored, format),
                "{line:?}"
            );
            assert!(args.filters.is_empty(), "{line:?}");
        }
    }

    fn print_args(dir: &Path, line: &str, variants: &[Variant]) -> (bool, String) {
        let mut out = Vec::new();
        let passed = run_and_print(
            dir,
            &Registry::default(),
            &parse(line).expect("parses"),
            &TagFilter::default(),
            variants,
            |scenario| {
                assert!(!line.contains("--list"), "played while listing");
                assert!(!line.contains("--ignored"), "played an enabled scenario");
                scenario.run_headless()
            },
            &mut out,
            &mut Vec::new(),
        );
        (passed, String::from_utf8(out).expect("text"))
    }

    fn write_annotated(dir: &Path) {
        write_scenario(dir, "a_skipped", &failing("a_skipped").skip("flaky"));
        write_scenario(dir, "b_fixme", &failing("b_fixme").fixme("not built"));
        write_scenario(dir, "c_fine", &Scenario::new("c_fine").step(Step::wait(1)));
    }

    #[test]
    fn listing_names_every_selected_test_and_plays_none() {
        let dir = TestDir::new("files-list");
        write_annotated(&dir);
        fs::write(dir.join("d_broken.ron"), "this is not a scenario").expect("writes");
        let variants = [
            Variant::default(),
            Variant::new("narrow").window_size(640, 480),
        ];
        let (passed, out) = print_args(&dir, "--list --format terse --skip narrow", &variants);
        assert!(passed, "{out}");
        assert_eq!(
            out,
            "a_skipped: test\nb_fixme: test\nc_fine: test\nd_broken: test\n"
        );
        let (_, out) = print_args(&dir, "--list c_fine", &variants);
        assert_eq!(
            out,
            "c_fine: test\nc_fine [narrow]: test\n\n2 tests, 0 benchmarks\n"
        );
        let (_, out) = print_args(&dir, "--list nothing", &variants);
        assert_eq!(out, "0 tests, 0 benchmarks\n");
    }

    #[test]
    fn ignored_only_keeps_skip_and_fixme_scenarios_and_plays_none() {
        let dir = TestDir::new("files-ignored_only");
        write_annotated(&dir);
        fs::write(dir.join("d_broken.ron"), "this is not a scenario").expect("writes");
        let variants = [Variant::default()];
        let (passed, out) = print_args(&dir, "--list --ignored --format terse", &variants);
        assert!(passed, "{out}");
        assert_eq!(out, "a_skipped: test\nb_fixme: test\n");
        let (passed, out) = print_args(&dir, "--ignored", &variants);
        assert!(passed, "{out}");
        assert!(out.contains("running 2 tests"), "{out}");
        assert!(
            out.contains("test result: ok. 0 passed; 0 failed; 1 ignored; 1 fixme; 0 skipped"),
            "{out}"
        );
    }

    #[test]
    fn a_file_the_filter_excludes_is_not_even_read() {
        let dir = TestDir::new("files-filter_first");
        write_scenario(&dir, "good", &Scenario::new("good").step(Step::wait(1)));
        fs::write(dir.join("broken.ron"), "this is not a scenario").expect("writes");
        let results = run_ron_variants(
            &dir,
            &Registry::default(),
            "good",
            &[Variant::default()],
            Scenario::run_headless,
        )
        .expect("reads the directory");
        let names: Vec<&str> = results.iter().map(|result| result.name.as_str()).collect();
        assert_eq!(names, ["good"]);
        assert!(results.iter().all(FileResult::passed));
        let everything = run_ron_variants(
            &dir,
            &Registry::default(),
            "",
            &[Variant::default()],
            Scenario::run_headless,
        )
        .expect("reads the directory");
        assert_eq!(everything.len(), 2, "the broken file is a failed result");
    }

    #[test]
    fn a_screen_position_in_a_non_default_variant_is_a_failed_file_result() {
        let dir = TestDir::new("files-refused_pair");
        write_pair(&dir);
        let variants = [
            Variant::default(),
            Variant::new("narrow").window_size(640, 480),
        ];
        let results = run_ron_variants(
            &dir,
            &Registry::default(),
            "",
            &variants,
            Scenario::run_headless,
        )
        .expect("reads the directory");
        let outcome: Vec<(&str, bool)> = results
            .iter()
            .map(|result| (result.name.as_str(), result.passed()))
            .collect();
        assert_eq!(
            outcome,
            [
                ("fine", true),
                ("fine [narrow]", true),
                ("fixed", true),
                ("fixed [narrow]", false),
            ]
        );
        let refused = results.last().expect("a result");
        assert!(matches!(
            refused.outcome,
            FileOutcome::Ran(Err(LoadError::Invalid { .. }))
        ));
        assert!(
            refused
                .failures()
                .iter()
                .any(|line| line.contains("Screen")),
            "{:?}",
            refused.failures()
        );
    }

    #[test]
    fn the_runner_prints_one_line_per_file_and_variant_and_fails_when_one_failed() {
        let dir = TestDir::new("files-printed");
        write_pair(&dir);
        let variants = [
            Variant::default(),
            Variant::new("narrow").window_size(640, 480),
        ];
        let (passed, out, err) = print_for(&dir, "", &variants);
        assert!(!passed);
        assert!(err.is_empty(), "{err}");
        for line in [
            "running 4 tests",
            "test fine ... ok",
            "test fine [narrow] ... ok",
            "test fixed ... ok",
            "test fixed [narrow] ... FAILED",
            "---- fixed [narrow] (",
            "test result: FAILED. 3 passed; 1 failed; 0 ignored; 0 fixme; 0 skipped",
        ] {
            assert!(out.contains(line), "missing {line:?} in\n{out}");
        }
    }

    #[test]
    fn the_runner_succeeds_when_every_test_passed_and_the_filter_selects_by_name() {
        let dir = TestDir::new("files-passing");
        write_pair(&dir);
        let variants = [
            Variant::default(),
            Variant::new("narrow").window_size(640, 480),
        ];
        let (passed, out, _) = print_for(&dir, "fine", &variants);
        assert!(passed, "{out}");
        assert!(out.contains("running 2 tests"), "{out}");
        assert!(
            out.contains("test result: ok. 2 passed; 0 failed; 0 ignored; 0 fixme; 0 skipped"),
            "{out}"
        );
        assert!(!out.contains("fixed"), "{out}");
    }

    #[test]
    fn two_variants_with_one_name_are_refused_before_anything_plays() {
        let dir = TestDir::new("files-repeated_variant");
        write_scenario(&dir, "fine", &Scenario::new("fine").step(Step::wait(1)));
        for (variants, name) in [
            (
                [
                    Variant::new("narrow").window_size(640, 480),
                    Variant::new("narrow").scale_factor(2.0),
                ],
                "`narrow`",
            ),
            ([Variant::default(), Variant::default()], "`default`"),
            ([Variant::default(), Variant::new("default")], "`default`"),
        ] {
            let error = run_ron_variants(&dir, &Registry::default(), "", &variants, |_| {
                panic!("played")
            })
            .expect_err("refused");
            assert!(matches!(error, LoadError::Invalid { .. }), "{error:?}");
            assert!(error.to_string().contains(name), "{error}");
            let (passed, out, err) = print_for(&dir, "", &variants);
            assert!(!passed);
            assert!(out.is_empty(), "{out}");
            assert!(err.contains(name), "{err}");
        }
    }

    #[test]
    fn a_file_restricted_to_other_variants_is_skipped_not_failed() {
        let dir = TestDir::new("files-skipped");
        write_scenario(
            &dir,
            "only_default",
            &Scenario::new("only_default")
                .variants(["default"])
                .step(Step::move_to(Target::screen(Vec2::new(10.0, 10.0)))),
        );
        let variants = [
            Variant::default(),
            Variant::new("narrow").window_size(640, 480),
            Variant::new("retina").scale_factor(2.0),
        ];
        let results = run_ron_variants(
            &dir,
            &Registry::default(),
            "",
            &variants,
            Scenario::run_headless,
        )
        .expect("reads the directory");
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].variant, "");
        assert!(results[0].passed(), "the default variant runs it");
        assert!(!results[0].skipped());
        assert_eq!(results[1].variant, "narrow");
        assert!(results[1].skipped());
        assert!(results[1].passed(), "a skip is not a failure");
        assert_eq!(results[1].failures().len(), 0);
        assert_eq!(results[2].variant, "retina");
        assert!(
            results[2].skipped(),
            "a file limited to the default variant skips a scale-only variant too"
        );
    }

    #[test]
    fn the_runner_prints_skipped_tests_apart_from_failed_ones() {
        let dir = TestDir::new("files-printed_skip");
        write_scenario(
            &dir,
            "only_default",
            &Scenario::new("only_default")
                .variants(["default"])
                .step(Step::wait(1)),
        );
        let variants = [
            Variant::default(),
            Variant::new("narrow").window_size(640, 480),
        ];
        let (passed, out, err) = print_for(&dir, "", &variants);
        assert!(passed, "{out}");
        assert!(err.is_empty(), "{err}");
        assert!(out.contains("test only_default ... ok"), "{out}");
        assert!(
            out.contains("test only_default [narrow] ... skipped"),
            "{out}"
        );
        assert!(
            out.contains("test result: ok. 1 passed; 0 failed; 0 ignored; 0 fixme; 1 skipped"),
            "{out}"
        );
    }

    fn failing(name: &str) -> Scenario {
        Scenario::new(name)
            .step(Step::wait(1))
            .expect_check(crate::check::Check::shows("never shown"))
    }

    #[test]
    fn skip_and_fixme_scenarios_are_listed_as_ignored_with_their_reason() {
        let dir = TestDir::new("files-ignored");
        write_scenario(&dir, "a_skipped", &failing("a_skipped").skip("flaky"));
        write_scenario(&dir, "b_fixme", &failing("b_fixme").fixme("not built"));
        write_scenario(&dir, "c_fine", &Scenario::new("c_fine").step(Step::wait(1)));
        let (passed, out, err) = print_for(&dir, "", &[Variant::default()]);
        assert!(passed, "{out}{err}");
        assert!(
            out.contains("test a_skipped ... ignored, skip: flaky"),
            "{out}"
        );
        assert!(
            out.contains("test b_fixme ... ignored, fixme: not built"),
            "{out}"
        );
        assert!(
            out.contains("1 passed; 0 failed; 1 ignored; 1 fixme; 0 skipped"),
            "{out}"
        );
    }

    #[test]
    fn a_should_fail_scenario_passes_only_by_failing() {
        let dir = TestDir::new("files-should_fail");
        write_scenario(&dir, "bug", &failing("bug").should_fail("issue 7"));
        let (passed, out, _) = print_for(&dir, "", &[Variant::default()]);
        assert!(passed, "a known bug that still fails is a pass: {out}");
        assert!(
            out.contains("test bug ... ok (failed as expected)"),
            "{out}"
        );
    }

    #[test]
    fn a_should_fail_scenario_that_passes_fails_naming_the_fix() {
        let dir = TestDir::new("files-fixed_bug");
        write_scenario(
            &dir,
            "bug",
            &Scenario::new("bug")
                .step(Step::wait(1))
                .should_fail("issue 7"),
        );
        let (passed, out, _) = print_for(&dir, "", &[Variant::default()]);
        assert!(!passed, "{out}");
        assert!(
            out.contains("expected to fail (issue 7) but passed"),
            "{out}"
        );
    }

    #[test]
    fn the_tag_filter_keeps_required_tags_and_drops_forbidden_ones() {
        let dir = TestDir::new("files-tags");
        let wait = |name: &str| Scenario::new(name).step(Step::wait(1));
        write_scenario(&dir, "bridge_fast", &wait("bridge_fast").tags(["bridge"]));
        write_scenario(
            &dir,
            "bridge_slow",
            &wait("bridge_slow").tags(["bridge", "slow"]),
        );
        write_scenario(&dir, "other", &wait("other"));
        let (_, out, _) = print_tagged(
            &dir,
            "",
            &TagFilter::parse("bridge,-slow"),
            &[Variant::default()],
        );
        assert!(out.contains("test bridge_fast ... ok"), "{out}");
        assert!(!out.contains("bridge_slow"), "{out}");
        assert!(!out.contains("other"), "{out}");
    }

    #[test]
    fn tags_and_annotations_round_trip_through_ron() {
        let scenario = Scenario::new("s")
            .tags(["bridge", "slow"])
            .skip("a")
            .fixme("b")
            .should_fail("c")
            .step(Step::wait(1));
        let back = assert_round_trips(&scenario.to_script());
        assert_eq!(back.tags, ["bridge", "slow"]);
        assert_eq!(back.skip.as_deref(), Some("a"));
        assert_eq!(back.fixme.as_deref(), Some("b"));
        assert_eq!(back.should_fail.as_deref(), Some("c"));
    }

    #[test]
    fn a_file_may_write_tags_and_annotations() {
        let scenario = Scenario::from_ron(
            "(format_version: 3, name: \"s\", tags: [\"x\"], skip: Some(\"why\"), steps: [])",
        )
        .expect("loads");
        assert_eq!(scenario.tag_names(), ["x"]);
        assert_eq!(scenario.skip_reason(), Some("why"));
    }

    #[test]
    fn the_runner_fails_naming_a_directory_it_cannot_read() {
        let dir = TestDir::new("files-missing").join("nothing_here");
        let (passed, out, err) = print_for(&dir, "", &[Variant::default()]);
        assert!(!passed);
        assert!(out.is_empty(), "{out}");
        assert!(err.contains("nothing_here"), "{err}");
    }
}
