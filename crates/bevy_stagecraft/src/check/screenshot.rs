//! Screenshot checks: a frame, or one node's rectangle, against a baseline PNG.
//! Without the recorder (feature `record`) the check is skipped, not failed.

use alloc::{string::String, vec, vec::Vec};
use core::fmt;
use std::{fs, path::Path, path::PathBuf};

#[cfg(feature = "record")]
use bevy::camera::visibility::Visibility;
use bevy::{
    ecs::{entity::Entity, resource::Resource, world::World},
    math::{Affine2, UVec2, Vec2},
    ui::{ComputedNode, UiGlobalTransform},
};
use serde::{Deserialize, Serialize};

use super::{Check, Verdict, widget};
use crate::outcome::Outcome;
use crate::{
    targets::{Detail, Lookup, PointerSpace, Target, require_ui_node},
    wording::target_words,
};

pub(crate) const UPDATE_ENV: &str = "RIN_UPDATE_SNAPSHOTS";
pub(crate) const DEFAULT_COLOR_TOLERANCE: u8 = 2;
const CHANNELS: usize = 4;
/// A renderer that never answers is an error, not a hang.
const MAX_PICTURE_FRAMES: u32 = 600;
const DIFF_COLOR: [u8; 4] = [255, 0, 255, 255];
const DIFF_DIM_DIVISOR: u8 = 3;
/// A name may not start with `.`, so no baseline can be this directory or lie
/// in it.
const DIAGNOSTICS_DIR: &str = ".diagnostics";
const ACTUAL_SUFFIX: &str = "actual";
const DIFF_SUFFIX: &str = "diff";

/// Noise a renderer adds is not a regression. In a file:
/// `tolerance: (color: 4, pixels: 0.01)`, leaving out what is unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tolerance {
    pub color: u8,
    pub pixels: f64,
}

impl Default for Tolerance {
    fn default() -> Self {
        Self {
            color: DEFAULT_COLOR_TOLERANCE,
            pixels: 0.0,
        }
    }
}

impl Tolerance {
    #[must_use]
    pub const fn exact() -> Self {
        Self {
            color: 0,
            pixels: 0.0,
        }
    }

    #[must_use]
    pub const fn with_color(mut self, color: u8) -> Self {
        self.color = color;
        self
    }

    #[must_use]
    pub const fn with_pixels(mut self, pixels: f64) -> Self {
        self.pixels = pixels;
        self
    }

    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(super) fn problem(&self) -> Option<String> {
        (!self.pixels.is_finite() || !(0.0..=1.0).contains(&self.pixels)).then(|| {
            format!(
                "the share of pixels that may differ must be from 0 to 1, not {}",
                self.pixels
            )
        })
    }
}

impl fmt::Display for Tolerance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "color {}, {}% of pixels",
            self.color,
            self.pixels * 100.0
        )
    }
}

pub(super) fn name_problem(name: &str) -> Option<String> {
    if name.is_empty() {
        Some("a screenshot needs a name".into())
    } else if name.starts_with('.')
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
    {
        Some(format!(
            "`{name}` cannot be a file name: it may not start with `.` or hold `/`, `\\` or `:`"
        ))
    } else {
        None
    }
}

#[must_use]
pub(crate) fn directory_name(scenario: &str) -> String {
    let slug: String = scenario
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() {
        "scenario".into()
    } else {
        slug
    }
}

const OWNER_FILE: &str = ".scenario";

/// `directory_name` is lossy (`A B` and `A-B` both give `a-b`), so the folder
/// records its owner in [`OWNER_FILE`].
fn claim_directory(folder: &Path, scenario: &str) -> Result<(), String> {
    let owner = folder.join(OWNER_FILE);
    let Ok(existing) = fs::read_to_string(&owner) else {
        if fs::create_dir_all(folder).is_ok() {
            let _ = fs::write(&owner, format!("{scenario}\n"));
        }
        return Ok(());
    };
    let existing = existing.trim_end_matches(['\r', '\n']);
    if existing == scenario {
        Ok(())
    } else {
        Err(format!(
            "the baseline directory {} belongs to the scenario `{existing}`, and `{scenario}` \
             would share it: rename one of them so their names differ in letters or digits, or, \
             if you renamed `{existing}` to `{scenario}`, write `{scenario}` into `{}`",
            folder.display(),
            owner.display()
        ))
    }
}

/// Starts as `RIN_UPDATE_SNAPSHOTS` says (set and not `0`). Only the recorder
/// has pictures to write.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenshotSettings {
    pub update: bool,
}

