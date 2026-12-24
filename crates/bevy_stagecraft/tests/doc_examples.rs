//! Loads every `ron` block of the guides and of the docs in the source.

#![allow(
    dead_code,
    clippy::unwrap_used,
    reason = "the types are only read from a script, and tests may panic"
)]

use std::{
    fs,
    path::{Path, PathBuf},
};

use bevy::prelude::*;
use bevy_stagecraft::{
    AppAction, AppCheck, AppSetup, AppTarget, AppView, CheckResult, Probe, ReflectAppAction,
    ReflectAppCheck, ReflectAppSetup, ReflectAppTarget, ReflectAppView, Registry, ResolvedTarget,
    Scenario,
};

#[derive(Reflect)]
#[reflect(AppSetup)]
enum ExampleSetup {
    PlainUi,
    Counter { count: u32, switch: bool },
}

impl AppSetup for ExampleSetup {
    fn build(&self, _: &mut World) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Reflect)]
#[reflect(AppView)]
enum ExampleView {
    Zoomed(f32),
}

impl AppView for ExampleView {
    fn arrange(&self, _: &mut World) {}
}

#[derive(Reflect)]
#[reflect(AppTarget)]
enum ExampleTarget {
    PauseButton,
}

impl AppTarget for ExampleTarget {
    fn resolve(&self, _: &World) -> Result<ResolvedTarget, String> {
        Ok(ResolvedTarget::at(Vec2::ZERO))
    }
}

#[derive(Reflect)]
#[reflect(AppCheck)]
enum ExampleCheck {
    ActivatedOnce,
    Activated(u32),
    StationNamed(String),
}

impl AppCheck for ExampleCheck {
    fn run(&self, _: &Probe) -> CheckResult {
        Ok(())
    }
}

#[derive(Reflect)]
#[reflect(AppAction)]
enum ExampleAction {
    ServerSays(String),
}

impl AppAction for ExampleAction {
    fn apply(&self, _: &mut World) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Component, Reflect)]
#[reflect(Component)]
struct PauseButton;

#[derive(Component, Reflect)]
#[reflect(Component)]
struct Ghost;

#[derive(Component, Reflect)]
#[reflect(Component)]
struct ItemView;

#[derive(Component, Reflect)]
#[reflect(Component)]
struct Gauge {
    value: f32,
}

#[derive(Resource, Reflect)]
#[reflect(Resource)]
struct Counter(u32);

#[derive(Resource, Reflect)]
#[reflect(Resource)]
struct Score(u32);

#[derive(Resource, Reflect)]
#[reflect(Resource)]
struct Activations(u32);

#[derive(Reflect)]
enum Tool {
    Lay,
}

#[derive(Resource, Reflect)]
#[reflect(Resource)]
struct Editor {
    tool: Tool,
}

#[derive(States, Reflect, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Mode {
    Editing,
}

struct Example {
    place: String,
    text: String,
}

fn files_under(dir: &Path, extension: &str, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_under(&path, extension, out);
        } else if path.extension().is_some_and(|e| e == extension) {
            out.push(path);
        }
    }
}

/// The `ron` blocks of a file; `comment` starts the doc lines of a source file.
fn examples(path: &Path, comment: &[&str], out: &mut Vec<Example>) {
    let mut open: Option<Example> = None;
    for (i, line) in fs::read_to_string(path).unwrap().lines().enumerate() {
        let line = if comment.is_empty() {
            line
        } else {
            let trimmed = line.trim_start();
            let Some(doc) = comment.iter().find_map(|start| trimmed.strip_prefix(start)) else {
                continue;
            };
            doc.strip_prefix(' ').unwrap_or(doc)
        };
        let fence = line.trim_start();
        match &mut open {
            Some(_) if fence.starts_with("```") => out.extend(open.take()),
            Some(example) => {
                example.text.push_str(line);
                example.text.push('\n');
            }
            None if fence == "```ron" => {
                open = Some(Example {
                    place: format!("{}:{}", path.display(), i + 1),
                    text: String::new(),
                });
            }
            None => {}
        }
    }
}

/// A block is a whole scenario, some of a scenario's fields, or a list of steps.
fn as_scenario(block: &str) -> String {
    let first = block
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("//"))
        .unwrap_or_default();
    if first.starts_with('(') {
        return block.to_owned();
    }
    let is_field = first
        .split_once(':')
        .is_some_and(|(name, _)| name.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
    let fields = if !is_field {
        format!("steps: [\n{block}]")
    } else if block.contains("steps:") {
        block.to_owned()
    } else {
        format!("steps: [],\n{block}")
    };
    format!("(format_version: 3, name: \"example\",\n{fields}\n)")
}

#[test]
fn every_ron_example_in_the_docs_loads() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = crate_dir.join("../..");
    let mut guides = vec![root.join("README.md")];
    files_under(&root.join("agent-docs/usage"), "md", &mut guides);
    let mut sources = Vec::new();
    files_under(&crate_dir.join("src"), "rs", &mut sources);

    let mut in_guides = Vec::new();
    for path in &guides {
        examples(path, &[], &mut in_guides);
    }
    let mut in_sources = Vec::new();
    for path in &sources {
        examples(path, &["///", "//!"], &mut in_sources);
    }
    assert!(!in_guides.is_empty() && !in_sources.is_empty());

    let mut registry = Registry::default();
    registry.register_state::<Mode>();
    let problems: Vec<String> = in_guides
        .iter()
        .chain(&in_sources)
        .filter_map(|example| {
            Scenario::from_ron_with(&as_scenario(&example.text), &registry)
                .err()
                .map(|error| format!("{}: {error}", example.place))
        })
        .collect();
    assert!(
        problems.is_empty(),
        "examples do not load:\n- {}",
        problems.join("\n- ")
    );
}
