//! Watched directories are polled every [`WATCH_INTERVAL`] updates by
//! modification time and length.

use alloc::sync::Arc;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use bevy::{
    ecs::resource::Resource,
    log::{error, warn},
};

use super::Reload;
use crate::{
    check::Check,
    extension::call_app,
    files::{load_ron_file, name_below, path_below, ron_files},
    scenario::Scenario,
    script::Registry,
    variant::{Variant, repeated_name, repeated_name_text},
};

pub const WATCH_INTERVAL: u32 = 30;

pub(super) type FileStamp = (Option<SystemTime>, u64);

pub(super) fn stamp_of(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok(), meta.len()))
}

#[derive(Clone)]
struct Prepare(Arc<dyn Fn(Scenario) -> Scenario + Send + Sync>);

impl core::fmt::Debug for Prepare {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Prepare(..)")
    }
}

#[derive(Debug, Clone)]
struct WatchedDir {
    group: usize,
    dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct GalleryEntry {
    pub scenario: Scenario,
    pub description: String,
    source: Option<PathBuf>,
    /// `source` below its watched directory; empty for an entry without a file.
    below: String,
    error: Option<String>,
    /// A placeholder that cannot be played: no version of the file has loaded.
    unloaded: bool,
    stamp: Option<FileStamp>,
    /// `error` comes from the directory scan, not from loading the file, so the
    /// next scan that finds the file reads it again whatever its stamp.
    scan_error: bool,
    /// Changed in the gallery since `source` was last read.
    edited: bool,
}

impl GalleryEntry {
    #[must_use]
    pub const fn new(scenario: Scenario) -> Self {
        Self {
            scenario,
            description: String::new(),
            source: None,
            below: String::new(),
            error: None,
            unloaded: false,
            stamp: None,
            scan_error: false,
            edited: false,
        }
    }

    fn from_file(dir: &Path, path: &Path, registry: &Registry, prepare: Option<&Prepare>) -> Self {
        let mut entry = Self::new(Scenario::new(name_below(dir, path)));
        entry.source = Some(path.to_path_buf());
        entry.below = path_below(dir, path);
        entry.unloaded = true;
        entry.reload(registry, prepare);
        entry
    }

    /// A file that fails to load keeps the last good scenario.
    fn reload(&mut self, registry: &Registry, prepare: Option<&Prepare>) {
        let Some(path) = self.source.clone() else {
            return;
        };
        self.stamp = stamp_of(&path);
        self.scan_error = false;
        let loaded = load_ron_file(&path, registry)
            .map_err(|error| error.to_string())
            .and_then(|scenario| match prepare {
                Some(prepare) => call_app(format_args!("the gallery's prepare closure"), || {
                    (prepare.0)(scenario)
                }),
                None => Ok(scenario),
            });
        match loaded {
            Ok(scenario) => {
                self.scenario = scenario;
                self.error = None;
                self.unloaded = false;
                self.edited = false;
            }
            Err(error) => self.error = Some(error),
        }
    }

    #[must_use]
    pub fn source(&self) -> Option<&Path> {
        self.source.as_deref()
    }

    pub(crate) const fn is_edited(&self) -> bool {
        self.edited
    }

    pub(crate) fn add_expect(&mut self, check: Check) {
        self.scenario.push_expect(check);
        self.edited = true;
    }

    /// Why the file does not load; the scenario is then the last version that did.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    #[must_use]
    pub const fn is_unloaded(&self) -> bool {
        self.unloaded
    }

    #[must_use]
    pub fn matches(&self, group: &str, filter: &str) -> bool {
        let haystack = format!(
            "{} {} {group} {}",
            self.scenario.name(),
            self.description,
            self.below
        )
        .to_lowercase();
        filter
            .to_lowercase()
            .split_whitespace()
            .all(|word| haystack.contains(word))
    }

