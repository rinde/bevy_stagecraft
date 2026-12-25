//! Everything that changes [`GalleryState`] goes through [`GalleryState::request`]
//! and is carried out before the script next advances.

use alloc::collections::{BTreeMap, BTreeSet};
use core::time::Duration;
use std::{
    fs,
    path::{Path, PathBuf},
};

use bevy::{ecs::resource::Resource, text::RemSize};

use super::{
    Gallery,
    catalog::{FileStamp, stamp_of},
    run::{Drive, PendingRecording, Run},
};
use crate::{
    check::{Check, counted, pick::Picked, suggest::NoiseFilter},
    overlay::Pace,
    player::ScenarioPlayer,
    session::{SavedSession, SessionError},
    trace::ScenarioTrace,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Speed {
    Quarter,
    Half,
    Normal,
    /// Up to two frames per update. The second runs only mid-move or mid-wait;
    /// a step that needs the previous frame's layout or picking waits.
    Double,
}

impl Speed {
    pub const ALL: [Self; 4] = [Self::Quarter, Self::Half, Self::Normal, Self::Double];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Quarter => "1/4x",
            Self::Half => "1/2x",
            Self::Normal => "1x",
            Self::Double => "2x",
        }
    }

    pub(super) const fn quarters(self) -> u32 {
        match self {
            Self::Quarter => 1,
            Self::Half => 2,
            Self::Normal => 4,
            Self::Double => 8,
        }
    }

    pub(super) const fn frames_per_update(self) -> u8 {
        match self {
            Self::Quarter | Self::Half | Self::Normal => 1,
            Self::Double => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum GalleryTab {
    #[default]
    Scenario,
    Trace,
}

impl GalleryTab {
    pub const ALL: [Self; 2] = [Self::Scenario, Self::Trace];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Scenario => "Scenario",
            Self::Trace => "Trace",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum TraceWorld {
    Before,
    #[default]
    After,
}

impl TraceWorld {
    pub const ALL: [Self; 2] = [Self::Before, Self::After];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Before => "Before",
            Self::After => "After",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NoisePreset {
    App,
    /// Includes the gallery's own changes ([`NoiseFilter::nothing`]).
    Everything,
}

impl NoisePreset {
    pub const ALL: [Self; 2] = [Self::App, Self::Everything];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::App => "App default",
            Self::Everything => "Everything",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiddenList {
    Closed,
    Open,
}

impl HiddenList {
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Closed => Self::Open,
            Self::Open => Self::Closed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GalleryAction {
    Select(usize),
    /// Plays again in the new variant when an entry is selected.
    SelectVariant(usize),
    /// A run of everything skips the entries the tag hides. A tag no entry
    /// carries hides nothing, and the status line says so.
    SelectTag(Option<String>),
    FocusFilter,
    /// Plays one frame per update at any speed.
    JumpTo(usize),
    TogglePlay,
    StepFrame,
    /// Runs to the end of the next step when between steps.
    StepStep,
    Restart,
    /// Plays the listed scenarios, so the filter and the tag apply, in every variant.
    RunAll,
    /// Like [`Self::RunAll`], only those whose last finished run failed.
    RunFailed,
    SetSpeed(Speed),
    ToggleLoop,
    TakeOver,
    Resume,
    Export,
    /// Refused while a script plays ([`GalleryState::is_script_playing`]).
    SaveAsSetup,
    Record,
    NewEmpty,
    NewFromCurrent,
    StopRecording,
    /// Writes [`SessionRecorder::unsaved`](crate::SessionRecorder::unsaved).
    RetrySave,
    ToggleSuggestion(usize),
    ToggleCheckpointSuggestion {
        checkpoint: usize,
        index: usize,
    },
    TogglePick,
    PickTarget(usize),
    AddPickedCheck(usize),
    StepFormField {
        form: usize,
        field: usize,
        up: bool,
    },
    AddFormCheck(usize),
    ShowTab(GalleryTab),
    ToggleTraceFollow,
    InspectStep(usize),
    ShowTraceWorld(TraceWorld),
    /// Index among the change lines listed, visible first, then hidden when the
    /// list is open. Accepted at any time: only the display changes.
    ToggleType(usize),
    /// Lasts for the gallery session. Accepted at any time.
    UseNoise(NoisePreset),
    ToggleHiddenChanges,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GalleryPhase {
    Idle,
    /// Updates left before the script starts.
    Settling(u8),
    Running,
    /// Sixtieths of a second left, when looping, before it starts again.
    Finished(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PendingStep {
    Frame,
    Step {
        from_started: usize,
        from_boundary: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recording {
    Off,
    On,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Picking {
    Off,
    On { picked: Option<Picked> },
}

/// [`Self::entries`] and the like are about the end's list; the `checkpoint_`
/// methods about a checkpoint's.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestions {
    session: SavedSession,
    also_saved: Vec<PathBuf>,
    ticked: Vec<bool>,
    at_checkpoints: Vec<Vec<bool>>,
}

impl Suggestions {
    pub(crate) fn new(session: SavedSession, also_saved: Vec<PathBuf>) -> Self {
        let ticked = vec![true; session.candidates.len()];
        let at_checkpoints = session
            .checkpoints
            .iter()
            .map(|checkpoint| vec![true; checkpoint.candidates.len()])
            .collect();
        Self {
            session,
            also_saved,
            ticked,
            at_checkpoints,
        }
    }

    #[must_use]
    pub const fn checkpoints(&self) -> usize {
        self.at_checkpoints.len()
    }

    pub fn checkpoint_entries(&self, checkpoint: usize) -> impl Iterator<Item = (&Check, bool)> {
        let candidates = self
            .session
            .checkpoints
            .get(checkpoint)
            .map_or(&[][..], |checkpoint| checkpoint.candidates.as_slice());
        let ticked = self
            .at_checkpoints
            .get(checkpoint)
            .map_or(&[][..], Vec::as_slice);
        candidates.iter().zip(ticked.iter().copied())
    }

    #[must_use]
    pub fn is_checkpoint_ticked(&self, checkpoint: usize, index: usize) -> bool {
        self.at_checkpoints
            .get(checkpoint)
            .and_then(|ticked| ticked.get(index))
            .copied()
            .unwrap_or(false)
    }

    #[must_use]
    pub fn checkpoint_ticked(&self, checkpoint: usize) -> Vec<Check> {
        self.checkpoint_entries(checkpoint)
            .filter(|(_, ticked)| *ticked)
            .map(|(check, _)| check.clone())
            .collect()
    }

    #[must_use]
    pub fn tally(&self) -> (usize, usize) {
        let lists = || {
            self.at_checkpoints
                .iter()
                .chain(core::iter::once(&self.ticked))
        };
        let ticked = lists().flatten().filter(|ticked| **ticked).count();
        let all = lists().map(Vec::len).sum();
        (ticked, all)
    }

    pub(super) fn name(&mut self, name: String) -> Result<(), SessionError> {
        self.session.save_name(name)
    }

    #[must_use]
    pub const fn session(&self) -> &SavedSession {
        &self.session
    }

    #[must_use]
    pub(crate) fn also_saved(&self) -> &[PathBuf] {
        &self.also_saved
    }

    pub fn entries(&self) -> impl Iterator<Item = (&Check, bool)> {
        self.session
            .candidates
            .iter()
            .zip(self.ticked.iter().copied())
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.ticked.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.ticked.is_empty()
    }

    #[must_use]
    pub fn is_ticked(&self, index: usize) -> bool {
        self.ticked.get(index).copied().unwrap_or(false)
    }

    #[must_use]
    pub fn ticked(&self) -> Vec<Check> {
        self.entries()
            .filter(|(_, ticked)| *ticked)
            .map(|(check, _)| check.clone())
            .collect()
    }

    /// An index past the end changes nothing.
    pub(crate) fn toggle(&mut self, index: usize) -> Result<(), SessionError> {
        let Some(ticked) = self.ticked.get_mut(index) else {
            return Ok(());
        };
        *ticked = !*ticked;
        self.save()
    }

    /// A checkpoint or index past the end changes nothing.
    pub(crate) fn toggle_at_checkpoint(
        &mut self,
        checkpoint: usize,
        index: usize,
    ) -> Result<(), SessionError> {
        let Some(ticked) = self
            .at_checkpoints
            .get_mut(checkpoint)
            .and_then(|ticked| ticked.get_mut(index))
        else {
            return Ok(());
        };
        *ticked = !*ticked;
        self.save()
    }

    fn save(&mut self) -> Result<(), SessionError> {
        let at_checkpoints: Vec<Vec<Check>> = (0..self.checkpoints())
            .map(|checkpoint| self.checkpoint_ticked(checkpoint))
            .collect();
        let expect = self.ticked();
        self.session.save_checks(&at_checkpoints, expect)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenarioResult {
    Passed,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioOutcome {
    pub name: String,
    pub failures: Vec<String>,
    /// Skipped because the scenario does not run in this variant.
    pub skipped: bool,
}

impl ScenarioOutcome {
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.failures.is_empty() && !self.skipped
    }

    #[must_use]
    pub const fn skipped(&self) -> bool {
        self.skipped
    }

    #[must_use]
    pub const fn failed(&self) -> bool {
        !self.passed() && !self.skipped
    }
}

#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct GalleryRunReport {
    pub outcomes: Vec<ScenarioOutcome>,
}

impl GalleryRunReport {
    /// A skipped scenario is nothing to fail the run over.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.outcomes.iter().all(|outcome| !outcome.failed())
    }

    pub fn failed(&self) -> impl Iterator<Item = &ScenarioOutcome> {
        self.outcomes.iter().filter(|outcome| outcome.failed())
    }

    #[must_use]
    pub fn summary(&self) -> String {
        let failed = self.failed().count();
        let skipped = self.outcomes.iter().filter(|o| o.skipped()).count();
        let mut lines = vec![format!(
            "{} of {} passed{}",
            self.outcomes.len() - failed - skipped,
            counted(self.outcomes.len(), "scenario"),
            if skipped == 0 {
                String::new()
            } else {
                format!(", {skipped} skipped")
            }
        )];
        for outcome in &self.outcomes {
            let mark = if outcome.skipped() {
                "SKIP"
            } else if outcome.passed() {
                "PASS"
            } else {
                "FAIL"
            };
            lines.push(format!("{mark} {}", outcome.name));
            lines.extend(
                outcome
                    .failures
                    .iter()
                    .map(|failure| format!("       {failure}")),
            );
        }
        if failed > 0 {
            lines.push(format!("{failed} failed:"));
            lines.extend(self.failed().map(|outcome| format!("  {}", outcome.name)));
        }
        lines.join("\n")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FilterFocus {
    Field,
    Elsewhere,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct RunAll {
    pub(super) report: GalleryRunReport,
    pub(super) slot: usize,
    pub(super) cut_short: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ListedKind {
    All,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListedStage {
    Running,
    Stopped,
    Done,
}

/// A run of the listed scenarios; kept when it is over, for its totals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ListedRun {
    kind: ListedKind,
    stage: ListedStage,
    /// Entry and variant indices.
    queue: Vec<(usize, usize)>,
    ended: usize,
    failed: usize,
    skipped: usize,
    /// The user's variant: the run changes [`GalleryState::variant`] as it plays.
    pub(super) chosen: usize,
}

impl ListedRun {
    pub(super) const fn new(kind: ListedKind, queue: Vec<(usize, usize)>, chosen: usize) -> Self {
        Self {
            kind,
            chosen,
            stage: ListedStage::Running,
            queue,
            ended: 0,
            failed: 0,
            skipped: 0,
        }
    }

    pub(super) fn next(&self) -> Option<(usize, usize)> {
        self.queue.get(self.ended).copied()
    }

    pub(super) const fn count(&mut self, result: ScenarioResult) {
        self.ended += 1;
        match result {
            ScenarioResult::Passed => {}
            ScenarioResult::Failed => self.failed += 1,
            ScenarioResult::Skipped => self.skipped += 1,
        }
    }

    pub(super) fn is_done(&self) -> bool {
        self.stage == ListedStage::Done
    }

    pub(super) const fn finish(&mut self) {
        self.stage = ListedStage::Done;
    }

    fn progress(&self) -> String {
        let run = match self.kind {
            ListedKind::All => "Run all",
            ListedKind::Failed => "Run failed",
        };
        let stage = match self.stage {
            ListedStage::Running => "",
            ListedStage::Stopped => " stopped",
            ListedStage::Done => " done",
        };
        let skipped = match self.skipped {
            0 => String::new(),
            skipped => format!(", {skipped} skipped"),
        };
        format!(
            "{run}{stage}: {} of {}, {} failed{skipped}",
            self.ended,
            self.queue.len(),
            self.failed
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StepList {
    Following,
    /// A person scrolled it during this run.
    Left,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum SelectedFile {
    #[default]
    AsPlayed,
    /// Restart it, keeping the totals of a list run.
    Reloaded,
}

#[derive(Resource, Debug, Clone)]
pub struct GalleryState {
    pub(super) run: Run,
    pub(crate) speed: Speed,
    pub(crate) looping: bool,
    pub(crate) loop_pause: u16,
    pub(super) pace: Pace,
    /// Paces the loop pause and the overlay's notices.
    pub(super) real_pace: Pace,
    /// The clock already moved for the next script frame: a jump halted partway through it.
    pub(super) clock_ahead: bool,
    pub(crate) pending: Vec<GalleryAction>,
    pub(crate) variant: usize,
    /// Kept while no entry carries it, so it applies again when one does.
    pub(crate) tag: Option<String>,
    pub(crate) filter: String,
    pub(super) filter_focus: FilterFocus,
    /// Restored where a variant or scenario sets nothing.
    pub(crate) original_window: Option<(f32, f32, Option<f32>)>,
    pub(crate) original_rem: Option<RemSize>,
    /// Keyed by entry index and variant index.
    pub(crate) results: BTreeMap<(usize, usize), ScenarioResult>,
    /// Unlike `results`, outlasts a reload of the file: what **Run failed** plays.
    pub(super) failed_last: BTreeSet<(usize, usize)>,
    pub(crate) export_dir: PathBuf,
    pub(crate) status: String,
    /// The last status that stops being true when playback goes on.
    playback_status: String,
    /// The files the gallery wrote, as it left them: the watcher says nothing of those.
    written: BTreeMap<PathBuf, FileStamp>,
    pub(crate) recording: Recording,
    pub(super) pending_recording: Option<PendingRecording>,
    pub(crate) suggestions: Option<Suggestions>,
    pub(crate) picking: Picking,
    pub(crate) revision: u32,
    /// Apart from `revision`, which respawns the Scenario tab's rows.
    pub(crate) trace_revision: u32,
    pub(crate) setup: Result<(), String>,
    /// Set while the whole catalog plays; the next entry follows the last finished.
    pub(super) run_all: Option<RunAll>,
    pub(super) listed: Option<ListedRun>,
    pub(super) selected_file: SelectedFile,
    /// Runs started, so that the list of steps follows each from its start.
    pub(super) runs: u32,
    /// Times the selected scenario is to be scrolled into view.
    pub(super) reveals: u32,
    pub(super) step_list: StepList,
    /// The exit is the gallery's own, not the app's.
    pub(super) exiting: bool,
    pub(crate) tab: GalleryTab,
    /// Also the trace of a run on its way (a jump), since runs are deterministic.
    pub(crate) trace: Option<ScenarioTrace>,
    pub(crate) trace_step: Option<usize>,
    pub(crate) trace_world: TraceWorld,
    /// The trace holds everything; this is applied when the tab is drawn.
    pub(crate) noise: NoiseFilter,
    pub(crate) base_noise: NoiseFilter,
    /// What [`GalleryAction::ToggleType`] indexes; rewritten whenever the tab
    /// is drawn.
    pub(crate) noise_types: Vec<String>,
    pub(crate) hidden_list: HiddenList,
}

impl GalleryState {
    #[must_use]
    pub(crate) fn new(export_dir: PathBuf, loop_pause: u16, noise: NoiseFilter) -> Self {
        Self {
            run: Run::None,
            speed: Speed::Normal,
            looping: true,
            loop_pause,
            pace: Pace::default(),
            real_pace: Pace::default(),
            clock_ahead: false,
            pending: Vec::new(),
            variant: 0,
            tag: None,
            filter: String::new(),
            filter_focus: FilterFocus::Elsewhere,
            original_window: None,
            original_rem: None,
            results: BTreeMap::new(),
            failed_last: BTreeSet::new(),
            export_dir,
            status: String::new(),
            playback_status: String::new(),
            written: BTreeMap::new(),
            recording: Recording::Off,
            pending_recording: None,
            suggestions: None,
            picking: Picking::Off,
            revision: 0,
            trace_revision: 0,
            setup: Ok(()),
            run_all: None,
            listed: None,
            selected_file: SelectedFile::AsPlayed,
            runs: 0,
            reveals: 0,
            step_list: StepList::Following,
            exiting: false,
            tab: GalleryTab::Scenario,
            trace: None,
            trace_step: None,
            trace_world: TraceWorld::After,
            noise: noise.clone(),
            base_noise: noise,
            noise_types: Vec::new(),
            hidden_list: HiddenList::Closed,
        }
    }

    pub(super) fn shows_steps(&self) -> bool {
        self.tab == GalleryTab::Scenario && !self.is_picking() && self.suggestions.is_none()
    }

    pub(super) const fn begin_run(&mut self, entry: usize) {
        self.runs = self.runs.wrapping_add(1);
        self.step_list = StepList::Following;
        if !matches!(self.selected(), Some(selected) if selected == entry) {
            self.reveal_selected();
        }
    }

    pub(super) const fn reveal_selected(&mut self) {
        self.reveals = self.reveals.wrapping_add(1);
    }

    pub(crate) fn begin_run_all(&mut self) {
        self.looping = false;
        self.run_all = Some(RunAll::default());
    }

    #[must_use]
    pub const fn is_running_all(&self) -> bool {
        self.run_all.is_some()
    }

    pub(super) fn is_running_listed(&self) -> bool {
        self.listed
            .as_ref()
            .is_some_and(|run| run.stage == ListedStage::Running)
    }

    pub(super) fn running_listed_kind(&self) -> Option<ListedKind> {
        let run = self.listed.as_ref()?;
        (run.stage == ListedStage::Running).then_some(run.kind)
    }

    /// A running one stops and keeps its totals on screen; an ended one goes.
    pub(super) fn interrupt_listed_run(&mut self) {
        if self.is_running_listed()
            && let Some(run) = self.listed.as_mut()
        {
            run.stage = ListedStage::Stopped;
        } else {
            self.listed = None;
        }
    }

    pub(super) fn listed_progress(&self) -> Option<String> {
        self.listed.as_ref().map(ListedRun::progress)
    }

    pub(super) fn record_result(&mut self, key: (usize, usize), result: ScenarioResult) {
        self.results.insert(key, result);
        if result == ScenarioResult::Failed {
            self.failed_last.insert(key);
        } else {
            self.failed_last.remove(&key);
        }
    }

    pub fn request(&mut self, action: GalleryAction) {
        self.pending.push(action);
    }

    /// Keeps the selection and results following the entries they belong to.
    pub(crate) fn insert_entry(&mut self, index: usize) {
        if let Some(selected) = self.run.entry_mut()
            && *selected >= index
        {
            *selected = selected.saturating_add(1);
        }
        let moved = |entry: usize| {
            if entry >= index {
                entry.saturating_add(1)
            } else {
                entry
            }
        };
        self.results = core::mem::take(&mut self.results)
            .into_iter()
            .map(|((entry, variant), result)| ((moved(entry), variant), result))
            .collect();
        self.failed_last = core::mem::take(&mut self.failed_last)
            .into_iter()
            .map(|(entry, variant)| (moved(entry), variant))
            .collect();
    }

    pub(crate) fn forget_results(&mut self, index: usize) {
        self.results.retain(|(entry, _), _| *entry != index);
    }

    #[must_use]
    pub const fn selected(&self) -> Option<usize> {
        self.run.entry()
    }

    #[must_use]
    pub const fn phase(&self) -> GalleryPhase {
        self.run.phase()
    }

    #[must_use]
    pub const fn jumping_to(&self) -> Option<usize> {
        self.run.jumping_to()
    }

    /// `false` once a run is over and will not start again by itself.
    #[must_use]
    pub const fn is_playing(&self) -> bool {
        self.run.is_playing(self.looping)
    }

    /// Paused, stepping, taken over, finished and recording are not running.
    #[must_use]
    pub const fn is_script_playing(&self) -> bool {
        matches!(self.run.drive(), Some(Drive::Playing | Drive::Jumping(_))) && !self.is_finished()
    }

    #[must_use]
    pub const fn can_save_as_setup(&self) -> bool {
        // While releasing, the world is still the one before the selected scenario's setup.
        !self.is_script_playing() && !self.run.is_releasing()
    }

    #[must_use]
    pub const fn is_taken_over(&self) -> bool {
        self.run.is_taken_over()
    }

    #[must_use]
    pub const fn is_finished(&self) -> bool {
        matches!(self.run.phase(), GalleryPhase::Finished(_))
    }

    #[must_use]
    pub const fn speed(&self) -> Speed {
        self.speed
    }

    #[must_use]
    pub const fn is_looping(&self) -> bool {
        self.looping
    }

    #[must_use]
    pub const fn variant(&self) -> usize {
        self.variant
    }

    #[must_use]
    pub fn tag(&self) -> Option<&str> {
        self.tag.as_deref()
    }

    /// The chosen tag, unless no entry carries it any more.
    pub(super) fn tag_in_force(&self, gallery: &Gallery) -> Option<&str> {
        self.tag().filter(|tag| gallery.has_tag(tag))
    }

    #[must_use]
    pub fn filter(&self) -> &str {
        &self.filter
    }

    #[must_use]
    pub const fn is_filter_focused(&self) -> bool {
        matches!(self.filter_focus, FilterFocus::Field)
    }

    #[must_use]
    pub fn result(&self, index: usize) -> Option<ScenarioResult> {
        self.result_in(index, self.variant)
    }

    #[must_use]
    pub fn result_in(&self, index: usize, variant: usize) -> Option<ScenarioResult> {
        self.results.get(&(index, variant)).copied()
    }

    #[must_use]
    pub fn status(&self) -> &str {
        &self.status
    }

    pub(super) fn set_playback_status(&mut self, status: impl Into<String>) {
        self.status = status.into();
        self.playback_status.clone_from(&self.status);
    }

    pub(super) fn drop_playback_status(&mut self) {
        if self.status == self.playback_status {
            self.status.clear();
        }
        self.playback_status.clear();
    }

    pub(super) fn note_written(&mut self, path: &Path) {
        if let (Ok(path), Some(stamp)) = (fs::canonicalize(path), stamp_of(path)) {
            self.written.insert(path, stamp);
        }
    }

    /// Whether the file is still as the gallery wrote it.
    pub(super) fn wrote(&self, path: &Path) -> bool {
        fs::canonicalize(path)
            .ok()
            .and_then(|path| self.written.get(&path).copied())
            .is_some_and(|stamp| stamp_of(path) == Some(stamp))
    }

    #[must_use]
    pub const fn is_recording(&self) -> bool {
        matches!(self.recording, Recording::On)
    }

    #[must_use]
    pub const fn suggestions(&self) -> Option<&Suggestions> {
        self.suggestions.as_ref()
    }

    #[must_use]
    pub const fn is_picking(&self) -> bool {
        matches!(self.picking, Picking::On { .. })
    }

    #[must_use]
    pub const fn picked(&self) -> Option<&Picked> {
        match &self.picking {
            Picking::On { picked } => picked.as_ref(),
            Picking::Off => None,
        }
    }

    pub(super) const fn picked_mut(&mut self) -> Option<&mut Picked> {
        match &mut self.picking {
            Picking::On { picked } => picked.as_mut(),
            Picking::Off => None,
        }
    }

    #[must_use]
    pub const fn tab(&self) -> GalleryTab {
        self.tab
    }

    #[must_use]
    pub const fn trace(&self) -> Option<&ScenarioTrace> {
        self.trace.as_ref()
    }

    #[must_use]
    pub const fn is_following_trace(&self) -> bool {
        self.trace_step.is_none()
    }

    #[must_use]
    pub const fn trace_step(&self) -> Option<usize> {
        self.trace_step
    }

    #[must_use]
    pub const fn trace_world(&self) -> TraceWorld {
        self.trace_world
    }

    /// Only the Trace tab uses it; recordings and pick mode keep the app's.
    #[must_use]
    pub const fn noise(&self) -> &NoiseFilter {
        &self.noise
    }

    #[must_use]
    pub fn noise_preset(&self) -> Option<NoisePreset> {
        if self.noise == self.base_noise {
            Some(NoisePreset::App)
        } else if self.noise == NoiseFilter::nothing() {
            Some(NoisePreset::Everything)
        } else {
            None
        }
    }

    #[must_use]
    pub fn noise_edits(&self) -> (usize, usize) {
        let added = |now: &[String], base: &[String]| {
            now.iter().filter(|pattern| !base.contains(pattern)).count()
        };
        (
            added(self.noise.ignored(), self.base_noise.ignored()),
            added(self.noise.kept(), self.base_noise.kept()),
        )
    }

    #[must_use]
    pub const fn shows_hidden_changes(&self) -> bool {
        matches!(self.hidden_list, HiddenList::Open)
    }

    pub(crate) const fn toggle_hidden_list(&mut self) {
        self.hidden_list = self.hidden_list.toggled();
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn toggle_noise_type(&mut self, index: usize) {
        let Some(type_path) = self.noise_types.get(index).cloned() else {
            return;
        };
        let name = short_type_name(&type_path);
        if self.noise.ignores_path(&type_path) {
            self.noise.reveal(&type_path);
            self.status = format!("Showing the changes of {name}");
        } else {
            let before = self.noise.clone();
            if self.noise.hide(&type_path) {
                self.status = format!("Hiding the changes of {name}");
            } else {
                // The pattern would do nothing, so it is not kept either.
                self.noise = before;
                "Kept by a keep pattern of the app".clone_into(&mut self.status);
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn use_noise(&mut self, preset: NoisePreset) {
        self.noise = match preset {
            NoisePreset::App => self.base_noise.clone(),
            NoisePreset::Everything => NoiseFilter::nothing(),
        };
        self.revision = self.revision.wrapping_add(1);
    }

    #[must_use]
    pub const fn input_is_scripted(&self) -> bool {
        self.run.entry().is_some() && !self.run.is_taken_over()
    }

    pub(super) fn pace_script(&mut self, update: Duration, player: Option<&ScenarioPlayer>) {
        self.real_pace = self.real_pace.in_real_time(update);
        self.pace = match (self.run.drive(), self.run.phase()) {
            (Some(Drive::Playing), GalleryPhase::Running) => {
                let sure = player.map_or(1, ScenarioPlayer::sure_frames);
                self.pace.after(update, self.speed, sure)
            }
            _ => Pace::default(),
        };
    }

    pub(super) fn frames_due(&self, player: Option<&ScenarioPlayer>) -> u8 {
        // A jump plays one frame per update at any speed, as the headless runner does.
        let due = match self.run.drive() {
            Some(Drive::Stepping(_) | Drive::Jumping(_)) => 1,
            Some(Drive::Playing) => self.pace.due(),
            Some(Drive::Paused | Drive::TakenOver) | None => 0,
        };
        // The clock has moved by now, so never try a frame that may not play.
        due.min(player.map_or(1, ScenarioPlayer::sure_frames))
    }

    /// Frames of time this update gives the app, `None` while its own clock runs.
    pub(super) fn clock_frames(&self, player: Option<&ScenarioPlayer>) -> Option<u8> {
        if self.recording == Recording::On || self.is_taken_over() {
            return None;
        }
        match self.run.phase() {
            // The headless runner's settle updates move the clock too.
            GalleryPhase::Settling(_) => Some(1),
            // An advance that only halts, or only runs a step's last checks, takes no time.
            GalleryPhase::Running
                if player.is_some_and(|player| {
                    player.halts_next()
                        || (matches!(
                            self.run.drive(),
                            Some(Drive::Stepping(PendingStep::Step { .. }))
                        ) && player.awaits_checks())
                }) =>
            {
                Some(0)
            }
            GalleryPhase::Running => {
                let due = self.frames_due(player);
                Some(due.saturating_sub(u8::from(self.clock_ahead)))
            }
            // This update restarts the scenario.
            GalleryPhase::Finished(0) if self.is_playing() => Some(1),
            GalleryPhase::Finished(_) | GalleryPhase::Idle => None,
        }
    }
}

fn short_type_name(type_path: &str) -> String {
    const DELIMITERS: [char; 6] = ['<', '>', ',', ' ', '(', ')'];
    let mut name = String::with_capacity(type_path.len());
    let mut rest = type_path;
    while !rest.is_empty() {
        let end = rest.find(DELIMITERS).unwrap_or(rest.len());
        let (path, after) = rest.split_at(end);
        name.push_str(path.rsplit("::").next().unwrap_or(path));
        let delimiter_len = after.chars().next().map_or(0, char::len_utf8);
        let (delimiter, after) = after.split_at(delimiter_len);
        name.push_str(delimiter);
        rest = after;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::short_type_name;

    #[test]
    fn a_plain_type_path_is_shortened_to_its_last_segment() {
        assert_eq!(short_type_name("my_game::score::Score"), "Score");
    }

    #[test]
    fn a_generic_type_path_keeps_its_arguments_shortened() {
        assert_eq!(
            short_type_name("bevy_time::time::Time<bevy_time::virt::Virtual>"),
            "Time<Virtual>"
        );
        assert_eq!(
            short_type_name("a::Pair<b::Left, (c::Right, d::Other)>"),
            "Pair<Left, (Right, Other)>"
        );
    }
}
