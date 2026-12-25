use alloc::collections::BTreeMap;
use core::fmt::Write as _;
use std::{fs, path::Path};

use crate::{
    annotation::Disabled,
    capture::{CaptureError, FilmstripCell, Frame, GifStream, Mark, filmstrip},
    check::{ScreenshotRecord, ScreenshotResult, counted, suggest::SnapshotChange},
    player::{CheckKind, Outcome, ScenarioReport, ScenarioStatus, StepRecord},
    recording::{
        Capture, PictureFiles, RecordError, RecordingOutcome, ScenarioRecording, create_dir,
        write_file,
    },
    report::TESTS_NOTHING,
    trace::{ScenarioTrace, StepView, TracePoint, step_title},
};

pub const FILMSTRIP_THUMB_WIDTH: u32 = 320;
pub const FILMSTRIP_COLUMNS: usize = 4;
pub const GIF_WIDTH: u32 = 640;
const FRAME_MS_NUMERATOR: u32 = 1000;
const FRAMES_PER_SECOND: u32 = 60;
const LAST_FRAME_MS: u32 = 1500;
/// Browsers treat shorter delays as 100 ms.
const MIN_FRAME_MS: u32 = 20;
pub const FILMSTRIP_FILE: &str = "filmstrip.png";
pub const GIF_FILE: &str = "scenario.gif";
pub const TRACE_FILE: &str = "trace.html";
pub const SNAPSHOT_DIR: &str = "snapshots";

fn delay_ms(frame: u32, next: Option<u32>) -> u32 {
    next.map_or(LAST_FRAME_MS, |next| {
        (next.saturating_sub(frame) * FRAME_MS_NUMERATOR / FRAMES_PER_SECOND).max(MIN_FRAME_MS)
    })
}

#[must_use]
pub fn picture_file(frame: u32) -> String {
    format!("frame-{frame:05}.png")
}

/// Holds no full-size pixels, so that a long run's pictures fit in memory.
#[derive(Debug)]
struct Reduced {
    failed: bool,
    size: (u32, u32),
    png: Vec<u8>,
    thumbnail: Frame,
    /// `None` once it is in the GIF.
    gif: Option<Frame>,
}

impl Reduced {
    fn new(capture: &Capture) -> Result<Self, CaptureError> {
        Ok(Self {
            failed: capture.meta.failed,
            size: (capture.frame.width(), capture.frame.height()),
            png: capture.frame.to_png()?,
            thumbnail: capture.frame.scaled_to_width(FILMSTRIP_THUMB_WIDTH),
            gif: Some(capture.frame.scaled_to_width(GIF_WIDTH)),
        })
    }
}

/// The GIF so far. A picture's delay is known only from the next one, so one is held back.
#[derive(Debug, Default)]
struct Gif {
    stream: Option<GifStream>,
    held: Option<(u32, Frame)>,
    error: Option<CaptureError>,
}

impl Gif {
    fn push(&mut self, frame: u32, picture: Frame) {
        if let Some((before, held)) = self.held.replace((frame, picture)) {
            self.encode(held, delay_ms(before, Some(frame)));
        }
    }

    fn encode(&mut self, picture: Frame, delay: u32) {
        if self.error.is_some() {
            return;
        }
        let stream = self.stream.take().map_or_else(GifStream::new, Ok);
        match stream.and_then(|mut stream| stream.push(picture, delay).map(|()| stream)) {
            Ok(stream) => self.stream = Some(stream),
            Err(error) => self.error = Some(error),
        }
    }

    fn finish(mut self) -> Result<Option<Vec<u8>>, CaptureError> {
        if let Some((frame, picture)) = self.held.take() {
            self.encode(picture, delay_ms(frame, None));
        }
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.stream.map(GifStream::finish)),
        }
    }
}

/// A scenario's pictures by frame number.
#[derive(Debug, Default)]
pub(crate) struct Reel {
    pictures: BTreeMap<u32, Result<Reduced, CaptureError>>,
    gif: Gif,
    encoded_to: Option<u32>,
    /// A picture came for a place the GIF is already past.
    stale: bool,
    /// The largest width and height of the pictures.
    largest: (u32, u32),
    /// The pictures differ in size, so the GIF and filmstrip are made once all are here.
    uneven: bool,
}

impl Reel {
    pub(crate) fn insert(&mut self, capture: &Capture) {
        let frame = capture.meta.frame;
        self.stale |= self.encoded_to.is_some_and(|encoded| frame <= encoded);
        let (width, height) = (capture.frame.width(), capture.frame.height());
        self.uneven |= !self.pictures.is_empty() && (width, height) != self.largest;
        self.largest = (self.largest.0.max(width), self.largest.1.max(height));
        self.pictures.insert(frame, Reduced::new(capture));
        if self.uneven {
            // The GIF is made again from the PNGs, so what it would have used is dead weight.
            self.gif = Gif::default();
            for reduced in self.pictures.values_mut().flatten() {
                reduced.gif = None;
            }
        }
    }