    #[must_use]
    pub fn described(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }
}

impl From<Scenario> for GalleryEntry {
    fn from(scenario: Scenario) -> Self {
        Self::new(scenario)
    }
}

#[derive(Debug, Clone)]
pub struct GalleryGroup {
    pub name: String,
    pub entries: Vec<GalleryEntry>,
}

/// The catalog: groups of scenarios. [`crate::GalleryAction`] addresses an
/// entry by its index counted across all groups.
#[derive(Resource, Debug, Clone, Default)]
pub struct Gallery {
    groups: Vec<GalleryGroup>,
    /// Empty means entries are played as written.
    variants: Vec<Variant>,
    watched: Vec<WatchedDir>,
    /// Kept until the plugin can log them: the app may not have a logger yet.
    first_scan_errors: Vec<String>,
    registry: Option<Registry>,
    prepare: Option<Prepare>,
    /// Bumped on each change to the catalog so the UI is rebuilt.
    revision: u32,
}

impl Gallery {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            groups: Vec::new(),
            variants: Vec::new(),
            watched: Vec::new(),
            first_scan_errors: Vec::new(),
            registry: None,
            prepare: None,
            revision: 0,
        }
    }

    /// Watches the files [`crate::ron_files`] finds in `dir`; a deleted file or failed scan keeps
    /// its entries, marked. Call [`Gallery::prepare_files`] first.
    #[must_use]
    pub fn directory(
        mut self,
        name: impl Into<String>,
        dir: impl Into<PathBuf>,
        registry: &Registry,
    ) -> Self {
        let dir = dir.into();
        let entries: Vec<GalleryEntry> = ron_files(&dir)
            .unwrap_or_else(|error| {
                self.first_scan_errors.push(error.to_string());
                Vec::new()
            })
            .iter()
            .map(|path| GalleryEntry::from_file(&dir, path, registry, self.prepare.as_ref()))
            .collect();
        self.watched.push(WatchedDir {
            group: self.groups.len(),
            dir,
        });
        self.registry = Some(registry.clone());
        self.groups.push(GalleryGroup {
            name: name.into(),
            entries,
        });
        self
    }

    /// Applies to every scenario [`Gallery::directory`] reads, on reload too.
    /// Set it before the directories.
    #[must_use]
    pub fn prepare_files(
        mut self,
        prepare: impl Fn(Scenario) -> Scenario + Send + Sync + 'static,
    ) -> Self {
        self.prepare = Some(Prepare(Arc::new(prepare)));
        self
    }

    pub(crate) fn log_refusal(&self) {
        if let Some(why) = self.refusal() {
            error!("{why}");
        }
    }

    pub(crate) fn log_first_scan_errors(&self) {
        for error in &self.first_scan_errors {
            warn!("a gallery directory could not be read: {error}");
        }
    }

    #[must_use]
    pub(crate) const fn is_watching(&self) -> bool {
        !self.watched.is_empty()
    }

    #[must_use]
    pub(crate) const fn revision(&self) -> u32 {
        self.revision
    }

    pub(crate) fn poll_files(&mut self) -> Vec<Reload> {
        let mut reloads = Vec::new();
        let Some(registry) = self.registry.clone() else {
            return reloads;
        };
        let prepare = self.prepare.clone();
        for watched in self.watched.clone() {
            let scan = ron_files(&watched.dir);
            let before: usize = self
                .groups
                .iter()
                .take(watched.group)
                .map(|group| group.entries.len())
                .sum();
            let Some(group) = self.groups.get_mut(watched.group) else {
                continue;
            };
            let files = match scan {
                Ok(files) => files,
                Err(error) => {
                    // A failed scan says nothing about the files.
                    let message = format!("The directory could not be read: {error}");
                    for (at, entry) in group.entries.iter_mut().enumerate() {
                        if entry.source.is_some() && entry.error.as_ref() != Some(&message) {
                            entry.error = Some(message.clone());
                            entry.scan_error = true;
                            reloads.push(Reload::Changed(before + at));
                        }
                    }
                    continue;
                }
            };
            for (at, entry) in group.entries.iter_mut().enumerate() {
                let Some(path) = entry.source.clone() else {
                    continue;
                };
                if !files.contains(&path) {
                    let gone = "The file is gone".to_owned();
                    if entry.error.as_ref() != Some(&gone) {
                        entry.error = Some(gone);
                        entry.scan_error = true;
                        reloads.push(Reload::Changed(before + at));
                    }
                } else if entry.scan_error || stamp_of(&path) != entry.stamp {
                    entry.reload(&registry, prepare.as_ref());
                    reloads.push(Reload::Changed(before + at));
                }
            }
            for path in files {
                let known = group
                    .entries
                    .iter()
                    .any(|entry| entry.source.as_deref() == Some(path.as_path()));
                if !known {
                    let at = before + group.entries.len();
                    group.entries.push(GalleryEntry::from_file(
                        &watched.dir,
                        &path,
                        &registry,
                        prepare.as_ref(),
                    ));
                    reloads.push(Reload::Added(at));
                }
            }
        }
        if !reloads.is_empty() {
            self.revision = self.revision.wrapping_add(1);
        }
        reloads
    }

    #[must_use]
    pub fn group<E: Into<GalleryEntry>>(
        mut self,
        name: impl Into<String>,
        entries: impl IntoIterator<Item = E>,
    ) -> Self {
        self.groups.push(GalleryGroup {
            name: name.into(),
            entries: entries.into_iter().map(Into::into).collect(),
        });
        self
    }

    /// List [`Variant::default`] to keep the entries as written. Two with one
    /// name ([`Variant::new`]) make the gallery log an error, show it in the
    /// status line and play nothing; a run of everything fails.
    #[must_use]
    pub fn variants(mut self, variants: impl IntoIterator<Item = Variant>) -> Self {
        self.variants = variants.into_iter().collect();
        self
    }

    /// Why nothing in this gallery may play.
    pub(crate) fn refusal(&self) -> Option<String> {
        repeated_name(&self.variants).map(|name| repeated_name_text(&name))
    }

    #[must_use]
    pub fn variant(&self, index: usize) -> Option<&Variant> {
        self.variants.get(index)
    }

    #[must_use]
    pub fn variant_list(&self) -> &[Variant] {
        &self.variants
    }

    /// One when there are no variants.
    #[must_use]
    pub fn variant_count(&self) -> usize {
        self.variants.len().max(1)
    }

    #[must_use]
    pub fn tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = self
            .entries()
            .flat_map(|(_, entry)| entry.scenario.tag_names().iter().cloned())
            .collect();
        tags.sort();
        tags.dedup();
        tags
    }

    pub(super) fn has_tag(&self, tag: &str) -> bool {
        self.entries()
            .any(|(_, entry)| entry.scenario.tag_names().iter().any(|own| own == tag))
    }

    /// Indexes of the entries whose name, description, group title or file path below its
    /// directory holds every word of `filter`.
    #[must_use]
    pub fn matching(&self, filter: &str) -> Vec<usize> {
        let mut found = Vec::new();
        let mut first = 0;
        for group in &self.groups {
            for (at, entry) in group.entries.iter().enumerate() {
                if entry.matches(&group.name, filter) {
                    found.push(first + at);
                }
            }
            first += group.entries.len();
        }
        found
    }

    /// Each entry's name, followed by its path where another entry has the same name.
    pub(super) fn listed_names(&self) -> Vec<String> {
        let mut uses = HashMap::<&str, usize>::new();
        for (_, entry) in self.entries() {
            *uses.entry(entry.scenario.name()).or_default() += 1;
        }
        self.entries()
            .map(|(_, entry)| {
                let name = entry.scenario.name();
                if !entry.below.is_empty() && uses.get(name).is_some_and(|uses| *uses > 1) {
                    format!("{name} ({})", entry.below)
                } else {
                    name.to_owned()
                }
            })
            .collect()
    }

    /// The listed names, followed by the group title where another group lists the same one.
    pub(super) fn distinct_names(&self) -> Vec<String> {
        let listed = self.listed_names();
        let titles: Vec<&str> = self
            .groups
            .iter()
            .flat_map(|group| group.entries.iter().map(|_| group.name.as_str()))
            .collect();
        let mut first = HashMap::<&str, &str>::new();
        let mut shared = HashSet::<&str>::new();
        for (name, title) in listed.iter().zip(&titles) {
            if first.entry(name).or_insert(title) != title {
                shared.insert(name);
            }
        }
        listed
            .iter()
            .zip(&titles)
            .map(|(name, title)| {
                if shared.contains(name.as_str()) {
                    format!("{name} in {title:?}")
                } else {
                    name.clone()
                }
            })
            .collect()
    }

    pub(super) fn distinct_name(&self, index: usize) -> Option<String> {
        self.distinct_names().into_iter().nth(index)
    }

    pub(super) fn listed(&self, filter: &str, tag: Option<&str>) -> Vec<usize> {
        let mut listed = self.matching(filter);
        listed.retain(|index| {
            tag.is_none_or(|tag| {
                self.get(*index)
                    .is_some_and(|entry| entry.scenario.tag_names().iter().any(|own| own == tag))
            })
        });
        listed
    }

    #[must_use]
    pub fn groups(&self) -> &[GalleryGroup] {
        &self.groups
    }

    /// Pairs each entry with its index counted across all groups.
    pub fn entries(&self) -> impl Iterator<Item = (usize, &GalleryEntry)> {
        self.groups
            .iter()
            .flat_map(|group| group.entries.iter())
            .enumerate()
    }

    #[must_use]
    pub fn get(&self, index: usize) -> Option<&GalleryEntry> {
        self.entries()
            .find_map(|(at, entry)| (at == index).then_some(entry))
    }

    pub(crate) fn get_mut(&mut self, index: usize) -> Option<&mut GalleryEntry> {
        self.groups
            .iter_mut()
            .flat_map(|group| group.entries.iter_mut())
            .nth(index)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.groups.iter().map(|group| group.entries.len()).sum()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "tests may panic")]

    use super::*;
    use crate::{Step, test_dir::TestDir};

    #[test]
    fn a_file_restored_with_the_same_stamp_is_reloaded_and_reported() {
        let dir = TestDir::new("catalog-restored");
        let file = dir.join("a.ron");
        let away = dir.join("elsewhere");
        let text = Scenario::new("a")
            .steps([Step::wait(1)])
            .to_ron()
            .expect("a scenario exports");
        fs::write(&file, text).expect("written");
        let mut gallery =
            Gallery::new().directory("Files", dir.to_path_buf(), &Registry::default());
        let revision = gallery.revision();

        fs::rename(&file, &away).expect("moved away");
        let reloads = gallery.poll_files();
        assert!(matches!(reloads.as_slice(), [Reload::Changed(0)]));
        assert_eq!(
            gallery.get(0).and_then(GalleryEntry::error),
            Some("The file is gone")
        );
        assert_ne!(gallery.revision(), revision, "the catalog is told");

        // A rename keeps the modification time and length: the same stamp.
        fs::rename(&away, &file).expect("moved back");
        let revision = gallery.revision();
        let reloads = gallery.poll_files();
        assert!(matches!(reloads.as_slice(), [Reload::Changed(0)]));
        assert!(gallery.get(0).is_some_and(|entry| entry.error().is_none()));
        assert_ne!(gallery.revision(), revision, "the catalog is told again");
    }

    #[test]
    fn an_entry_matches_every_word_of_the_filter_in_its_name_or_description() {
        let entry = GalleryEntry::new(Scenario::new("add 2")).described("Two clicks");
        assert!(entry.matches("Group", ""));
        assert!(entry.matches("Group", "ADD"));
        assert!(entry.matches("Group", "two"));
        assert!(entry.matches("Group", "add  clicks"));
        assert!(!entry.matches("Group", "add three"));
    }

    fn two_groups() -> Gallery {
        Gallery::new()
            .group("Counting", [Scenario::new("add 2"), Scenario::new("add 3")])
            .group("Forms", [Scenario::new("form")])
    }

    #[test]
    fn a_word_found_only_in_a_group_title_matches_every_entry_of_the_group() {
        let gallery = two_groups();
        assert_eq!(gallery.matching("counting"), [0, 1]);
        assert_eq!(gallery.matching("FORMS"), [2]);
    }

    #[test]
    fn a_word_split_across_name_and_group_title_matches() {
        let gallery = two_groups();
        assert_eq!(gallery.matching("counting add 3"), [1]);
        assert_eq!(gallery.matching("counting nothing"), Vec::<usize>::new());
    }
}