impl Default for ScreenshotSettings {
    fn default() -> Self {
        Self {
            update: std::env::var(UPDATE_ENV).is_ok_and(|value| !value.is_empty() && value != "0"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenshotRecord {
    pub name: String,
    pub baseline: PathBuf,
    pub result: ScreenshotResult,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScreenshotResult {
    Matched,
    Created,
    Updated,
    Mismatch {
        actual: PathBuf,
        diff: Option<PathBuf>,
        /// How far the picture is from the baseline, and what may differ, in words.
        summary: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

impl Picture {
    #[cfg(test)]
    pub(crate) fn filled(width: u32, height: u32, color: [u8; 4]) -> Self {
        let rgba = color
            .iter()
            .copied()
            .cycle()
            .take(width as usize * height as usize * CHANNELS)
            .collect();
        Self {
            width,
            height,
            rgba,
        }
    }

    fn pixel(&self, x: u32, y: u32) -> Option<&[u8]> {
        let start = (y as usize * self.width as usize + x as usize) * CHANNELS;
        self.rgba.get(start..start + CHANNELS)
    }

    /// Clipped to the picture; `None` where nothing is inside.
    fn crop(&self, left_top: UVec2, size: UVec2) -> Option<Self> {
        let right = left_top.x.saturating_add(size.x).min(self.width);
        let bottom = left_top.y.saturating_add(size.y).min(self.height);
        if left_top.x >= right || left_top.y >= bottom {
            return None;
        }
        let mut rgba = Vec::with_capacity((right - left_top.x) as usize * CHANNELS);
        for y in left_top.y..bottom {
            for x in left_top.x..right {
                rgba.extend_from_slice(self.pixel(x, y)?);
            }
        }
        Some(Self {
            width: right - left_top.x,
            height: bottom - left_top.y,
            rgba,
        })
    }

    fn differing(&self, other: &Self, color: u8) -> usize {
        let (ours, _) = self.rgba.as_chunks::<CHANNELS>();
        let (theirs, _) = other.rgba.as_chunks::<CHANNELS>();
        ours.iter()
            .zip(theirs)
            .filter(|(a, b)| differs(**a, **b, color))
            .count()
    }

    fn diff(&self, other: &Self, color: u8) -> Self {
        let mut rgba = Vec::with_capacity(self.rgba.len());
        let (ours, _) = self.rgba.as_chunks::<CHANNELS>();
        let (theirs, _) = other.rgba.as_chunks::<CHANNELS>();
        for (a, b) in ours.iter().zip(theirs) {
            if differs(*a, *b, color) {
                rgba.extend_from_slice(&DIFF_COLOR);
            } else {
                rgba.extend(a.iter().take(3).map(|channel| channel / DIFF_DIM_DIVISOR));
                rgba.push(u8::MAX);
            }
        }
        Self {
            width: self.width,
            height: self.height,
            rgba,
        }
    }
}

fn differs(a: [u8; CHANNELS], b: [u8; CHANNELS], color: u8) -> bool {
    a.iter().zip(b).any(|(a, b)| a.abs_diff(b) > color)
}

#[derive(Debug, Default)]
enum Phase {
    #[default]
    Idle,
    Wanted,
    #[cfg(feature = "record")]
    Requested,
    #[cfg(feature = "record")]
    Ready(Result<Picture, String>),
}

#[derive(Resource, Debug, Default)]
pub(crate) struct Pictures {
    phase: Phase,
    /// Which request the picture is for, so one that comes back late from a
    /// stopped scenario is not taken for the next one's.
    token: u32,
    waited: u32,
    /// Whether the recorder stopped the app's clock for this update.
    clock_stopped: bool,
    /// Per screenshot and whether it is inside a [`Check::Not`].
    judgements: Vec<(Check, bool, Judgement)>,
    /// Not yet in the report, each with the index of the check it is from.
    found: Vec<(usize, Finding)>,
    /// Why this run's scenario may not read or write a baseline.
    refusal: Option<String>,
    /// Names whose record and pictures stay: a check failed on their mismatch.
    mismatched: Vec<String>,
    #[cfg(feature = "record")]
    hidden: Vec<(Entity, Visibility)>,
}

impl Pictures {
    pub(crate) const fn clock_stopped(&self) -> bool {
        self.clock_stopped
    }

    pub(crate) fn reset(&mut self) {
        self.phase = Phase::Idle;
        self.token = self.token.wrapping_add(1);
        self.judgements.clear();
        self.found.clear();
        self.mismatched.clear();
    }

    fn is_mismatched(&self, name: &str) -> bool {
        self.mismatched.iter().any(|kept| kept == name)
    }

    #[cfg_attr(
        not(feature = "record"),
        expect(
            clippy::missing_const_for_fn,
            reason = "with `record`, a `const fn` cannot drop the old phase"
        )
    )]
    fn want(&mut self) {
        self.token = self.token.wrapping_add(1);
        self.waited = 0;
        self.phase = Phase::Wanted;
    }

    fn advance(&mut self) -> Option<Result<Picture, String>> {
        match core::mem::take(&mut self.phase) {
            Phase::Idle => self.want(),
            // Or the input after the check would land in an update with no time.
            #[cfg(feature = "record")]
            Phase::Ready(picture) if !self.clock_stopped => return Some(picture),
            waiting => {
                self.waited += 1;
                if self.waited > MAX_PICTURE_FRAMES {
                    return Some(Err(format!(
                        "no picture came back after {MAX_PICTURE_FRAMES} frames: is there a \
                         (software) Vulkan driver, and is WGPU_BACKEND set?"
                    )));
                }
                self.phase = waiting;
            }
        }
        None
    }
}

#[cfg(feature = "record")]
impl Pictures {
    pub(crate) fn refuse_baselines(&mut self, why: Option<String>) {
        self.refusal = why;
    }

    pub(crate) fn begin_taking(&mut self) -> Option<u32> {
        matches!(self.phase, Phase::Wanted).then(|| {
            self.phase = Phase::Requested;
            self.token
        })
    }

    pub(crate) const fn is_in_flight(&self) -> bool {
        matches!(self.phase, Phase::Wanted | Phase::Requested)
    }

    pub(crate) const fn set_clock_stopped(&mut self, stopped: bool) {
        self.clock_stopped = stopped;
    }

    pub(crate) const fn is_wanted(&self) -> bool {
        matches!(self.phase, Phase::Wanted)
    }

    /// One for another request is dropped.
    pub(crate) fn deliver(&mut self, token: u32, picture: Result<Picture, String>) {
        if token == self.token && matches!(self.phase, Phase::Requested) {
            self.phase = Phase::Ready(picture);
        }
    }

    pub(crate) fn hide(&mut self, hidden: Vec<(Entity, Visibility)>) {
        self.hidden = hidden;
    }

    pub(crate) fn take_hidden(&mut self) -> Vec<(Entity, Visibility)> {
        core::mem::take(&mut self.hidden)
    }
}

#[derive(Debug)]
struct Finding {
    record: ScreenshotRecord,
    /// What a mismatch writes: the picture taken, and what differs.
    pictures: Option<(Picture, Option<Picture>)>,
    /// A mismatch's failure message, and the same without the picture files.
    wordings: Option<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Judgement {
    Holds,
    Fails(String),
    Broken(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Readiness {
    Waiting,
    /// Per check: whether it is held back until a baseline can be written.
    Ready(Vec<bool>),
}

/// Each screenshot in `check`, and how many [`Check::Not`] it is inside.
fn screenshots(check: &Check) -> Vec<(&Check, usize)> {
    let mut found = Vec::new();
    let mut stack = vec![(check, 0)];
    while let Some((check, nots)) = stack.pop() {
        if matches!(check, Check::Screenshot { .. }) {
            found.push((check, nots));
        }
        let nots = nots + usize::from(matches!(check, Check::Not(_)));
        stack.extend(check.children().iter().rev().map(|inner| (inner, nots)));
    }
    found
}

/// A baseline written inside [`Check::Within`] is the picture of the last frame
/// of the wait, so the check is not asked before then.
fn holds_back(check: &Check, waited: u32, within: u16, folder: &Path, update: bool) -> bool {
    match check {
        Check::Not(_) => false,
        Check::Within(frames, inner) => {
            holds_back(inner, waited, within.max(*frames), folder, update)
        }
        Check::Screenshot {
            name, tolerance, ..
        } => {
            waited < u32::from(within)
                && name_problem(name).is_none()
                && tolerance.problem().is_none()
                && (update || !folder.join(format!("{name}.png")).exists())
        }
        other => other
            .children()
            .iter()
            .any(|inner| holds_back(inner, waited, within, folder, update)),
    }
}

/// One picture serves all the checks: asked one by one, each would take the next
/// one's and starve it.
pub(crate) fn prepare(
    world: &mut World,
    checks: &[&Check],
    waited: u32,
    directory: Option<&Path>,
    scenario: &str,
    records: &mut Vec<ScreenshotRecord>,
) -> Readiness {
    let none_held = Readiness::Ready(vec![false; checks.len()]);
    if !checks.iter().any(|check| check.has_screenshot()) {
        return none_held;
    }
    let Some(mut pictures) = world.get_resource_mut::<Pictures>() else {
        return none_held;
    };
    let Some(picture) = pictures.advance() else {
        return Readiness::Waiting;
    };
    let refusal = pictures.refusal.clone();
    let update = world
        .get_resource::<ScreenshotSettings>()
        .is_some_and(|settings| settings.update);
    let folder = directory
        .unwrap_or_else(|| Path::new("."))
        .join(directory_name(scenario));
    // Before the claim, which writes to the folder.
    let claim = refusal.map_or_else(|| claim_directory(&folder, scenario), Err);
    let held: Vec<bool> = checks
        .iter()
        .map(|check| {
            picture.is_ok() && claim.is_ok() && holds_back(check, waited, 0, &folder, update)
        })
        .collect();
    let mut judgements = Vec::new();
    let mut found = Vec::new();
    let asked = checks.iter().zip(&held).enumerate();
    let asked = asked.filter(|(_, (_, held))| !**held);
    for (index, (part, nots)) in asked
        .flat_map(|(index, (check, _))| screenshots(check).into_iter().map(move |s| (index, s)))
    {
        let Check::Screenshot {
            name,
            of,
            tolerance,
        } = part
        else {
            continue;
        };
        let negated = nots > 0;
        let judgement = match &picture {
            Ok(_) if claim.is_err() => Judgement::Broken(claim.clone().err().unwrap_or_default()),
            // Comparing with the file this run wrote would pass and drop `Created`.
            Ok(_) if !update && is_created(records, name) => Judgement::Broken(format!(
                "there was no baseline `{name}` before this run: look at the picture the first \
                 check wrote, and run again to compare"
            )),
            Ok(picture) => {
                let (judgement, finding) = judge(
                    world,
                    picture,
                    name,
                    of.as_ref(),
                    *tolerance,
                    &folder,
                    Mode { update, negated },
                );
                match finding {
                    // Or its expected mismatch would hide that the baseline was updated.
                    Some(_) if update && negated => {}
                    // The difference an odd number of `Not` asks for is no mismatch to keep.
                    Some(Finding {
                        record:
                            ScreenshotRecord {
                                result: ScreenshotResult::Mismatch { .. },
                                ..
                            },
                        ..
                    }) if !nots.is_multiple_of(2) => {}
                    // At once, for `is_created` to see it.
                    Some(Finding { record, .. })
                        if !update && record.result == ScreenshotResult::Created =>
                    {
                        put(records, record);
                    }
                    Some(finding) => found.push((index, finding)),
                    None => {}
                }
                judgement
            }
            Err(message) => Judgement::Broken(message.clone()),
        };
        judgements.push((part.clone(), negated, judgement));
    }
    if let Some(mut pictures) = world.get_resource_mut::<Pictures>() {
        pictures.judgements = judgements;
        pictures.found = found;
    }
    Readiness::Ready(held)
}

fn is_created(records: &[ScreenshotRecord], name: &str) -> bool {
    records
        .iter()
        .any(|record| record.name == name && record.result == ScreenshotResult::Created)
}

fn put(records: &mut Vec<ScreenshotRecord>, record: ScreenshotRecord) {
    // An update run that asks again rewrites its own new baseline.
    if record.result == ScreenshotResult::Updated && is_created(records, &record.name) {
        return;
    }
    records.retain(|earlier| earlier.name != record.name);
    records.push(record);
}

/// For a check polled again: asked in the update that judged it, or each poll costs two frames.
pub(crate) fn request_next(world: &mut World) {
    if let Some(mut pictures) = world.get_resource_mut::<Pictures>() {
        pictures.want();
    }
}

/// Takes what [`prepare`] found into the report, once `outcomes` says which
/// checks settled. A mismatch of a pending or passing check is dropped.
/// Diagnostics are written and removed only here, along with their record.
pub(crate) fn conclude(
    world: &mut World,
    outcomes: &mut [Option<Outcome>],
    records: &mut Vec<ScreenshotRecord>,
) {
    let Some(mut pictures) = world.get_resource_mut::<Pictures>() else {
        return;
    };
    pictures.judgements.clear();
    // Per check of this call: the mismatch wordings whose files were written.
    let mut written: Vec<(usize, String)> = Vec::new();
    for (
        index,
        Finding {
            record,
            pictures: taken,
            wordings,
        },
    ) in core::mem::take(&mut pictures.found)
    {
        let outcome = outcomes.get_mut(index).and_then(Option::as_mut);
        let mismatch = matches!(record.result, ScreenshotResult::Mismatch { .. });
        if mismatch && matches!(outcome, None | Some(Outcome::Pass)) {
            continue;
        }
        let failed = matches!(outcome, Some(Outcome::Fail(_)));
        if pictures.is_mismatched(&record.name) {
            if let Some(Outcome::Fail(message)) = outcome
                && mismatch
            {
                // These pictures are not written, so the message may not name them.
                if let Some((named, unnamed)) = &wordings {
                    let kept = written
                        .iter()
                        .find(|(check, kept)| *check == index && kept.contains(named.as_str()));
                    *message = unname(message, named, unnamed, kept.map(|(_, kept)| kept.as_str()));
                }
                let note = format!(
                    "; `{}` keeps the pictures of its first mismatch",
                    record.name
                );
                if !message.ends_with(&note) {
                    message.push_str(&note);
                }
            }
            continue;
        }
        if let Err(error) = write_diagnostics(&record, taken.as_ref()) {
            if let Some(outcome) = outcome {
                *outcome = Outcome::Fail(error);
            }
            continue;
        }
        if mismatch && failed {
            pictures.mismatched.push(record.name.clone());
            written.extend(wordings.map(|(named, _)| (index, named)));
        }
        put(records, record);
    }
}

/// `kept` holds `named` as a part or as a whole: replacing inside it would
/// drop the names of files that were written.
fn unname(message: &str, named: &str, unnamed: &str, kept: Option<&str>) -> String {
    let Some(kept) = kept else {
        return message.replace(named, unnamed);
    };
    message
        .split(kept)
        .map(|part| part.replace(named, unnamed))
        .collect::<Vec<_>>()
        .join(kept)
}

fn write_diagnostics(
    record: &ScreenshotRecord,
    taken: Option<&(Picture, Option<Picture>)>,
) -> Result<(), String> {
    let (actual_path, diff_path) = diagnostic_paths(&record.baseline, &record.name);
    match record.result {
        ScreenshotResult::Mismatch { .. } => {
            let Some((actual, diff)) = taken else {
                return Ok(());
            };
            write_png(&actual_path, actual)?;
            if let Some(diff) = diff {
                write_png(&diff_path, diff)?;
            } else {
                remove_stale(&diff_path);
            }
        }
        ScreenshotResult::Matched | ScreenshotResult::Updated | ScreenshotResult::Created => {
            remove_stale(&actual_path);
            remove_stale(&diff_path);
        }
    }
    Ok(())
}

pub(super) fn verdict(world: &World, check: &Check, negated: bool) -> Verdict {
    let Some(pictures) = world.get_resource::<Pictures>() else {
        return Verdict::Unavailable(
            "a screenshot needs the renderer, which only the recorder has (feature `record`)"
                .into(),
        );
    };
    match pictures
        .judgements
        .iter()
        .find(|(judged, under_not, _)| judged == check && *under_not == negated)
    {
        Some((.., Judgement::Holds)) => Verdict::Holds,
        Some((.., Judgement::Fails(message))) => Verdict::Fails(message.clone()),
        Some((.., Judgement::Broken(message))) => Verdict::Broken(message.clone()),
        None => Verdict::Broken("no picture was taken for this check".into()),
    }
}

/// A quarter-turned node has corners off by float noise, which would widen the
/// crop by a whole pixel.
const EDGE_EPSILON: f32 = 1e-3;

/// The upright bounding box under the complete [`UiGlobalTransform`], widened
/// to whole pixels and clipped to the camera's viewport, in pixels of the render target.
fn node_rectangle(world: &World, node: Entity) -> Option<(UVec2, UVec2)> {
    let computed = world.get::<ComputedNode>(node)?;
    let transform = world.get::<UiGlobalTransform>(node)?.affine();
    let (left_top, size) = bounds(transform, computed.size());
    Some(PointerSpace::of(world, node, computed).to_target(left_top, size))
}

fn bounds(transform: Affine2, size: Vec2) -> (UVec2, UVec2) {
    let half = size / 2.0;
    let (low, high) = [
        Vec2::new(-half.x, -half.y),
        Vec2::new(half.x, -half.y),
        Vec2::new(-half.x, half.y),
        half,
    ]
    .into_iter()
    .map(|corner| transform.transform_point2(corner))
    .fold((Vec2::MAX, Vec2::MIN), |(low, high), point| {
        (low.min(point), high.max(point))
    });
    let top_left = (low + EDGE_EPSILON).floor().max(Vec2::ZERO);
    let bottom_right = (high - EDGE_EPSILON).ceil().max(Vec2::ZERO);
    (
        top_left.as_uvec2(),
        (bottom_right - top_left).max(Vec2::ZERO).as_uvec2(),
    )
}

#[derive(Debug, Clone, Copy, Default)]
struct Mode {
    update: bool,
    /// Inside a [`Check::Not`], which never writes a baseline.
    negated: bool,
}

fn judge(
    world: &World,
    picture: &Picture,
    name: &str,
    of: Option<&Target>,
    tolerance: Tolerance,
    folder: &Path,
    mode: Mode,
) -> (Judgement, Option<Finding>) {
    if let Some(problem) = name_problem(name).or_else(|| tolerance.problem()) {
        return (Judgement::Broken(problem), None);
    }
    let cropped;
    let actual = if let Some(target) = of {
        let node = match widget::node(world, target, Detail::Full) {
            Lookup::Found(node) => node,
            Lookup::Missing(message) => return (Judgement::Fails(message), None),
            Lookup::Ambiguous(message) | Lookup::NotANode(message) => {
                return (Judgement::Broken(message), None);
            }
        };
        if let Err(message) = require_ui_node(world, target, node) {
            return (Judgement::Broken(message), None);
        }
        let Some((left_top, size)) = node_rectangle(world, node) else {
            return (
                Judgement::Fails(format!(
                    "{} has no place on screen yet",
                    target_words(world, target)
                )),
                None,
            );
        };
        let Some(part) = picture.crop(left_top, size) else {
            return (
                Judgement::Fails(format!(
                    "{} is outside the picture",
                    target_words(world, target)
                )),
                None,
            );
        };
        cropped = part;
        &cropped
    } else {
        picture
    };
    let baseline = folder.join(format!("{name}.png"));
    let outcome = compare(actual, name, &baseline, tolerance, mode);
    let finding = |result, pictures| Finding {
        record: ScreenshotRecord {
            name: name.to_owned(),
            baseline: baseline.clone(),
            result,
        },
        pictures,
        wordings: None,
    };
    match outcome {
        Ok(Compared::Matched) => (
            Judgement::Holds,
            Some(finding(ScreenshotResult::Matched, None)),
        ),
        Ok(Compared::Updated) => (
            Judgement::Holds,
            Some(finding(ScreenshotResult::Updated, None)),
        ),
        Ok(Compared::Added) => (
            Judgement::Holds,
            Some(finding(ScreenshotResult::Created, None)),
        ),
        // Not `Fails`: `Within` would retry against the new file and `Not` would pass.
        Ok(Compared::Created) => (
            Judgement::Broken(format!(
                "there is no baseline `{}`: this picture was written there; look at it, and run \
                 again to compare",
                baseline.display()
            )),
            Some(finding(ScreenshotResult::Created, None)),
        ),
        Ok(Compared::Differs {
            message,
            summary,
            actual,
            diff,
            pictures,
        }) => {
            let mut named = format!("{message}; the picture is in `{}`", actual.display());
            if let Some(diff) = &diff {
                named = format!("{named}, what differs in `{}`", diff.display());
            }
            let result = ScreenshotResult::Mismatch {
                actual,
                diff,
                summary,
            };
            let finding = Finding {
                wordings: Some((named.clone(), message)),
                ..finding(result, Some(pictures))
            };
            (Judgement::Fails(named), Some(finding))
        }
        Err(message) => (Judgement::Broken(message), None),
    }
}

enum Compared {
    Matched,
    Updated,
    /// Written by an update run where there was none.
    Added,
    Created,
    Differs {
        message: String,
        summary: String,
        actual: PathBuf,
        diff: Option<PathBuf>,
        pictures: (Picture, Option<Picture>),
    },
}

fn diagnostic_paths(baseline: &Path, name: &str) -> (PathBuf, PathBuf) {
    // Older `<name>.actual.png` files beside the baselines are never touched:
    // one may be a baseline.
    let diagnostics = baseline.with_file_name(DIAGNOSTICS_DIR);
    (
        diagnostics.join(format!("{name}.{ACTUAL_SUFFIX}.png")),
        diagnostics.join(format!("{name}.{DIFF_SUFFIX}.png")),
    )
}

fn compare(
    actual: &Picture,
    name: &str,
    baseline: &Path,
    tolerance: Tolerance,
    mode: Mode,
) -> Result<Compared, String> {
    let (actual_path, diff_path) = diagnostic_paths(baseline, name);
    if mode.update && !mode.negated {
        let existed = baseline.exists();
        write_png(baseline, actual)?;
        return Ok(if existed {
            Compared::Updated
        } else {
            Compared::Added
        });
    }
    if !baseline.exists() {
        if mode.negated {
            return Err(format!(
                "there is no baseline `{}`, and a screenshot inside `Not` never writes one: \
                 record it with a check outside `Not`",
                baseline.display()
            ));
        }
        write_png(baseline, actual)?;
        return Ok(Compared::Created);
    }
    let bytes = fs::read(baseline).map_err(|error| {
        format!(
            "the baseline `{}` cannot be read: {error}",
            baseline.display()
        )
    })?;
    let expected = png::decode(&bytes).map_err(|error| {
        format!(
            "the baseline `{}` is no picture: {error}",
            baseline.display()
        )
    })?;
    if expected.width != actual.width || expected.height != actual.height {
        return Ok(Compared::Differs {
            message: format!(
                "the picture is {}x{} pixels, the baseline `{}` {}x{}",
                actual.width,
                actual.height,
                baseline.display(),
                expected.width,
                expected.height
            ),
            summary: format!(
                "the picture is {}x{} pixels and the baseline {}x{}, so no pixels are compared \
                 (tolerance: {tolerance})",
                actual.width, actual.height, expected.width, expected.height
            ),
            actual: actual_path,
            diff: None,
            pictures: (actual.clone(), None),
        });
    }
    let differing = actual.differing(&expected, tolerance.color);
    let total = actual.rgba.len() / CHANNELS;
    if within_share(differing, total, tolerance.pixels) {
        return Ok(Compared::Matched);
    }
    Ok(Compared::Differs {
        message: format!(
            "{differing} of {total} pixels differ from the baseline `{}` by more than {} in a \
             channel (up to {}% may)",
            baseline.display(),
            tolerance.color,
            tolerance.pixels * 100.0
        ),
        summary: format!("{differing} of {total} pixels differ (tolerance: {tolerance})"),
        actual: actual_path,
        diff: Some(diff_path),
        pictures: (actual.clone(), Some(expected.diff(actual, tolerance.color))),
    })
}

fn within_share(differing: usize, total: usize, share: f64) -> bool {
    // Counts are exact in `f64`; over four billion pixels compare as that many.
    let count = |pixels: usize| f64::from(u32::try_from(pixels).unwrap_or(u32::MAX));
    count(differing) <= count(total) * share
}

fn write_png(path: &Path, picture: &Picture) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("`{}` cannot be made: {error}", parent.display()))?;
    }
    let bytes = png::encode(picture)?;
    fs::write(path, bytes)
        .map_err(|error| format!("`{}` cannot be written: {error}", path.display()))
}

fn remove_stale(picture: &Path) {
    // A missing file is the usual case; one that cannot be removed only leaves
    // an old picture.
    let _ = fs::remove_file(picture);
}

#[cfg(feature = "record")]
mod png {
    use alloc::{string::String, vec::Vec};

    use super::Picture;
    use crate::capture::Frame;

    pub(super) fn encode(picture: &Picture) -> Result<Vec<u8>, String> {
        Frame::new(picture.width, picture.height, picture.rgba.clone())
            .ok_or_else(|| "the picture's size does not fit its pixels".to_owned())?
            .to_png()
            .map_err(|error| error.to_string())
    }

    pub(super) fn decode(bytes: &[u8]) -> Result<Picture, String> {
        let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map_err(|error| error.to_string())?
            .to_rgba8();
        Ok(Picture {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        })
    }
}

#[cfg(not(feature = "record"))]
mod png {
    use alloc::{string::String, vec::Vec};

    use super::Picture;

    const NEEDS_RECORD: &str = "reading and writing pictures needs feature `record`";

    pub(super) fn encode(_: &Picture) -> Result<Vec<u8>, String> {
        Err(NEEDS_RECORD.into())
    }

    pub(super) fn decode(_: &[u8]) -> Result<Picture, String> {
        Err(NEEDS_RECORD.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HeadlessPlugins, targets::Target, test_dir::TestDir};
    use bevy::{
        camera::Viewport,
        prelude::*,
        ui::{UiTransform, px},
    };

    const LAYOUT_FRAMES: u8 = 3;

    #[test]
    fn a_quarter_turn_swaps_the_width_and_height_of_the_crop() {
        let turned =
            Affine2::from_angle_translation(core::f32::consts::FRAC_PI_2, Vec2::new(100.0, 50.0));
        let (top_left, size) = bounds(turned, Vec2::new(40.0, 20.0));
        assert_eq!((top_left, size), (UVec2::new(90, 30), UVec2::new(20, 40)));
    }

    #[test]
    fn a_scale_grows_the_crop_about_the_center() {
        let scaled =
            Affine2::from_scale_angle_translation(Vec2::new(2.0, 0.5), 0.0, Vec2::new(100.0, 50.0));
        let (top_left, size) = bounds(scaled, Vec2::new(40.0, 20.0));
        assert_eq!((top_left, size), (UVec2::new(60, 45), UVec2::new(80, 10)));
    }

    #[test]
    fn a_turn_of_forty_five_degrees_is_cropped_to_the_upright_bounding_box() {
        let turned =
            Affine2::from_angle_translation(core::f32::consts::FRAC_PI_4, Vec2::new(50.0, 50.0));
        let (top_left, size) = bounds(turned, Vec2::new(20.0, 20.0));
        assert_eq!((top_left, size), (UVec2::new(35, 35), UVec2::new(30, 30)));
    }

    #[test]
    fn a_node_partly_left_of_the_picture_is_clipped_to_its_visible_part() {
        let (top_left, size) = bounds(
            Affine2::from_translation(Vec2::new(5.0, 20.0)),
            Vec2::new(30.0, 10.0),
        );
        assert_eq!((top_left, size), (UVec2::new(0, 15), UVec2::new(20, 10)));
    }

    #[test]
    fn the_crop_of_a_transformed_node_is_read_from_the_world() {
        let mut world = World::new();
        // A physical scale factor of 2 makes the computed size physical already.
        let node = world
            .spawn((
                ComputedNode {
                    size: Vec2::new(80.0, 40.0),
                    ..ComputedNode::default()
                },
                UiGlobalTransform::from(Affine2::from_angle_translation(
                    core::f32::consts::FRAC_PI_2,
                    Vec2::new(200.0, 100.0),
                )),
            ))
            .id();
        assert_eq!(
            node_rectangle(&world, node),
            Some((UVec2::new(180, 60), UVec2::new(40, 80)))
        );
    }

    #[test]
    fn a_screenshot_of_an_entity_outside_the_ui_is_broken() {
        let mut world = World::new();
        world.spawn(Name::new("lens"));
        let (judgement, record) = judge(
            &world,
            &Picture::filled(4, 4, [0; 4]),
            "lens",
            Some(&Target::name("lens")),
            Tolerance::default(),
            Path::new("unused"),
            Mode::default(),
        );
        assert!(
            matches!(&judgement, Judgement::Broken(message) if message.ends_with("not a UI node")),
        );
        assert!(record.is_none());
    }

    fn laid_out_child_rectangle(
        transform: UiTransform,
        scale_factor: f32,
        viewport: Option<Viewport>,
    ) -> Option<(UVec2, UVec2)> {
        let mut app = App::new();
        app.add_plugins(HeadlessPlugins::default().with_scale_factor(scale_factor));
        app.finish();
        app.cleanup();
        app.world_mut().spawn((
            Camera2d,
            Camera {
                viewport,
                ..Camera::default()
            },
        ));
        let child = app
            .world_mut()
            .spawn(Node {
                position_type: PositionType::Absolute,
                left: px(20),
                top: px(10),
                width: px(40),
                height: px(30),
                ..Node::default()
            })
            .id();
        app.world_mut()
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: px(50),
                    top: px(50),
                    width: px(200),
                    height: px(100),
                    ..Node::default()
                },
                transform,
            ))
            .add_child(child);
        for _ in 0..LAYOUT_FRAMES {
            app.update();
        }
        node_rectangle(app.world(), child)
    }

    #[test]
    fn a_child_of_a_parent_turned_a_quarter_turn_is_cropped_with_width_and_height_swapped() {
        let rectangle =
            laid_out_child_rectangle(UiTransform::from_rotation(Rot2::degrees(90.0)), 1.0, None);
        assert_eq!(rectangle, Some((UVec2::new(160, 20), UVec2::new(30, 40))));
    }

    #[test]
    fn a_child_of_a_scaled_parent_is_cropped_to_the_scaled_box_clipped_to_the_picture() {
        let rectangle =
            laid_out_child_rectangle(UiTransform::from_scale(Vec2::splat(2.0)), 1.0, None);
        assert_eq!(rectangle, Some((UVec2::new(0, 20), UVec2::new(70, 60))));
    }

    #[test]
    fn at_a_physical_scale_factor_of_two_the_crop_is_in_physical_pixels() {
        let rectangle =
            laid_out_child_rectangle(UiTransform::from_rotation(Rot2::degrees(90.0)), 2.0, None);
        assert_eq!(rectangle, Some((UVec2::new(320, 40), UVec2::new(60, 80))));
    }

    fn viewport_at_300_60(physical_size: UVec2) -> Viewport {
        Viewport {
            physical_position: UVec2::new(300, 60),
            physical_size,
            ..Viewport::default()
        }
    }

    #[test]
    fn the_crop_under_an_offset_viewport_is_moved_by_its_corner() {
        let rectangle = laid_out_child_rectangle(
            UiTransform::IDENTITY,
            1.0,
            Some(viewport_at_300_60(UVec2::new(400, 300))),
        );
        assert_eq!(rectangle, Some((UVec2::new(370, 120), UVec2::new(40, 30))));
    }

    #[test]
    fn the_crop_is_clipped_to_an_offset_viewport() {
        let partly = laid_out_child_rectangle(
            UiTransform::IDENTITY,
            1.0,
            Some(viewport_at_300_60(UVec2::new(90, 75))),
        );
        assert_eq!(partly, Some((UVec2::new(370, 120), UVec2::new(20, 15))));
        let outside = laid_out_child_rectangle(
            UiTransform::IDENTITY,
            1.0,
            Some(viewport_at_300_60(UVec2::new(60, 75))),
        );
        assert_eq!(outside, Some((UVec2::new(360, 120), UVec2::new(0, 15))));
    }

    fn mismatch(differing: u32) -> (Finding, String, String) {
        let unnamed = format!("{differing} of 1200 pixels differ");
        let named = format!("{unnamed}; the picture is in `home.actual.png`");
        let finding = Finding {
            record: ScreenshotRecord {
                name: "home".into(),
                baseline: "home.png".into(),
                result: ScreenshotResult::Mismatch {
                    actual: "home.actual.png".into(),
                    diff: None,
                    summary: unnamed.clone(),
                },
            },
            pictures: None,
            wordings: Some((named.clone(), unnamed.clone())),
        };
        (finding, named, unnamed)
    }

    #[test]
    fn a_later_wording_that_ends_the_first_or_holds_it_leaves_the_names_of_the_first() {
        for (first, later) in [(11, 1), (1, 11)] {
            let (first, first_named, _) = mismatch(first);
            let (later, later_named, later_unnamed) = mismatch(later);
            let mut world = World::new();
            world.insert_resource(Pictures {
                found: vec![(0, first), (0, later)],
                ..Pictures::default()
            });
            let mut outcomes = [Some(Outcome::Fail(format!("{first_named}; {later_named}")))];
            conclude(&mut world, &mut outcomes, &mut Vec::new());
            assert_eq!(
                outcomes,
                [Some(Outcome::Fail(format!(
                    "{first_named}; {later_unnamed}; `home` keeps the pictures of its first \
                     mismatch"
                )))]
            );
        }
    }

    #[test]
    fn a_picture_differs_only_past_the_color_tolerance() {
        let a = Picture::filled(4, 4, [100, 100, 100, 255]);
        let near = Picture::filled(4, 4, [102, 99, 100, 255]);
        let far = Picture::filled(4, 4, [110, 100, 100, 255]);
        assert_eq!(a.differing(&near, 2), 0);
        assert_eq!(a.differing(&far, 2), 16);
    }

    #[test]
    fn a_crop_is_clipped_to_the_picture_and_empty_outside_it() {
        let a = Picture::filled(10, 10, [1, 2, 3, 255]);
        let part = a
            .crop(UVec2::new(8, 8), UVec2::new(5, 5))
            .unwrap_or_else(|| a.clone());
        assert_eq!((part.width, part.height), (2, 2));
        assert!(a.crop(UVec2::new(10, 0), UVec2::new(3, 3)).is_none());
    }

    #[test]
    fn a_diff_marks_the_pixels_that_differ_and_dims_the_rest() {
        let a = Picture::filled(2, 1, [90, 90, 90, 255]);
        let mut b = a.clone();
        if let Some(byte) = b.rgba.first_mut() {
            *byte = 200;
        }
        let diff = a.diff(&b, 0);
        assert_eq!(diff.pixel(0, 0), Some(&DIFF_COLOR[..]));
        assert_eq!(diff.pixel(1, 0), Some(&[30, 30, 30, 255][..]));
    }

    #[test]
    fn a_share_of_pixels_is_allowed_to_differ() {
        assert!(within_share(0, 1000, 0.0));
        assert!(!within_share(1, 1000, 0.0));
        assert!(within_share(10, 1000, 0.0105));
        assert!(!within_share(11, 1000, 0.0105));
        assert!(within_share(1000, 1000, 1.0));
    }

    #[test]
    fn names_that_cannot_be_files_are_refused() {
        assert!(name_problem("home").is_none());
        for bad in ["", ".hidden", "a/b", "a\\b", "c:d"] {
            assert!(name_problem(bad).is_some(), "{bad:?}");
        }
    }

    #[test]
    fn a_tolerance_outside_zero_to_one_is_refused() {
        assert!(Tolerance::default().problem().is_none());
        assert!(Tolerance::default().with_pixels(1.5).problem().is_some());
        assert!(
            Tolerance::default()
                .with_pixels(f64::NAN)
                .problem()
                .is_some()
        );
    }

    #[test]
    fn a_scenarios_directory_is_its_name_made_safe() {
        assert_eq!(
            directory_name("Click the Pause [dark]!"),
            "click-the-pause-dark"
        );
        assert_eq!(directory_name("???"), "scenario");
    }

    fn scratch(test: &str) -> TestDir {
        TestDir::new(&format!("claims-{test}"))
    }

    #[test]
    fn scenarios_whose_names_make_the_same_directory_do_not_share_it() {
        let dir = scratch("collision");
        let folder = dir.join(directory_name("A B"));
        assert_eq!(directory_name("A B"), directory_name("A-B"));
        assert!(claim_directory(&folder, "A B").is_ok());
        assert!(claim_directory(&folder, "A B").is_ok());
        let refused = claim_directory(&folder, "A-B").err().unwrap_or_default();
        assert!(
            refused.contains("`A B`") && refused.contains("`A-B`"),
            "{refused}"
        );
    }

    #[test]
    fn variants_whose_labels_make_the_same_directory_do_not_share_it() {
        let dir = scratch("variant-collision");
        let folder = dir.join(directory_name("Home [dark mode]"));
        assert!(claim_directory(&folder, "Home [dark mode]").is_ok());
        assert!(claim_directory(&folder, "Home [dark-mode]").is_err());
    }

    #[test]
    fn a_directory_of_baselines_from_before_owners_were_recorded_is_adopted() {
        let dir = scratch("legacy");
        let folder = dir.join("home");
        assert!(fs::create_dir_all(&folder).is_ok());
        assert!(fs::write(folder.join("home.png"), b"x").is_ok());
        assert!(claim_directory(&folder, "Home").is_ok());
        assert!(claim_directory(&folder, "HOME").is_err());
    }

    #[test]
    fn a_screenshot_check_is_skipped_where_there_is_no_renderer() {
        use crate::{Outcome, Scenario};

        let report = Scenario::new("no renderer")
            .expect_check(Check::screenshot("home"))
            .expect_check(!Check::screenshot("home"))
            .run_headless();
        assert!(report.passed(), "{:?}", report.failures());
        assert_eq!(
            report
                .checks
                .iter()
                .map(|check| check.outcome.clone())
                .collect::<Vec<_>>(),
            vec![Outcome::Skipped, Outcome::Skipped]
        );
        assert_eq!(report.screenshots.len(), 0);
    }

    #[test]
    fn a_screenshot_check_is_read_from_a_file_and_written_back() {
        let text =
            r#"Screenshot(name: "home", of: Name("Bar"), tolerance: (color: 4, pixels: 0.01))"#;
        let parsed = ron::from_str::<Check>(text);
        assert_eq!(
            parsed.ok(),
            Some(
                Check::screenshot_of("home", Target::name("Bar"))
                    .with_tolerance(Tolerance::default().with_color(4).with_pixels(0.01))
            )
        );
        let bare = ron::from_str::<Check>(r#"Screenshot(name: "home")"#);
        assert_eq!(bare.ok(), Some(Check::screenshot("home")));
        let written = ron::to_string(&Check::screenshot("home")).unwrap_or_default();
        assert_eq!(written, r#"Screenshot(name:"home")"#);
        assert!(ron::from_str::<Check>(r#"Screenshot(name: "x", tolerance: (colur: 1))"#).is_err());
    }

    #[test]
    fn a_screenshot_with_a_bad_name_or_tolerance_fails_to_load() {
        let types = bevy::reflect::TypeRegistry::default();
        assert!(Check::screenshot("a/b").problem(&types).is_err());
        assert!(
            Check::screenshot("ok")
                .with_tolerance(Tolerance::default().with_pixels(2.0))
                .problem(&types)
                .is_err()
        );
        assert!(Check::screenshot("ok").problem(&types).is_ok());
    }
}

#[cfg(all(test, feature = "record"))]
mod flow {
    use bevy::{
        app::{App, Last},
        ecs::{
            resource::Resource,
            schedule::IntoScheduleConfigs,
            system::{Res, ResMut},
        },
        prelude::{BackgroundColor, Camera2d, Color, Name, Node},
        ui::{PositionType, px},
    };

    use super::*;
    use crate::{Scenario, Step, player::ScenarioSystems, test_dir::TestDir};

    /// Frames after which the UI has settled: past the first picture, well
    /// within the waits below.
    const SETTLES_AFTER: u32 = 8;
    const WAIT: u16 = 20;
    const UNSETTLED: [u8; 4] = [90, 90, 90, 255];
    const SETTLED: [u8; 4] = [10, 20, 30, 255];

    #[derive(Resource)]
    struct Paint([u8; 4]);

    #[derive(Resource)]
    struct Settling {
        frames: u32,
        settled: [u8; 4],
    }

    fn settle(settling: Option<ResMut<Settling>>, mut paint: ResMut<Paint>) {
        if let Some(mut settling) = settling {
            settling.frames += 1;
            if settling.frames > SETTLES_AFTER {
                paint.0 = settling.settled;
            }
        }
    }

    fn fake_renderer(paint: Res<Paint>, mut pictures: ResMut<Pictures>) {
        if let Some(token) = pictures.begin_taking() {
            pictures.deliver(
                token,
                Ok(Picture::filled(
                    crate::DEFAULT_WINDOW_SIZE.0,
                    crate::DEFAULT_WINDOW_SIZE.1,
                    paint.0,
                )),
            );
        }
    }

    fn directory(test: &str) -> TestDir {
        TestDir::new(&format!("screenshots-{test}"))
    }

    fn run(dir: &Path, check: &Check, color: [u8; 4], update: bool) -> crate::ScenarioReport {
        run_all(dir, core::slice::from_ref(check), color, update)
    }

    fn run_all(
        dir: &Path,
        checks: &[Check],
        color: [u8; 4],
        update: bool,
    ) -> crate::ScenarioReport {
        play(dir, checks, color, None, update)
    }

    fn run_settling(dir: &Path, checks: &[Check], update: bool) -> crate::ScenarioReport {
        play(dir, checks, UNSETTLED, Some(SETTLED), update)
    }

    fn play(
        dir: &Path,
        checks: &[Check],
        color: [u8; 4],
        settled: Option<[u8; 4]>,
        update: bool,
    ) -> crate::ScenarioReport {
        let mut scenario = home_screen(dir);
        for check in checks {
            scenario = scenario.expect_check(check.clone());
        }
        run_scenario(&scenario, color, settled, update)
    }

    fn home_screen(dir: &Path) -> Scenario {
        home_screen_named("Home screen", dir)
    }

    fn home_screen_named(name: &str, dir: &Path) -> Scenario {
        Scenario::new(name).with_base_dir(dir).setup(|world| {
            world.spawn(Camera2d);
            world.spawn((
                Name::new("Bar"),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(10),
                    top: px(20),
                    width: px(30),
                    height: px(40),
                    ..Node::default()
                },
                BackgroundColor(Color::WHITE),
            ));
        })
    }

    fn run_scenario(
        scenario: &Scenario,
        color: [u8; 4],
        settled: Option<[u8; 4]>,
        update: bool,
    ) -> crate::ScenarioReport {
        let mut app: App = scenario.headless_app();
        app.init_resource::<Pictures>()
            .insert_resource(ScreenshotSettings { update })
            .insert_resource(Paint(color))
            .add_systems(
                Last,
                (settle, fake_renderer)
                    .chain()
                    .after(ScenarioSystems::Trace),
            );
        if let Some(settled) = settled {
            app.insert_resource(Settling { frames: 0, settled });
        }
        scenario.run_in(&mut app)
    }

    fn requested(pictures: &mut Pictures) -> u32 {
        assert!(pictures.advance().is_none(), "asks for a picture");
        pictures.begin_taking().unwrap_or_else(|| {
            unreachable!("a picture was just asked for");
        })
    }

    #[test]
    fn a_picture_for_an_earlier_request_is_dropped() {
        let mut pictures = Pictures::default();
        let stopped = requested(&mut pictures);
        pictures.reset();
        let current = requested(&mut pictures);
        let picture = |shade| Ok(Picture::filled(1, 1, [shade; 4]));

        pictures.deliver(stopped, picture(1));
        assert!(pictures.advance().is_none(), "the late one is not taken");
        pictures.deliver(current, picture(2));
        assert_eq!(pictures.advance(), Some(picture(2)));
    }

    #[test]
    fn a_picture_that_never_comes_back_is_given_up_on() {
        let mut pictures = Pictures::default();
        requested(&mut pictures);
        for frame in 1..=MAX_PICTURE_FRAMES {
            assert!(pictures.advance().is_none(), "gave up after {frame} frames");
        }
        let gave_up = pictures.advance();
        assert!(
            matches!(&gave_up, Some(Err(message)) if message.contains("no picture came back")),
            "{gave_up:?}"
        );
    }

    #[test]
    fn a_picture_for_a_timed_out_request_is_dropped() {
        let mut pictures = Pictures::default();
        let timed_out = requested(&mut pictures);
        let gave_up = (0..=MAX_PICTURE_FRAMES).find_map(|_| pictures.advance());
        assert!(matches!(gave_up, Some(Err(_))), "{gave_up:?}");
        let current = requested(&mut pictures);
        let picture = |shade| Ok(Picture::filled(1, 1, [shade; 4]));

        pictures.deliver(timed_out, picture(1));
        assert!(pictures.advance().is_none(), "the late one is not taken");
        pictures.deliver(current, picture(2));
        assert_eq!(pictures.advance(), Some(picture(2)));
    }

    #[test]
    fn a_renamed_scenario_passes_with_its_old_baselines_after_doing_what_the_message_says() {
        const RENAMED: &str = "Home Screen";
        let dir = directory("renamed");
        let check = Check::screenshot("home");
        run(&dir, &check, SETTLED, false);
        let renamed = home_screen_named(RENAMED, &dir).expect_check(check);
        let refused = run_scenario(&renamed, SETTLED, None, false);
        let message = refused.failures().join("\n");
        let (_, owner) = message
            .split_once(&format!("write `{RENAMED}` into `"))
            .unwrap_or_default();
        let (owner, _) = owner.split_once('`').unwrap_or_default();
        assert_eq!(
            Path::new(owner),
            dir.join("home-screen/.scenario"),
            "{message}"
        );
        assert!(fs::write(owner, RENAMED).is_ok());
        let report = run_scenario(&renamed, SETTLED, None, false);
        assert!(report.passed(), "{:?}", report.failures());
        assert!(matches!(
            report.screenshots.first().map(|record| &record.result),
            Some(ScreenshotResult::Matched)
        ));
    }

    #[test]
    fn a_missing_baseline_fails_once_and_is_written() {
        let dir = directory("missing");
        let check = Check::screenshot("home");
        let first = run(&dir, &check, [10, 20, 30, 255], false);
        assert!(!first.passed());
        assert!(dir.join("home-screen/home.png").exists());
        assert!(matches!(
            first.screenshots.first().map(|record| &record.result),
            Some(ScreenshotResult::Created)
        ));
        let second = run(&dir, &check, [10, 20, 30, 255], false);
        assert!(second.passed(), "{:?}", second.failures());
        assert!(matches!(
            second.screenshots.first().map(|record| &record.result),
            Some(ScreenshotResult::Matched)
        ));
    }

    #[test]
    fn a_missing_baseline_fails_inside_wrappers() {
        let wrapped = [
            ("within", Check::within(5, Check::screenshot("home"))),
            (
                "any",
                Check::any([Check::screenshot("home"), !Check::shows("absent")]),
            ),
        ];
        for (test, check) in wrapped {
            let dir = directory(&format!("missing-{test}"));
            let report = run(&dir, &check, [10, 20, 30, 255], false);
            assert!(!report.passed(), "{check}");
            assert!(dir.join("home-screen/home.png").exists(), "{check}");
            assert!(
                matches!(
                    report.screenshots.first().map(|record| &record.result),
                    Some(ScreenshotResult::Created)
                ),
                "{check}: {:?}",
                report.screenshots
            );
        }
    }

    #[test]
    fn a_later_check_of_a_new_baseline_does_not_pass_against_it() {
        let home = || Check::screenshot("home");
        let cases = [
            ("again", vec![home(), home()]),
            ("wrapped", vec![home(), Check::all([home()])]),
            ("negated", vec![home(), !home()]),
        ];
        for (test, checks) in cases {
            let dir = directory(&format!("twice-{test}"));
            let report = run_all(&dir, &checks, [10, 20, 30, 255], false);
            assert_eq!(report.checks.len(), 2, "{test}");
            assert!(
                report
                    .checks
                    .iter()
                    .all(|check| matches!(check.outcome, Outcome::Fail(_))),
                "{test}: {:?}",
                report.checks
            );
            assert_eq!(
                report
                    .screenshots
                    .iter()
                    .map(|record| &record.result)
                    .collect::<Vec<_>>(),
                vec![&ScreenshotResult::Created],
                "{test}"
            );
        }
    }

    #[test]
    fn a_changed_color_fails_with_a_picture_and_a_diff() {
        let dir = directory("changed");
        let check = Check::screenshot("home");
        run(&dir, &check, [10, 20, 30, 255], false);
        let report = run(&dir, &check, [10, 20, 90, 255], false);
        assert!(!report.passed());
        let folder = dir.join("home-screen");
        assert!(folder.join(".diagnostics/home.actual.png").exists());
        assert!(folder.join(".diagnostics/home.diff.png").exists());
        assert!(matches!(
            report.screenshots.first().map(|record| &record.result),
            Some(ScreenshotResult::Mismatch { diff: Some(_), summary, .. })
                if summary == "921600 of 921600 pixels differ (tolerance: color 2, 0% of pixels)"
        ));
        let loose = check.with_tolerance(Tolerance::default().with_color(100));
        let accepted = run(&dir, &loose, [10, 20, 90, 255], false);
        assert!(accepted.passed(), "{:?}", accepted.failures());
        assert!(!folder.join(".diagnostics/home.actual.png").exists());
    }

    #[test]
    fn a_matching_check_keeps_an_earlier_mismatch_of_the_same_name() {
        let home = || Check::screenshot("home");
        let loose = || home().with_tolerance(Tolerance::default().with_color(100));
        let cases = [
            ("expects", vec![home(), loose()]),
            ("all", vec![Check::all([home(), loose()])]),
            ("within", vec![Check::within(WAIT, home()), loose()]),
            ("later", vec![home(), Check::within(WAIT, loose())]),
            ("match-first", vec![loose(), home()]),
            ("match-first-all", vec![Check::all([loose(), home()])]),
        ];
        for (test, checks) in cases {
            let dir = directory(&format!("kept-{test}"));
            run(&dir, &home(), [10, 20, 30, 255], false);
            let report = run_all(&dir, &checks, [10, 20, 90, 255], false);
            assert!(!report.passed(), "{test}");
            assert_mismatch_is_kept(&dir, &report, test);
        }
    }

    #[test]
    fn a_difference_that_not_asks_for_is_not_kept_as_a_mismatch() {
        let home = || Check::screenshot("home");
        let wrapped = [
            ("not", !home()),
            ("all", !Check::all([home()])),
            ("thrice", !!!home()),
            ("within", Check::within(WAIT, !home())),
        ];
        for (test, check) in wrapped {
            let dir = directory(&format!("not-differs-{test}"));
            run(&dir, &home(), SETTLED, false);
            let report = run(&dir, &check, UNSETTLED, false);
            assert!(report.passed(), "{test}: {:?}", report.failures());
            assert!(report.screenshots.is_empty(), "{:?}", report.screenshots);
            assert!(!dir.join("home-screen/.diagnostics").exists(), "{test}");
        }
    }

    #[test]
    fn a_passing_not_keeps_an_earlier_match_of_the_same_name() {
        let home = || Check::screenshot("home");
        let dir = directory("not-after-match");
        run(&dir, &home(), UNSETTLED, false);
        let scenario = home_screen(&dir)
            .step(Step::check(home()))
            .step(Step::wait(WAIT))
            .step(Step::check(!home()));
        let report = run_scenario(&scenario, UNSETTLED, Some(SETTLED), false);
        assert!(report.passed(), "{:?}", report.failures());
        assert_eq!(
            report
                .screenshots
                .iter()
                .map(|record| &record.result)
                .collect::<Vec<_>>(),
            vec![&ScreenshotResult::Matched]
        );
    }

    #[test]
    fn a_failing_screenshot_after_a_passing_not_keeps_its_pictures() {
        let home = || Check::screenshot("home");
        let dir = directory("not-before-mismatch");
        run(&dir, &home(), [1, 2, 3, 255], false);
        let scenario = home_screen(&dir)
            .step(Step::check(!home()))
            .step(Step::wait(WAIT))
            .step(Step::check(home()));
        let report = run_scenario(&scenario, UNSETTLED, Some(SETTLED), false);
        assert_mismatch_is_kept(&dir, &report, "not first");
        assert_eq!(
            first_pixel(&dir.join("home-screen/.diagnostics/home.actual.png")),
            Some(SETTLED)
        );
        let failures = format!("{:?}", report.failures());
        assert!(!failures.contains("first mismatch"), "{failures}");
    }

    #[test]
    fn a_passing_any_does_not_keep_the_mismatch_of_an_unmet_screenshot() {
        let home = || Check::screenshot("home");
        let any = || Check::any([home(), !Check::shows("absent")]);
        let wrapped = [
            ("any", any()),
            ("all", Check::all([any()])),
            ("within", Check::within(WAIT, any())),
        ];
        for (test, check) in wrapped {
            let dir = directory(&format!("any-differs-{test}"));
            run(&dir, &home(), SETTLED, false);
            let report = run(&dir, &check, UNSETTLED, false);
            assert!(report.passed(), "{test}: {:?}", report.failures());
            assert!(report.screenshots.is_empty(), "{:?}", report.screenshots);
            assert!(!dir.join("home-screen/.diagnostics").exists(), "{test}");
        }
    }

    #[test]
    fn a_failing_screenshot_after_a_passing_any_keeps_its_pictures() {
        let home = || Check::screenshot("home");
        let any = || Check::any([home(), !Check::shows("absent")]);
        let dir = directory("any-before-mismatch");
        run(&dir, &home(), [1, 2, 3, 255], false);
        let scenario = home_screen(&dir)
            .step(Step::check(any()))
            .step(Step::wait(WAIT))
            .step(Step::check(home()));
        let report = run_scenario(&scenario, UNSETTLED, Some(SETTLED), false);
        assert_mismatch_is_kept(&dir, &report, "any first");
        assert_eq!(
            first_pixel(&dir.join("home-screen/.diagnostics/home.actual.png")),
            Some(SETTLED)
        );
        let failures = format!("{:?}", report.failures());
        assert!(!failures.contains("first mismatch"), "{failures}");

        let together = run_all(&dir, &[any(), home()], SETTLED, false);
        assert_mismatch_is_kept(&dir, &together, "same frame");
    }

    #[test]
    fn a_mismatch_of_a_waiting_check_that_then_passes_is_not_kept() {
        let home = || Check::screenshot("home");
        let other = || Check::screenshot("other");
        let dir = directory("waited-any");
        run(&dir, &home(), [1, 2, 3, 255], false);
        run(&dir, &other(), SETTLED, false);
        let check = Check::within(WAIT, Check::any([home(), other()]));
        let report = run_settling(&dir, &[check], false);
        assert!(report.passed(), "{:?}", report.failures());
        assert_eq!(
            report
                .screenshots
                .iter()
                .map(|record| (record.name.as_str(), &record.result))
                .collect::<Vec<_>>(),
            vec![("other", &ScreenshotResult::Matched)]
        );
        assert!(!dir.join("home-screen/.diagnostics").exists());
    }

    #[test]
    fn a_difference_under_two_nots_is_kept_as_a_mismatch() {
        let home = || Check::screenshot("home");
        let dir = directory("not-twice-differs");
        run(&dir, &home(), SETTLED, false);
        let report = run(&dir, &!!home(), UNSETTLED, false);
        assert!(!report.passed());
        assert_mismatch_is_kept(&dir, &report, "twice");
    }

    #[test]
    fn a_later_mismatch_leaves_the_pictures_of_the_first() {
        let dir = directory("kept-first");
        let home = || Check::screenshot("home");
        run(&dir, &home(), [10, 20, 30, 255], false);
        let actual = dir.join("home-screen/.diagnostics/home.actual.png");
        let checks = [home(), Check::within(WAIT, home())];
        let report = play(&dir, &checks, [10, 20, 90, 255], Some(SETTLED), false);
        assert_mismatch_is_kept(&dir, &report, "settling");
        let report = run_settling(&dir, &checks, false);
        assert_mismatch_is_kept(&dir, &report, "settling");
        assert_eq!(first_pixel(&actual), Some(UNSETTLED));
    }

    #[test]
    fn a_later_mismatch_of_the_same_frame_leaves_the_pictures_of_the_first() {
        let home = || Check::screenshot("home");
        let bar = || Check::screenshot_of("home", Target::name("Bar"));
        let cases = [
            ("expects", vec![home(), bar()]),
            ("any", vec![Check::any([home(), bar()])]),
            ("all", vec![Check::all([home(), bar()])]),
        ];
        for (test, checks) in cases {
            let dir = directory(&format!("same-frame-{test}"));
            run(&dir, &home(), [10, 20, 30, 255], false);
            let report = run_all(&dir, &checks, [10, 20, 90, 255], false);
            assert_mismatch_is_kept(&dir, &report, test);
            assert_eq!(
                actual_size(&dir),
                Some(crate::DEFAULT_WINDOW_SIZE),
                "{test}"
            );
            let last = report.checks.last().map(|check| &check.outcome);
            assert!(
                matches!(last, Some(Outcome::Fail(message))
                    if message.ends_with("keeps the pictures of its first mismatch")),
                "{test}: {last:?}"
            );
        }
    }

    #[test]
    fn a_later_mismatch_names_no_picture_file() {
        let home = || Check::screenshot("home");
        let bar = || Check::screenshot_of("home", Target::name("Bar"));
        let cases = [
            ("size-first", vec![bar(), home()]),
            ("pixels-first", vec![home(), bar()]),
            ("within", vec![bar(), Check::within(WAIT, home())]),
            ("any", vec![bar(), Check::any([home()])]),
            ("same-wording", vec![home(), home()]),
        ];
        for (test, checks) in cases {
            let dir = directory(&format!("unnamed-{test}"));
            run(&dir, &home(), [10, 20, 30, 255], false);
            let report = run_all(&dir, &checks, [10, 20, 90, 255], false);
            let outcome = report.checks.last().map(|check| &check.outcome);
            assert!(
                matches!(outcome, Some(Outcome::Fail(message))
                    if !message.contains(".diagnostics")
                        && message.contains("keeps the pictures of its first mismatch")),
                "{test}: {outcome:?}"
            );
        }
    }

    #[test]
    fn a_later_mismatch_in_the_same_check_leaves_the_names_of_the_first() {
        let dir = directory("unnamed-same-check");
        run(&dir, &Check::screenshot("home"), [10, 20, 30, 255], false);
        let check = Check::any([
            Check::screenshot_of("home", Target::name("Bar")),
            Check::screenshot("home"),
        ]);
        let report = run(&dir, &check, [10, 20, 90, 255], false);
        let outcome = report.checks.first().map(|check| &check.outcome);
        assert!(
            matches!(outcome, Some(Outcome::Fail(message))
                if message.contains("home.actual.png") && !message.contains("diff.png")),
            "{outcome:?}"
        );
    }

    #[test]
    fn two_mismatches_worded_the_same_in_one_check_leave_the_file_names() {
        let home = || Check::screenshot("home");
        let cases = [
            ("any", Check::any([home(), home()])),
            ("all", Check::all([home(), home()])),
        ];
        for (test, check) in cases {
            let dir = directory(&format!("same-wording-{test}"));
            run(&dir, &home(), [10, 20, 30, 255], false);
            let report = run(&dir, &check, [10, 20, 90, 255], false);
            let outcome = report.checks.first().map(|check| &check.outcome);
            assert!(
                matches!(outcome, Some(Outcome::Fail(message))
                    if message.contains("home.actual.png") && message.contains("home.diff.png")),
                "{test}: {outcome:?}"
            );
        }
    }

    #[test]
    fn a_size_mismatch_leaves_no_diff_of_another_picture() {
        let dir = directory("stale-diff");
        let check = Check::screenshot("home");
        run(&dir, &check, [10, 20, 30, 255], false);
        run(&dir, &check, [10, 20, 90, 255], false);
        let bar = Check::screenshot_of("home", Target::name("Bar"));
        run(&dir, &bar, [10, 20, 90, 255], false);
        assert_eq!(actual_size(&dir), Some((30, 40)));
        assert!(!dir.join("home-screen/.diagnostics/home.diff.png").exists());
    }

    #[test]
    fn a_size_mismatch_is_summed_up_by_the_two_sizes() {
        let dir = directory("sizes");
        run(&dir, &Check::screenshot("home"), [10, 20, 30, 255], false);
        let bar = Check::screenshot_of("home", Target::name("Bar"));
        let report = run(&dir, &bar, [10, 20, 30, 255], false);
        assert!(matches!(
            report.screenshots.first().map(|record| &record.result),
            Some(ScreenshotResult::Mismatch { diff: None, summary, .. })
                if summary == "the picture is 30x40 pixels and the baseline 1280x720, \
                    so no pixels are compared (tolerance: color 2, 0% of pixels)"
        ));
    }

    #[test]
    fn a_mismatch_whose_picture_cannot_be_written_fails_the_check() {
        let dir = directory("unwritable");
        let check = Check::screenshot("home");
        run(&dir, &check, [10, 20, 30, 255], false);
        fs::write(dir.join("home-screen/.diagnostics"), b"in the way").unwrap_or_default();
        let report = run(&dir, &check, [10, 20, 90, 255], false);
        assert!(
            matches!(
                report.checks.first().map(|check| &check.outcome),
                Some(Outcome::Fail(message)) if message.contains("cannot be made")
            ),
            "{:?}",
            report.checks
        );
        assert!(report.screenshots.is_empty(), "{:?}", report.screenshots);
    }

    fn actual_size(dir: &Path) -> Option<(u32, u32)> {
        let bytes = fs::read(dir.join("home-screen/.diagnostics/home.actual.png")).ok()?;
        let picture = png::decode(&bytes).ok()?;
        Some((picture.width, picture.height))
    }

    #[test]
    fn a_mismatch_that_within_waits_out_is_not_kept() {
        let dir = directory("waited-out");
        let check = Check::within(WAIT, Check::screenshot("home"));
        run(&dir, &check, SETTLED, false);
        let report = run_settling(&dir, core::slice::from_ref(&check), false);
        assert!(report.passed(), "{:?}", report.failures());
        assert_eq!(
            report
                .screenshots
                .iter()
                .map(|record| &record.result)
                .collect::<Vec<_>>(),
            vec![&ScreenshotResult::Matched]
        );
        assert!(
            !dir.join("home-screen/.diagnostics/home.actual.png")
                .exists()
        );
    }

    fn assert_mismatch_is_kept(dir: &Path, report: &crate::ScenarioReport, test: &str) {
        assert!(
            matches!(
                report.screenshots.as_slice(),
                [ScreenshotRecord {
                    result: ScreenshotResult::Mismatch { diff: Some(_), .. },
                    ..
                }]
            ),
            "{test}: {:?}",
            report.screenshots
        );
        for picture in ["home.actual.png", "home.diff.png"] {
            let path = dir.join("home-screen/.diagnostics").join(picture);
            assert!(path.exists(), "{test}: {picture}");
        }
    }

    fn baseline_of(dir: &Path, name: &str) -> Vec<u8> {
        fs::read(dir.join(format!("home-screen/{name}.png"))).unwrap_or_default()
    }

    #[test]
    fn diagnostics_never_overwrite_or_delete_a_baseline_with_a_colliding_name() {
        let dir = directory("colliding");
        let home = Check::screenshot("home");
        let other = Check::screenshot("home.actual");
        let diff = Check::screenshot("home.diff");
        for check in [&home, &other, &diff] {
            run(&dir, check, [10, 20, 30, 255], false);
        }
        // Give each baseline its own color so a clobbered one shows.
        run(&dir, &other, [1, 2, 3, 255], true);
        run(&dir, &diff, [4, 5, 6, 255], true);
        let (kept_other, kept_diff) = (
            baseline_of(&dir, "home.actual"),
            baseline_of(&dir, "home.diff"),
        );
        assert!(!kept_other.is_empty() && !kept_diff.is_empty());

        let mismatch = run(&dir, &home, [10, 20, 90, 255], false);
        assert!(!mismatch.passed());
        assert_eq!(baseline_of(&dir, "home.actual"), kept_other);
        assert_eq!(baseline_of(&dir, "home.diff"), kept_diff);

        let matched = run(&dir, &home, [10, 20, 30, 255], false);
        assert!(matched.passed(), "{:?}", matched.failures());
        assert_eq!(baseline_of(&dir, "home.actual"), kept_other);
        assert_eq!(baseline_of(&dir, "home.diff"), kept_diff);
        assert!(
            !dir.join("home-screen/.diagnostics/home.actual.png")
                .exists()
        );

        run(&dir, &home, [10, 20, 90, 255], false);
        let updated = run(&dir, &home, [10, 20, 90, 255], true);
        assert!(updated.passed(), "{:?}", updated.failures());
        assert_eq!(baseline_of(&dir, "home.actual"), kept_other);
        assert_eq!(baseline_of(&dir, "home.diff"), kept_diff);

        let still = run(&dir, &other, [1, 2, 3, 255], false);
        assert!(still.passed(), "{:?}", still.failures());
    }

    #[test]
    fn pictures_an_older_version_left_beside_the_baselines_are_not_touched() {
        let dir = directory("legacy");
        let check = Check::screenshot("home");
        run(&dir, &check, [10, 20, 30, 255], false);
        let legacy = dir.join("home-screen/home.actual.png");
        fs::write(&legacy, b"old").unwrap_or_default();
        run(&dir, &check, [10, 20, 90, 255], false);
        run(&dir, &check, [10, 20, 30, 255], false);
        run(&dir, &check, [10, 20, 90, 255], true);
        assert_eq!(fs::read(&legacy).unwrap_or_default(), b"old");
    }

    #[test]
    fn updating_rewrites_the_baseline_and_passes() {
        let dir = directory("update");
        let check = Check::screenshot("home");
        run(&dir, &check, [10, 20, 30, 255], false);
        let updated = run(&dir, &check, [200, 20, 30, 255], true);
        assert!(updated.passed(), "{:?}", updated.failures());
        let matched = run(&dir, &check, [200, 20, 30, 255], false);
        assert!(matched.passed(), "{:?}", matched.failures());
    }

    #[test]
    fn a_screenshot_inside_not_never_writes_a_missing_baseline() {
        let home = || Check::screenshot("home");
        let wrapped = [
            ("not", !home()),
            ("twice", !!home()),
            ("all", !Check::all([home()])),
            ("within-outside", Check::within(WAIT, !home())),
            ("within-inside", !Check::within(WAIT, home())),
        ];
        for update in [false, true] {
            for (test, check) in &wrapped {
                let dir = directory(&format!("not-missing-{test}-{update}"));
                let report = run(&dir, check, SETTLED, update);
                assert!(
                    matches!(
                        report.checks.first().map(|check| &check.outcome),
                        Some(Outcome::Fail(message))
                            if message.contains("inside `Not` never writes one")
                    ),
                    "{check}, update {update}: {:?}",
                    report.checks
                );
                assert!(!dir.join("home-screen/home.png").exists(), "{check}");
                assert!(report.screenshots.is_empty(), "{:?}", report.screenshots);
            }
        }
    }

    #[test]
    fn updating_saves_the_picture_outside_not_only() {
        let home = || Check::screenshot("home");
        for (test, before) in [("unchanged", UNSETTLED), ("changed", [1, 2, 3, 255])] {
            let dir = directory(&format!("not-update-{test}"));
            run(&dir, &home(), before, false);
            let scenario = home_screen(&dir)
                .step(Step::check(home()))
                .step(Step::wait(WAIT))
                .step(Step::check(!home()));
            let report = run_scenario(&scenario, UNSETTLED, Some(SETTLED), true);
            assert!(report.passed(), "{test}: {:?}", report.failures());
            assert_eq!(
                first_pixel(&dir.join("home-screen/home.png")),
                Some(UNSETTLED),
                "{test}"
            );
            assert_eq!(
                report
                    .screenshots
                    .iter()
                    .map(|record| &record.result)
                    .collect::<Vec<_>>(),
                vec![&ScreenshotResult::Updated],
                "{test}"
            );
        }
    }

    #[test]
    fn an_update_run_reports_a_first_baseline_as_new_and_a_rewrite_as_updated() {
        let home = || Check::screenshot("home");
        let dir = directory("update-new");
        for (checks, expected) in [
            (vec![home(), home()], ScreenshotResult::Created),
            (vec![home()], ScreenshotResult::Updated),
        ] {
            let report = run_all(&dir, &checks, SETTLED, true);
            assert!(report.passed(), "{:?}", report.failures());
            assert_eq!(
                report
                    .screenshots
                    .iter()
                    .map(|record| &record.result)
                    .collect::<Vec<_>>(),
                vec![&expected]
            );
        }
    }

    #[test]
    fn a_baseline_stays_new_when_a_later_step_of_an_update_run_rewrites_it() {
        let dir = directory("update-new-twice");
        let scenario = home_screen(&dir)
            .step(Step::check(Check::screenshot("home")))
            .step(Step::check(Check::screenshot("home")));
        let report = run_scenario(&scenario, SETTLED, None, true);
        assert!(report.passed(), "{:?}", report.failures());
        assert_eq!(
            report
                .screenshots
                .iter()
                .map(|record| &record.result)
                .collect::<Vec<_>>(),
            vec![&ScreenshotResult::Created]
        );
    }

    #[test]
    fn a_baseline_new_in_an_update_run_removes_the_old_pictures_of_a_mismatch() {
        let home = Check::screenshot("home");
        let dir = directory("update-new-stale");
        run(&dir, &home, SETTLED, false);
        assert!(!run(&dir, &home, UNSETTLED, false).passed());
        assert!(fs::remove_file(dir.join("home-screen/home.png")).is_ok());
        assert!(run(&dir, &home, UNSETTLED, true).passed());
        for picture in ["home.actual.png", "home.diff.png"] {
            let path = dir.join("home-screen/.diagnostics").join(picture);
            assert!(!path.exists(), "{picture}");
        }
    }

    #[test]
    fn expectations_inside_and_outside_not_are_judged_apart() {
        let home = || Check::screenshot("home");
        let dir = directory("not-together");
        run(&dir, &home(), UNSETTLED, false);
        let report = run_all(&dir, &[!home(), home()], SETTLED, true);
        assert!(report.passed(), "{:?}", report.failures());
        assert_eq!(
            first_pixel(&dir.join("home-screen/home.png")),
            Some(SETTLED)
        );
    }

    fn first_pixel(path: &Path) -> Option<[u8; 4]> {
        let picture = png::decode(&fs::read(path).ok()?).ok()?;
        picture.pixel(0, 0)?.try_into().ok()
    }

    #[test]
    fn a_missing_baseline_inside_within_is_the_picture_of_the_last_frame_of_the_wait() {
        let screenshot = || Check::screenshot("home");
        let wrapped = [
            ("bare", Check::within(WAIT, screenshot())),
            (
                "nested",
                Check::within(WAIT, Check::within(0, screenshot())),
            ),
            (
                "any",
                Check::within(WAIT, Check::any([screenshot(), !Check::shows("absent")])),
            ),
        ];
        for (test, check) in wrapped {
            let dir = directory(&format!("settled-{test}"));
            let first = run_settling(&dir, core::slice::from_ref(&check), false);
            assert!(!first.passed(), "{check}");
            assert_eq!(
                first_pixel(&dir.join("home-screen/home.png")),
                Some(SETTLED),
                "{check}"
            );
        }
    }

    #[test]
    fn updating_inside_within_writes_the_picture_of_the_last_frame_of_the_wait() {
        let dir = directory("settled-update");
        let check = Check::within(WAIT, Check::screenshot("home"));
        let report = run_settling(&dir, core::slice::from_ref(&check), true);
        assert!(report.passed(), "{:?}", report.failures());
        assert_eq!(
            first_pixel(&dir.join("home-screen/home.png")),
            Some(SETTLED)
        );
    }

    #[test]
    fn a_missing_baseline_outside_within_is_the_first_picture() {
        let dir = directory("unsettled");
        run_settling(&dir, &[Check::screenshot("home")], false);
        assert_eq!(
            first_pixel(&dir.join("home-screen/home.png")),
            Some(UNSETTLED)
        );
    }

    #[test]
    fn expectations_waiting_together_each_write_their_settled_baseline() {
        let dir = directory("settled-two");
        let checks = ["one", "two"].map(|name| Check::within(WAIT, Check::screenshot(name)));
        let report = run_settling(&dir, &checks, false);
        assert_eq!(report.checks.len(), 2);
        for name in ["one", "two"] {
            let baseline = dir.join(format!("home-screen/{name}.png"));
            assert_eq!(first_pixel(&baseline), Some(SETTLED), "{name}");
        }
    }

    #[test]
    fn a_screenshot_that_never_matches_does_not_starve_the_next_one() {
        let dir = directory("starved");
        let names = ["one", "two"];
        let checks = names.map(|name| Check::within(WAIT, Check::screenshot(name)));
        for check in &checks {
            run(&dir, check, UNSETTLED, false);
        }
        let report = play(&dir, &checks, SETTLED, None, false);
        assert!(report.finished);
        assert_eq!(report.checks.len(), 2);
        assert!(!report.passed());
    }

    #[test]
    fn a_target_gives_the_screenshot_the_size_of_its_node() {
        let dir = directory("target");
        let check = Check::screenshot_of("bar", Target::name("Bar"));
        run(&dir, &check, [10, 20, 30, 255], false);
        let bytes = fs::read(dir.join("home-screen/bar.png")).unwrap_or_default();
        let baseline = png::decode(&bytes).unwrap_or_else(|_| Picture::filled(0, 0, [0; 4]));
        assert_eq!((baseline.width, baseline.height), (30, 40));
        let missing = Check::screenshot_of("none", Target::name("Nobody"));
        let report = run(&dir, &missing, [10, 20, 30, 255], false);
        assert!(
            report
                .checks
                .iter()
                .any(|check| matches!(check.outcome, Outcome::Fail(_)))
        );
    }
}