    /// Adds to the GIF the pictures before `awaited`, the first one still to come.
    pub(crate) fn encode_before(&mut self, awaited: Option<u32>) {
        if self.stale || self.uneven {
            return;
        }
        let from = self.encoded_to.map_or(0, |frame| frame.saturating_add(1));
        for (&frame, reduced) in self.pictures.range_mut(from..) {
            if awaited.is_some_and(|awaited| frame >= awaited) {
                break;
            }
            let Ok(reduced) = reduced else {
                break;
            };
            if let Some(picture) = reduced.gif.take() {
                self.gif.push(frame, picture);
            }
            self.encoded_to = Some(frame);
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.pictures.len()
    }
}

pub(crate) fn write_scenario(
    folder: &Path,
    reel: Reel,
    recording: &ScenarioRecording,
) -> Result<PictureFiles, RecordError> {
    create_dir(folder)?;
    let mut written = PictureFiles::default();
    let Reel {
        pictures,
        mut gif,
        stale,
        largest,
        uneven,
        ..
    } = reel;
    let restart = stale || uneven;
    if restart {
        gif = Gif::default();
    }
    let mut frames = Vec::with_capacity(pictures.len());
    let mut cells = Vec::with_capacity(pictures.len());
    for (frame, reduced) in pictures {
        let Reduced {
            failed,
            size,
            png,
            mut thumbnail,
            gif: mut small,
        } = reduced?;
        write_file(&folder.join(picture_file(frame)), &png)?;
        written.frames.push(picture_file(frame));
        if uneven {
            let mut full = Frame::from_png(&png)?;
            if size != largest {
                full = full.padded(largest.0, largest.1);
            }
            thumbnail = full.scaled_to_width(FILMSTRIP_THUMB_WIDTH);
            small = Some(full.scaled_to_width(GIF_WIDTH));
        }
        // The GIF starts over, and the pictures already in it are only here as PNGs.
        if restart && small.is_none() {
            small = Some(Frame::from_png(&png)?.scaled_to_width(GIF_WIDTH));
        }
        if let Some(small) = small {
            gif.push(frame, small);
        }
        let mark = if frame == 0 {
            Mark::Neutral
        } else if failed {
            Mark::Fail
        } else {
            Mark::Pass
        };
        cells.push(FilmstripCell {
            frame: thumbnail,
            mark,
            number: frame,
        });
        frames.push(frame);
    }
    if let Some(strip) = filmstrip(&cells, FILMSTRIP_COLUMNS) {
        write_file(&folder.join(FILMSTRIP_FILE), &strip.to_png()?)?;
        written.filmstrip = Some(FILMSTRIP_FILE.into());
    }
    drop(cells);
    if let Some(bytes) = gif.finish()? {
        write_file(&folder.join(GIF_FILE), &bytes)?;
        written.gif = Some(GIF_FILE.into());
    }
    if let Some(report) = recording.report() {
        written.screenshots = copy_snapshots(folder, &report.screenshots)?;
    }
    if let Some(trace) = recording.trace() {
        write_file(
            &folder.join(TRACE_FILE),
            trace_html(recording, trace, &frames).as_bytes(),
        )?;
    }
    Ok(written)
}

fn snapshot_files(record: &ScreenshotRecord) -> Vec<(String, &Path)> {
    let mut files = Vec::new();
    match &record.result {
        ScreenshotResult::Matched | ScreenshotResult::Updated => return files,
        ScreenshotResult::Created => {}
        ScreenshotResult::Mismatch { actual, diff, .. } => {
            files.push((format!("{}.actual.png", record.name), actual.as_path()));
            if let Some(diff) = diff {
                files.push((format!("{}.diff.png", record.name), diff.as_path()));
            }
        }
    }
    files.insert(
        0,
        (
            format!("{}.baseline.png", record.name),
            record.baseline.as_path(),
        ),
    );
    files
}

/// A baseline that is not there is left out: a size mismatch has one, a failed write does not.
fn copy_snapshots(folder: &Path, records: &[ScreenshotRecord]) -> Result<Vec<String>, RecordError> {
    let files: Vec<_> = records.iter().flat_map(snapshot_files).collect();
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let mut copied = Vec::new();
    let directory = folder.join(SNAPSHOT_DIR);
    create_dir(&directory)?;
    for (name, from) in files {
        if from.exists() {
            let to = directory.join(&name);
            fs::copy(from, &to).map_err(|error| RecordError::Io(to, error))?;
            let path = format!("{SNAPSHOT_DIR}/{name}");
            if !copied.contains(&path) {
                copied.push(path);
            }
        }
    }
    Ok(copied)
}

fn snapshot_pictures(out: &mut String, slug: &str, records: &[ScreenshotRecord]) {
    for record in records {
        let summary = match &record.result {
            ScreenshotResult::Matched | ScreenshotResult::Updated => continue,
            ScreenshotResult::Created => "new baseline",
            ScreenshotResult::Mismatch { summary, .. } => summary,
        };
        let _ = write!(
            out,
            "<li class=\"fail\">screenshot `{}`: {}<div class=\"shots\">",
            escape(&record.name),
            escape(summary)
        );
        for (file, _) in snapshot_files(record) {
            let label = file.rsplit('.').nth(1).unwrap_or("picture");
            let _ = write!(
                out,
                "<figure><a href=\"{slug}/{SNAPSHOT_DIR}/{href}\">\
                 <img src=\"{slug}/{SNAPSHOT_DIR}/{href}\" alt=\"{label} of {name}\" \
                 loading=\"lazy\"></a><figcaption>{label}</figcaption></figure>",
                href = escape(&percent_encode(&file)),
                name = escape(&record.name),
            );
        }
        out.push_str("</div></li>");
    }
}

/// Everything but unreserved ASCII becomes `%XX`, so `#`, `?`, `%` and spaces stay in the file name.
fn percent_encode(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for &byte in segment.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            for nibble in [byte >> 4, byte & 0xf] {
                out.extend(char::from_digit(u32::from(nibble), 16).map(|c| c.to_ascii_uppercase()));
            }
        }
    }
    out
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
    out
}

fn card_header(
    out: &mut String,
    scenario: &ScenarioRecording,
    slug: &str,
    class: &str,
    verdict: &str,
) {
    let _ = write!(
        out,
        "<article class=\"card {class}\" id=\"{slug}\"><h3>{name} <small>{verdict}</small></h3>",
        name = escape(&scenario.name),
    );
    if !scenario.tags.is_empty() {
        let _ = write!(
            out,
            "<p class=\"tags\">{}</p>",
            scenario
                .tags
                .iter()
                .map(|tag| format!("#{}", escape(tag)))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
}

fn check_list(out: &mut String, report: &ScenarioReport) {
    for check in &report.checks {
        let (mark, class) = match check.outcome {
            Outcome::Pass => ("\u{2714}", "pass"),
            Outcome::Fail(_) => ("\u{2718}", "fail"),
            Outcome::Skipped => ("-", "skipped"),
        };
        let when = match check.kind {
            CheckKind::Step => "",
            CheckKind::Expect => " (at the end)",
        };
        let _ = write!(
            out,
            "<li class=\"{class}\">{mark} {}{when}</li>",
            escape(&check.name)
        );
    }
    for failure in report.failures() {
        let _ = write!(out, "<li class=\"fail\">{}</li>", escape(&failure));
    }
}

fn card(out: &mut String, scenario: &ScenarioRecording) {
    let (class, verdict) = match &scenario.outcome {
        RecordingOutcome::Disabled(Disabled::Fixme(_)) => ("fixme", "FIXME"),
        RecordingOutcome::Disabled(Disabled::Skip(_)) | RecordingOutcome::Skipped => {
            ("skipped", "SKIPPED")
        }
        RecordingOutcome::Errored(_) => ("fail", "ERRORED"),
        RecordingOutcome::Played { .. } if scenario.failed_as_expected() => {
            ("pass", "failed as expected")
        }
        RecordingOutcome::Played { .. } if scenario.passed() => ("pass", "passed"),
        RecordingOutcome::Played { .. } => ("fail", "FAILED"),
    };
    let slug = escape(&scenario.slug);
    card_header(out, scenario, &slug, class, verdict);
    let (report, pictures, trace) = match &scenario.outcome {
        RecordingOutcome::Played {
            report,
            pictures,
            trace,
        } => (report, pictures, trace),
        RecordingOutcome::Disabled(disabled) => {
            let _ = write!(out, "<p>{}</p></article>", escape(&disabled.describe()));
            return;
        }
        RecordingOutcome::Skipped => {
            out.push_str("<p>does not run in this variant</p></article>");
            return;
        }
        RecordingOutcome::Errored(error) => {
            let _ = write!(
                out,
                "<ul><li class=\"fail\">{}</li></ul></article>",
                escape(&error.to_string())
            );
            return;
        }
    };
    if let Some(reason) = &scenario.should_fail {
        let note = match scenario.status() {
            ScenarioStatus::FailedAsExpected => "failed as expected",
            ScenarioStatus::PassedUnexpectedly => "passed, so the bug is fixed: remove should_fail",
            ScenarioStatus::Failed if report.tests_nothing() => "not tested: it tests nothing",
            ScenarioStatus::Passed | ScenarioStatus::Failed => {
                "not tested: the setup or the run failed"
            }
        };
        let _ = write!(out, "<p>should fail: {} ({note})</p>", escape(reason));
    }
    if !scenario.folder {
        if scenario.failed() {
            out.push_str("<ul>");
            check_list(out, report);
            out.push_str("</ul>");
        }
        out.push_str("</article>");
        return;
    }
    let _ = write!(
        out,
        "<a href=\"{slug}/{FILMSTRIP_FILE}\"><img src=\"{slug}/{GIF_FILE}\" alt=\"{name}\" \
         loading=\"lazy\"></a>",
        name = escape(&scenario.name),
    );
    out.push_str("<ul>");
    check_list(out, report);
    snapshot_pictures(out, &slug, &report.screenshots);
    out.push_str("</ul>");
    if !scenario.passed()
        && let Some(trace) = trace
    {
        card_steps(out, &report.steps, trace, &slug);
    }
    let trace_link = if trace.is_some() {
        format!(" \u{b7} <a href=\"{slug}/{TRACE_FILE}\">trace</a>")
    } else {
        String::new()
    };
    let _ = write!(
        out,
        "<p><a href=\"{slug}/{FILMSTRIP_FILE}\">filmstrip</a>{trace_link} \u{b7} \
         <a href=\"{slug}/\">{}</a></p></article>",
        counted(*pictures, "picture")
    );
}

const fn outcome_mark(outcome: &Outcome) -> (&'static str, &'static str) {
    match outcome {
        Outcome::Pass => ("\u{2714}", "pass"),
        Outcome::Fail(_) => ("\u{2718}", "fail"),
        Outcome::Skipped => ("-", "skipped"),
    }
}

fn card_steps(out: &mut String, steps: &[StepRecord], trace: &ScenarioTrace, slug: &str) {
    let descriptions = trace.descriptions();
    out.push_str("<ol class=\"steps\">");
    for (index, record) in steps.iter().enumerate() {
        let (mark, class) = outcome_mark(&record.outcome);
        let _ = write!(
            out,
            "<li class=\"{class}\"><a href=\"{slug}/{TRACE_FILE}#step-{index}\">{mark} {}</a></li>",
            escape(&step_title(index, steps, &descriptions).unwrap_or_default())
        );
    }
    out.push_str("</ol>");
}

#[must_use]
pub fn trace_html(recording: &ScenarioRecording, trace: &ScenarioTrace, frames: &[u32]) -> String {
    let mut out = String::from(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <title>Trace</title><style>\
         body{font-family:sans-serif;background:#18181c;color:#eee;margin:1.5rem}\
         details{background:#24242c;border-left:6px solid #3c9a54;margin:.5rem 0;padding:.4rem .8rem}\
         details.fail{border-left-color:#c84040}details.skipped{border-left-color:#777}\
         summary{cursor:pointer;font-weight:bold}\
         .pictures{display:flex;gap:1rem;flex-wrap:wrap}\
         .pictures figure{margin:.4rem 0;max-width:46%}.pictures img{width:100%}\
         table{border-collapse:collapse;font-size:.85rem}\
         td,th{border:1px solid #444;padding:.1rem .5rem;text-align:left;vertical-align:top}\
         td.added{color:#7fdc8c}td.removed{color:#ff7a7a}\
         pre{background:#101014;padding:.4rem;overflow:auto;font-size:.8rem}\
         li.pass{color:#7fdc8c}li.fail{color:#ff7a7a}li.skipped{color:#999}\
         a{color:#9cc8ff}</style></head><body>",
    );
    let _ = write!(
        out,
        "<h1>{}</h1><p><a href=\"../index.html#{}\">back to the index</a></p>",
        escape(&recording.name),
        escape(&recording.slug)
    );
    let unplayed = ScenarioReport::default();
    let report = recording.report().unwrap_or(&unplayed);
    if let Some(failure) = &report.setup_failure {
        let _ = write!(
            out,
            "<p class=\"fail\">The setup failed: {}</p>",
            escape(failure)
        );
    }
    if let Some(error) = &report.run_error {
        let _ = write!(
            out,
            "<p class=\"fail\">The run failed: {}</p>",
            escape(error)
        );
    }
    if report.tests_nothing() {
        let _ = write!(out, "<p class=\"fail\">{TESTS_NOTHING}</p>");
    }
    let steps = &report.steps;
    let descriptions = trace.descriptions();
    for index in 0..steps.len() {
        if let Some(view) = StepView::new(index, steps, trace, &descriptions, trace.filter()) {
            step_section(&mut out, &view, frames);
        }
    }
    end_section(&mut out, report, trace);
    out.push_str("</body></html>\n");
    out
}

fn step_section(out: &mut String, view: &StepView<'_>, frames: &[u32]) {
    let (mark, class) = outcome_mark(&view.outcome);
    let open = if view.failure().is_some() {
        " open"
    } else {
        ""
    };
    let _ = write!(
        out,
        "<details id=\"step-{}\" class=\"{class}\"{open}><summary>{mark} {}</summary>",
        view.index,
        escape(&view.title)
    );
    if let Some(message) = view.failure() {
        let _ = write!(out, "<p class=\"fail\">{}</p>", escape(message));
    }
    if !view.ran() {
        out.push_str("<p>Never ran, because an earlier step failed.</p></details>");
        return;
    }
    if !view.targets.is_empty() {
        out.push_str("<h4>Targets</h4><ul>");
        for (name, target) in &view.targets {
            let class = if target.is_found() { "pass" } else { "fail" };
            let _ = write!(
                out,
                "<li class=\"{class}\">{} \u{2192} {}</li>",
                escape(name),
                escape(target.answer())
            );
        }
        out.push_str("</ul>");
    }
    if !view.captured.is_empty() {
        out.push_str("<h4>Captured</h4><ul>");
        for captured in view.captured {
            let _ = write!(out, "<li>{}</li>", escape(&captured.describe()));
        }
        out.push_str("</ul>");
    }
    if !view.checks.is_empty() {
        out.push_str("<h4>Checks</h4><ul>");
        for check in view.checks {
            let (mark, class) = outcome_mark(&check.outcome);
            let why = match check.failure() {
                "" => String::new(),
                message => format!(": {}", escape(message)),
            };
            let _ = write!(
                out,
                "<li class=\"{class}\">{mark} {}{why}</li>",
                escape(&check.name)
            );
        }
        out.push_str("</ul>");
    }
    pictures(out, view.before, view.after, frames);
    if view.before.is_some() && view.after.is_some() {
        changes(out, &view.changes);
    }
    if let Some(after) = view.after {
        point(out, "After the step", after);
    }
    out.push_str("</details>");
}

fn pictures(
    out: &mut String,
    before: Option<&TracePoint>,
    after: Option<&TracePoint>,
    frames: &[u32],
) {
    let shown: Vec<(&str, u32)> = [("Before", before), ("After", after)]
        .into_iter()
        .filter_map(|(label, point)| Some((label, point?.frame)))
        .filter(|(_, frame)| frames.contains(frame))
        .collect();
    if shown.is_empty() {
        return;
    }
    out.push_str("<div class=\"pictures\">");
    for (label, frame) in shown {
        let _ = write!(
            out,
            "<figure><figcaption>{label} (frame {frame})</figcaption>\
             <img src=\"{}\" alt=\"{label}\" loading=\"lazy\"></figure>",
            picture_file(frame)
        );
    }
    out.push_str("</div>");
}

fn changes(out: &mut String, changes: &[SnapshotChange]) {
    if changes.is_empty() {
        out.push_str("<h4>Changes</h4><p>The world did not change.</p>");
        return;
    }
    out.push_str("<h4>Changes</h4><table><tr><th>What</th><th>Before</th><th>After</th></tr>");
    for change in changes {
        let cell = |value: &Option<String>, class: &str| {
            value.as_ref().map_or_else(
                || format!("<td class=\"{class}\">\u{2014}</td>"),
                |text| format!("<td>{}</td>", escape(text)),
            )
        };
        let _ = write!(
            out,
            "<tr><td>{}</td>{}{}</tr>",
            escape(&change.key),
            cell(&change.before, "removed"),
            cell(&change.after, "added")
        );
    }
    out.push_str("</table>");
}

fn point(out: &mut String, title: &str, point: &TracePoint) {
    let mut tree = String::new();
    for line in &point.ui {
        let _ = writeln!(
            tree,
            "{}{}",
            "  ".repeat(line.depth),
            escape(&line.describe())
        );
    }
    let mut snapshot = String::new();
    for (key, value) in point.snapshot.entries() {
        let _ = writeln!(snapshot, "{} = {}", escape(&key), escape(&value));
    }
    let _ = write!(
        out,
        "<details><summary>{title} (frame {}): UI and snapshot</summary>\
         <h4>UI</h4><pre>{tree}</pre><h4>Snapshot</h4><pre>{snapshot}</pre></details>",
        point.frame
    );
}

fn end_section(out: &mut String, report: &ScenarioReport, trace: &ScenarioTrace) {
    let failed = report
        .checks
        .iter()
        .any(|check| check.kind == CheckKind::Expect && matches!(check.outcome, Outcome::Fail(_)));
    let class = if failed { "fail" } else { "pass" };
    let _ = write!(
        out,
        "<details id=\"end\" class=\"{class}\"{}><summary>End of the run</summary><ul>",
        if failed { " open" } else { "" }
    );
    for check in report
        .checks
        .iter()
        .filter(|check| check.kind == CheckKind::Expect)
    {
        let (mark, class) = outcome_mark(&check.outcome);
        let why = match &check.outcome {
            Outcome::Fail(message) => format!(": {}", escape(message)),
            _ => String::new(),
        };
        let _ = write!(
            out,
            "<li class=\"{class}\">{mark} {}{why}</li>",
            escape(&check.name)
        );
    }
    out.push_str("</ul>");
    if let Some(last) = trace.last() {
        point(out, "The world at the end", last);
    }
    out.push_str("</details>");
}

#[must_use]
pub fn index_html(scenarios: &[ScenarioRecording]) -> String {
    let mut groups: Vec<(&str, Vec<&ScenarioRecording>)> = Vec::new();
    for scenario in scenarios {
        match groups
            .iter_mut()
            .find(|(group, _)| *group == scenario.group)
        {
            Some((_, members)) => members.push(scenario),
            None => groups.push((&scenario.group, vec![scenario])),
        }
    }
    // Stable sorts keep the catalog's order among equals.
    for (_, members) in &mut groups {
        members.sort_by_key(|scenario| match scenario.outcome {
            RecordingOutcome::Disabled(Disabled::Fixme(_)) => 3,
            RecordingOutcome::Disabled(Disabled::Skip(_)) | RecordingOutcome::Skipped => 2,
            RecordingOutcome::Played { .. } | RecordingOutcome::Errored(_) => {
                u8::from(!scenario.failed())
            }
        });
    }
    groups.sort_by_key(|(_, members)| !members.iter().any(|scenario| scenario.failed()));

    let failed = scenarios
        .iter()
        .filter(|scenario| scenario.failed())
        .count();
    let mut out = String::from(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <title>Scenario recordings</title><style>\
         body{font-family:sans-serif;background:#18181c;color:#eee;margin:1.5rem}\
         .grid{display:flex;flex-wrap:wrap;gap:1rem}\
         .card{width:340px;background:#24242c;border-left:6px solid #3c9a54;padding:.5rem .8rem}\
         .card.fail{border-left-color:#c84040}\
         .card.skipped{border-left-color:#777}\
         .card.fixme{border-left-color:#c8a040}\
         .card.skipped,.card.fixme{opacity:.6}.tags{opacity:.7;margin:.2rem 0}\
         .card img{width:100%}.card>a img{max-width:340px}\
         .card:has(.shots){width:700px;max-width:100%}\
         .shots{display:flex;gap:.5rem;align-items:flex-start}\
         .shots figure{flex:1;min-width:0;max-width:340px;margin:.4rem 0}\
         .shots img{width:auto;max-width:100%;outline:1px solid #777}\
         .card h3{margin:.2rem 0}.card small{font-weight:normal;opacity:.7}\
         ul{list-style:none;padding:0;margin:.4rem 0;font-size:.9rem}\
         li.pass{color:#7fdc8c}li.fail{color:#ff7a7a}li.skipped{color:#999}\
         a{color:#9cc8ff}</style></head><body><h1>Scenario recordings</h1>",
    );
    let fixme = scenarios
        .iter()
        .filter(|scenario| {
            matches!(
                scenario.outcome,
                RecordingOutcome::Disabled(Disabled::Fixme(_))
            )
        })
        .count();
    let skipped = scenarios
        .iter()
        .filter(|scenario| scenario.skipped() || scenario.is_disabled())
        .count()
        - fixme;
    let mut counts = String::new();
    for (count, word) in [(skipped, "skipped"), (fixme, "fixme")] {
        if count > 0 {
            let _ = write!(counts, ", {count} {word}");
        }
    }
    let _ = write!(
        out,
        "<p>{}, {failed} failed{counts}.</p>",
        counted(scenarios.len(), "scenario"),
    );
    for (group, members) in groups {
        let _ = write!(
            out,
            "<section><h2>{}</h2><div class=\"grid\">",
            escape(group)
        );
        for scenario in members {
            card(&mut out, scenario);
        }
        out.push_str("</div></section>");
    }
    out.push_str("</body></html>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::encode_gif;
    use crate::test_dir::TestDir;
    use crate::{CaptureMeta, ScenarioError, Step};
    use bevy::prelude::{Reflect, ReflectResource, Resource};

    fn percent_decode(text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while let Some(&byte) = bytes.get(i) {
            let hex = bytes
                .get(i + 1..i + 3)
                .and_then(|h| core::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            if let (b'%', Some(decoded)) = (byte, hex) {
                out.push(decoded);
                i += 3;
            } else {
                out.push(byte);
                i += 1;
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    #[test]
    fn screenshot_pictures_point_at_the_copied_files_whatever_the_name()
    -> Result<(), Box<dyn core::error::Error>> {
        let root = TestDir::new("index-links");
        let source = root.join("baselines");
        create_dir(&source)?;
        let names = [
            "menu#open",
            "what?",
            "a b",
            "100%",
            "50%25",
            "caf\u{e9} \u{65e5}\u{672c}",
            "q&a<\">",
        ];
        let mut records = Vec::new();
        for name in names {
            let baseline = source.join(format!("{name}.png"));
            fs::write(&baseline, name.as_bytes())?;
            records.push(ScreenshotRecord {
                name: name.to_owned(),
                baseline,
                result: ScreenshotResult::Created,
            });
        }
        let folder = root.join("scenario");
        create_dir(&folder)?;
        copy_snapshots(&folder, &records)?;
        let mut html = String::new();
        snapshot_pictures(&mut html, "scenario", &records);
        for name in names {
            let marker = "<a href=\"scenario/snapshots/";
            let hrefs: Vec<_> = html
                .split(marker)
                .skip(1)
                .filter_map(|rest| rest.split_once("\">").map(|(href, _)| href))
                .collect();
            let wanted = format!("{name}.baseline.png");
            let found = hrefs.iter().any(|href| {
                assert!(
                    !href.contains(['#', '?', ' ', '<', '>', '"']) && !href.contains("&amp"),
                    "{href} is a plain path segment"
                );
                let file = folder.join(SNAPSHOT_DIR).join(percent_decode(href));
                percent_decode(href) == wanted && file.exists()
            });
            assert!(found, "no link for {name:?} in {hrefs:?}");
        }
        Ok(())
    }

    #[test]
    fn the_index_shows_the_pictures_of_screenshots_side_by_side() {
        let record = |name: &str, result| ScreenshotRecord {
            name: name.into(),
            baseline: format!("{name}.png").into(),
            result,
        };
        let mismatch = |diff: Option<&str>, summary: &str| ScreenshotResult::Mismatch {
            actual: "actual.png".into(),
            diff: diff.map(Into::into),
            summary: summary.into(),
        };
        let mut shown = recording("shots", "A", false);
        if let RecordingOutcome::Played { report, .. } = &mut shown.outcome {
            report.screenshots = vec![
                record("changed", mismatch(Some("diff.png"), "3 of 9 <differ>")),
                record("new", ScreenshotResult::Created),
                record("resized", mismatch(None, "sizes differ")),
                record("same", ScreenshotResult::Matched),
            ];
        }
        let html = index_html(&[shown]);
        let pictures = |name: &str| -> Vec<&str> {
            let prefix = format!("<img src=\"shots/snapshots/{name}.");
            html.split(&prefix)
                .skip(1)
                .filter_map(|rest| rest.split_once(".png\"").map(|(label, _)| label))
                .collect()
        };
        assert_eq!(
            pictures("changed"),
            ["baseline", "actual", "diff"],
            "{html}"
        );
        assert_eq!(pictures("new"), ["baseline"], "{html}");
        assert_eq!(pictures("resized"), ["baseline", "actual"], "{html}");
        assert!(pictures("same").is_empty(), "{html}");
        assert!(
            html.contains("<a href=\"shots/snapshots/changed.diff.png\"><img"),
            "{html}"
        );
        for words in ["3 of 9 &lt;differ&gt;", "new baseline", "sizes differ"] {
            assert!(html.contains(words), "{words}: {html}");
        }
        assert!(!html.contains("<script"), "{html}");
    }

    #[test]
    fn a_scenario_without_a_folder_gets_a_line_and_no_links() {
        let with_screenshot = |name: &str, passed, result| {
            let mut shown = recording(name, "A", passed);
            if let RecordingOutcome::Played { report, .. } = &mut shown.outcome {
                report.screenshots = vec![ScreenshotRecord {
                    name: "home".into(),
                    baseline: "home.png".into(),
                    result,
                }];
            }
            shown
        };
        let mismatch = ScreenshotResult::Mismatch {
            actual: "actual.png".into(),
            diff: None,
            summary: "differs".into(),
        };
        let mut known = with_screenshot("new-baseline", false, ScreenshotResult::Created);
        known.should_fail = Some("issue 7".into());
        let scenarios = [
            recording("broken", "A", false),
            known,
            // A skipped check can keep a mismatch.
            with_screenshot("unlike", true, mismatch),
            with_screenshot("updated", true, ScreenshotResult::Updated),
        ];
        let scenarios = scenarios.map(|mut scenario| {
            scenario.folder = crate::recorder::worth_keeping(&scenario);
            scenario
        });
        let html = index_html(&scenarios);
        for kept in ["broken", "new-baseline"] {
            assert!(html.contains(&format!("\"{kept}/")), "{kept}: {html}");
        }
        for dropped in ["unlike", "updated"] {
            assert!(
                html.contains(&format!("id=\"{dropped}\"")),
                "{dropped}: {html}"
            );
            assert!(
                !html.contains(&format!("\"{dropped}/")),
                "{dropped}: {html}"
            );
        }
    }

    fn recording(name: &str, group: &str, passed: bool) -> ScenarioRecording {
        let mut report = ScenarioReport {
            finished: true,
            ..ScenarioReport::default()
        };
        let (check, outcome) = if passed {
            ("fine", Outcome::Pass)
        } else {
            ("broken <check>", Outcome::Fail("no".into()))
        };
        report.checks.push(crate::player::CheckRecord {
            name: check.into(),
            kind: CheckKind::Expect,
            outcome,
        });
        ScenarioRecording {
            outcome: RecordingOutcome::Played {
                report: Box::new(report),
                pictures: 3,
                trace: None,
            },
            ..unplayed(name, group, RecordingOutcome::Skipped)
        }
    }

    fn unplayed(name: &str, group: &str, outcome: RecordingOutcome) -> ScenarioRecording {
        ScenarioRecording {
            name: name.into(),
            variant: String::new(),
            group: group.into(),
            slug: name.into(),
            tags: Vec::new(),
            should_fail: None,
            folder: true,
            outcome,
        }
    }

    fn skipped_recording(name: &str, group: &str) -> ScenarioRecording {
        unplayed(name, group, RecordingOutcome::Skipped)
    }

    #[test]
    fn the_index_lists_fixme_and_skip_scenarios_dimmed_with_their_reason_and_tags() {
        let mut fixme = skipped_recording("later", "A");
        fixme.outcome = RecordingOutcome::Disabled(Disabled::Fixme("not built <yet>".into()));
        fixme.tags = vec!["bridge".into()];
        let mut skip = skipped_recording("never", "A");
        skip.outcome = RecordingOutcome::Disabled(Disabled::Skip("flaky".into()));
        let html = index_html(&[fixme, skip, recording("good", "A", true)]);
        assert!(html.contains("FIXME"), "{html}");
        assert!(html.contains("fixme: not built &lt;yet&gt;"), "{html}");
        assert!(html.contains("skip: flaky"), "{html}");
        assert!(html.contains("#bridge"), "{html}");
        assert!(html.contains("1 skipped, 1 fixme"), "{html}");
        assert!(!html.contains("1 failed"), "{html}");
        assert!(
            html.find("good") < html.find("later"),
            "disabled scenarios come last: {html}"
        );
    }

    #[test]
    fn the_index_words_a_count_of_one_in_the_singular() {
        let mut only = recording("only", "A", true);
        if let RecordingOutcome::Played { pictures, .. } = &mut only.outcome {
            *pictures = 1;
        }
        let html = index_html(&[only]);
        assert!(html.contains("<p>1 scenario, 0 failed.</p>"), "{html}");
        assert!(html.contains(">1 picture</a>"), "{html}");
    }

    #[test]
    fn the_index_has_a_card_for_every_outcome() {
        let mut known = recording("known", "A", false);
        known.should_fail = Some("issue 7".into());
        let mut fixed = recording("fixed", "A", true);
        fixed.should_fail = Some("issue 8".into());
        let errored = |name, error| unplayed(name, "A", RecordingOutcome::Errored(error));
        let cases = [
            (recording("good", "A", true), "pass", "passed", "3 pictures"),
            (recording("bad", "A", false), "fail", "FAILED", "broken"),
            (known, "pass", "failed as expected", "issue 7"),
            (fixed, "fail", "FAILED", "remove should_fail"),
            (
                skipped_recording("elsewhere", "A"),
                "skipped",
                "SKIPPED",
                "does not run in this variant",
            ),
            (
                unplayed(
                    "off",
                    "A",
                    RecordingOutcome::Disabled(Disabled::Skip("flaky".into())),
                ),
                "skipped",
                "SKIPPED",
                "skip: flaky",
            ),
            (
                unplayed(
                    "later",
                    "A",
                    RecordingOutcome::Disabled(Disabled::Fixme("soon".into())),
                ),
                "fixme",
                "FIXME",
                "fixme: soon",
            ),
            (
                errored("unsettled", ScenarioError::NeverSettled),
                "fail",
                "ERRORED",
                "the app never settled",
            ),
            (
                errored("endless", ScenarioError::NeverFinished),
                "fail",
                "ERRORED",
                "the scenario never finished",
            ),
            (
                errored("blind", ScenarioError::NoPictures { missing: 2 }),
                "fail",
                "ERRORED",
                "2 picture(s) never came back",
            ),
        ];
        for (scenario, class, verdict, text) in cases {
            let mut card_html = String::new();
            card(&mut card_html, &scenario);
            let name = &scenario.name;
            let header =
                format!("class=\"card {class}\" id=\"{name}\"><h3>{name} <small>{verdict}</small>");
            assert!(card_html.contains(&header), "{card_html}");
            assert!(card_html.contains(text), "{card_html}");
            assert_eq!(scenario.failed(), class == "fail", "{card_html}");
            assert_eq!(scenario.failures().is_empty(), class != "fail", "{name}");
        }
    }

    #[test]
    fn an_errored_scenario_fails_and_links_to_no_files() {
        let mut broken = unplayed(
            "stuck",
            "B",
            RecordingOutcome::Errored(ScenarioError::NeverSettled),
        );
        broken.should_fail = Some("issue 9".into());
        assert!(broken.failed(), "should_fail does not expect a hang");
        assert!(!broken.failed_as_expected());
        let html = index_html(&[recording("good", "A", true), broken]);
        assert!(html.contains("1 failed"), "{html}");
        assert!(html.find("stuck") < html.find("good"), "{html}");
        assert!(!html.contains("stuck/"), "{html}");
    }

    #[test]
    fn a_disabled_should_fail_scenario_passes_without_having_failed_as_expected() {
        let mut disabled = unplayed(
            "off",
            "A",
            RecordingOutcome::Disabled(Disabled::Skip("flaky".into())),
        );
        disabled.should_fail = Some("issue 7".into());
        assert!(disabled.passed());
        assert!(!disabled.failed_as_expected());
    }

    #[test]
    fn the_index_flips_a_should_fail_scenario() {
        let mut known = recording("known", "A", false);
        known.should_fail = Some("issue 7".into());
        let mut fixed = recording("fixed", "A", true);
        fixed.should_fail = Some("issue 8".into());
        assert!(!known.failed());
        assert!(fixed.failed());
        let html = index_html(&[known, fixed]);
        assert!(html.contains("failed as expected"), "{html}");
        assert!(html.contains("remove should_fail"), "{html}");
        assert!(html.contains("1 failed"), "{html}");
    }

    #[test]
    fn the_index_does_not_call_a_broken_should_fail_scenario_fixed_or_expected() {
        let mut broken = recording("broken", "A", true);
        if let RecordingOutcome::Played { report, .. } = &mut broken.outcome {
            report.setup_failure = Some("no save".into());
        }
        broken.should_fail = Some("issue 7".into());
        assert!(broken.failed());
        let html = index_html(&[broken]);
        assert!(html.contains("not tested"), "{html}");
        assert!(!html.contains("failed as expected"), "{html}");
        assert!(!html.contains("remove should_fail"), "{html}");
    }

    #[test]
    fn the_index_shows_a_skipped_scenario_as_skipped_not_failed() {
        let html = index_html(&[
            skipped_recording("elsewhere", "A"),
            recording("good", "A", true),
        ]);
        assert!(html.contains("SKIPPED"), "it is marked as skipped: {html}");
        assert!(html.contains("1 skipped"), "the summary counts it: {html}");
        assert!(
            !html.contains("1 failed"),
            "a skip is not a failure: {html}"
        );
        assert!(
            !html.contains("elsewhere/filmstrip.png"),
            "nothing was recorded for it: {html}"
        );
    }

    #[test]
    fn the_index_lists_failures_first_and_escapes_text() {
        let html = index_html(&[
            recording("good", "A", true),
            recording("bad", "B", false),
            recording("fine", "B", true),
        ]);
        let bad = html.find("id=\"bad\"").unwrap_or(usize::MAX);
        let good = html.find("id=\"good\"").unwrap_or(0);
        assert!(bad < good, "group B has a failure, so it comes first");
        assert!(html.contains("broken &lt;check&gt;"), "names are escaped");
        assert!(html.contains("1 failed"), "the summary counts failures");
    }

    fn traced_failure() -> ScenarioRecording {
        let scenario = crate::Scenario::new("shows it")
            .setup(|world| {
                world.spawn(bevy::prelude::Camera2d);
                world.spawn((
                    bevy::ui::Node::default(),
                    bevy::ui::widget::Text::new("Hello <b>"),
                ));
            })
            .steps([Step::wait(2), Step::check(crate::Check::shows("Missing"))]);
        let (report, trace) = scenario.run_headless_traced();
        ScenarioRecording {
            slug: "shows-it".into(),
            ..unplayed(
                "shows it",
                "A",
                RecordingOutcome::Played {
                    report: Box::new(report),
                    pictures: 0,
                    trace: Some(trace),
                },
            )
        }
    }

    #[test]
    fn a_trace_page_has_a_section_per_step_and_marks_the_failed_one() {
        let recording = traced_failure();
        let Some(trace) = recording.trace() else {
            return;
        };
        let html = trace_html(&recording, trace, &[]);
        assert!(html.contains("id=\"step-0\""), "{html}");
        assert!(html.contains("id=\"step-1\""), "{html}");
        assert!(html.contains("class=\"fail\""), "the failed step is marked");
        assert!(html.contains("Hello &lt;b&gt;"), "the UI tree is escaped");
        assert!(!html.contains("<img"), "no picture was taken");
    }

    #[derive(Resource, Reflect)]
    #[reflect(Resource)]
    struct Tally(u32);

    #[test]
    fn a_trace_page_lists_what_a_step_captured_escaped() {
        let scenario = crate::Scenario::new("captures")
            .setup(|world| {
                world.insert_resource(Tally(7));
            })
            .steps([Step::capture(
                "a <b>",
                crate::Measure::resource::<Tally>("0"),
            )]);
        let mut app = bevy::prelude::App::new();
        app.add_plugins(crate::HeadlessPlugins::default())
            .register_type::<Tally>();
        app.finish();
        app.cleanup();
        let (report, trace) = scenario.run_in_traced(&mut app, crate::NoiseFilter::default());
        assert!(report.passed(), "{:?}", report.failures());
        let recording = unplayed(
            "captures",
            "A",
            RecordingOutcome::Played {
                report: Box::new(report),
                pictures: 0,
                trace: Some(trace.clone()),
            },
        );
        let html = trace_html(&recording, &trace, &[]);
        assert!(html.contains("<h4>Captured</h4>"), "{html}");
        assert!(
            html.contains("&quot;a &lt;b&gt;&quot; = 7 (u32), `Tally.0`"),
            "{html}"
        );
    }

    #[test]
    fn the_index_links_nothing_for_a_scenario_without_a_folder() {
        let mut passed = recording("good", "A", true);
        passed.folder = false;
        let mut failed = traced_failure();
        failed.folder = false;
        let html = index_html(&[passed, failed]);
        assert!(!html.contains("href="), "{html}");
        assert!(!html.contains("src="), "{html}");
        assert!(!html.contains("fine"), "a passed card is only a verdict");
        assert!(html.contains("Missing"), "a failed card says why: {html}");
    }

    #[test]
    fn a_failed_scenario_with_a_trace_links_its_steps_from_the_index() {
        let html = index_html(&[traced_failure()]);
        assert!(html.contains("shows-it/trace.html#step-1"), "{html}");
    }

    #[test]
    fn the_index_and_trace_pages_word_targets_as_the_app_describes_them() {
        let scenario = crate::Scenario::new("describes")
            .steps([Step::move_to(crate::Target::Name("popup".into()))]);
        let mut app = bevy::prelude::App::new();
        app.add_plugins(crate::HeadlessPlugins::default());
        let mut words = crate::TargetDescriptions::default();
        words.add(|_| Some("the <menu>".into()));
        app.insert_resource(words);
        app.finish();
        app.cleanup();
        let (report, trace) = scenario.run_in_traced(&mut app, crate::NoiseFilter::default());
        drop(app);
        let recording = unplayed(
            "describes",
            "A",
            RecordingOutcome::Played {
                report: Box::new(report),
                pictures: 0,
                trace: Some(trace.clone()),
            },
        );
        for html in [
            trace_html(&recording, &trace, &[]),
            index_html(core::slice::from_ref(&recording)),
        ] {
            assert!(html.contains("1. Move to the &lt;menu&gt;"), "{html}");
        }
        let page = trace_html(&recording, &trace, &[]);
        assert!(page.contains(">the &lt;menu&gt; \u{2192} "), "{page}");
    }

    fn capture(frame: u32, shade: u8) -> Capture {
        Capture {
            meta: CaptureMeta {
                frame,
                failed: false,
            },
            frame: Frame::filled(800, 10, [shade, 0, 0, 255]),
        }
    }

    /// The GIF of pictures in frame order, encoded all at once.
    fn gif_of(taken: &[Capture]) -> Result<Vec<u8>, CaptureError> {
        let next = taken.iter().skip(1).map(|capture| Some(capture.meta.frame));
        encode_gif(taken.iter().zip(next.chain([None])).map(|(capture, next)| {
            (
                capture.frame.scaled_to_width(GIF_WIDTH),
                delay_ms(capture.meta.frame, next),
            )
        }))
    }

    fn written_gif(reel: Reel, name: &str) -> Result<Vec<u8>, Box<dyn core::error::Error>> {
        let folder = TestDir::new(&format!("index-{name}"));
        write_scenario(&folder, reel, &traced_failure())?;
        Ok(fs::read(folder.join(GIF_FILE))?)
    }

    #[test]
    fn a_picture_is_put_in_the_gif_once_no_earlier_one_is_awaited()
    -> Result<(), Box<dyn core::error::Error>> {
        let taken = [capture(0, 10), capture(6, 90), capture(36, 180)];
        let mut reel = Reel::default();
        reel.insert(&taken[0]);
        reel.insert(&taken[2]);
        reel.encode_before(Some(6));
        assert_eq!(reel.encoded_to, Some(0), "frame 36 waits for frame 6");
        reel.insert(&taken[1]);
        reel.encode_before(None);
        assert_eq!(reel.encoded_to, Some(36));
        assert!(!reel.stale);
        assert_eq!(written_gif(reel, "streamed")?, gif_of(&taken)?);
        Ok(())
    }

    #[test]
    fn a_picture_for_an_encoded_place_still_gets_into_the_gif()
    -> Result<(), Box<dyn core::error::Error>> {
        let taken = [capture(0, 10), capture(6, 90), capture(36, 180)];
        let mut reel = Reel::default();
        reel.insert(&capture(0, 250));
        reel.insert(&taken[2]);
        reel.encode_before(None);
        reel.insert(&taken[1]);
        reel.insert(&taken[0]);
        reel.encode_before(None);
        assert_eq!(written_gif(reel, "stale")?, gif_of(&taken)?);
        Ok(())
    }

    #[test]
    fn a_scenario_folder_holds_the_pictures_filmstrip_gif_and_trace()
    -> Result<(), Box<dyn core::error::Error>> {
        let folder = TestDir::new("index-reel");
        let taken = [
            (0, false, [200, 0, 0, 255]),
            (6, false, [0, 200, 0, 255]),
            (36, true, [0, 0, 200, 255]),
        ]
        .map(|(frame, failed, color)| Capture {
            meta: CaptureMeta { frame, failed },
            frame: Frame::filled(800, 10, color),
        });
        let mut reel = Reel::default();
        for capture in taken.iter().rev() {
            reel.insert(capture);
        }
        let recording = traced_failure();

        write_scenario(&folder, reel, &recording)?;

        for capture in &taken {
            let png = fs::read(folder.join(picture_file(capture.meta.frame)))?;
            assert_eq!(png, capture.frame.to_png()?, "the full-size picture");
        }
        let marks = [Mark::Neutral, Mark::Pass, Mark::Fail];
        let cells: Vec<_> = taken
            .iter()
            .zip(marks)
            .map(|(capture, mark)| FilmstripCell {
                frame: capture.frame.scaled_to_width(FILMSTRIP_THUMB_WIDTH),
                mark,
                number: capture.meta.frame,
            })
            .collect();
        let strip = filmstrip(&cells, FILMSTRIP_COLUMNS).ok_or("no filmstrip")?;
        assert_eq!(fs::read(folder.join(FILMSTRIP_FILE))?, strip.to_png()?);
        assert_eq!(
            fs::read(folder.join(GIF_FILE))?,
            gif_of(&taken)?,
            "in frame order"
        );
        let trace = recording.trace().ok_or("no trace")?;
        let html = fs::read_to_string(folder.join(TRACE_FILE))?;
        assert_eq!(html, trace_html(&recording, trace, &[0, 6, 36]));
        assert!(html.contains("<img src=\"frame-"), "{html}");
        Ok(())
    }

    #[test]
    fn pictures_of_different_sizes_are_padded_to_the_largest_width_and_height()
    -> Result<(), Box<dyn core::error::Error>> {
        let folder = TestDir::new("index-uneven-reel");
        let taken =
            [(0, 800, 200), (6, 400, 600), (12, 800, 200)].map(|(frame, width, height)| Capture {
                meta: CaptureMeta {
                    frame,
                    failed: false,
                },
                frame: Frame::filled(width, height, [200, 0, 0, 255]),
            });
        let mut reel = Reel::default();
        for capture in &taken {
            reel.insert(capture);
            reel.encode_before(None);
        }

        write_scenario(&folder, reel, &traced_failure())?;

        let padded: Vec<_> = taken
            .iter()
            .map(|capture| Capture {
                meta: capture.meta.clone(),
                frame: capture.frame.padded(800, 600),
            })
            .collect();
        let cells: Vec<_> = padded
            .iter()
            .zip([Mark::Neutral, Mark::Pass, Mark::Pass])
            .map(|(capture, mark)| FilmstripCell {
                frame: capture.frame.scaled_to_width(FILMSTRIP_THUMB_WIDTH),
                mark,
                number: capture.meta.frame,
            })
            .collect();
        let strip = filmstrip(&cells, FILMSTRIP_COLUMNS).ok_or("no filmstrip")?;
        assert_eq!(fs::read(folder.join(FILMSTRIP_FILE))?, strip.to_png()?);
        assert_eq!(fs::read(folder.join(GIF_FILE))?, gif_of(&padded)?);
        for capture in &taken {
            let png = fs::read(folder.join(picture_file(capture.meta.frame)))?;
            assert_eq!(png, capture.frame.to_png()?, "kept at its own size");
        }
        Ok(())
    }

    #[test]
    fn a_reel_of_different_sizes_keeps_no_pictures_for_the_gif() {
        let mut reel = Reel::default();
        for (frame, width) in [(0, 800), (6, 400), (12, 400)] {
            reel.insert(&Capture {
                meta: CaptureMeta {
                    frame,
                    failed: false,
                },
                frame: Frame::filled(width, 10, [200, 0, 0, 255]),
            });
        }

        let kept: Vec<_> = reel
            .pictures
            .values()
            .map(|reduced| reduced.as_ref().is_ok_and(|reduced| reduced.gif.is_some()))
            .collect();

        assert_eq!(kept, [false, false, false]);
    }

    #[test]
    fn gif_delays_follow_the_frame_gaps() {
        assert_eq!(delay_ms(0, Some(6)), 100, "six frames at 60 fps");
        assert_eq!(
            delay_ms(0, Some(1)),
            MIN_FRAME_MS,
            "never below the minimum"
        );
        assert_eq!(delay_ms(5, None), LAST_FRAME_MS, "the last picture lingers");
    }
}
