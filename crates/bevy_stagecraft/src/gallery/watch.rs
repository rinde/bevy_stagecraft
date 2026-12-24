//! Reads scenario files again when they change, never during a run of
//! everything or of the list. A good reload of the selected entry restarts it unless
//! recording; a file that does not load keeps the entry and reports the reason.

use bevy::ecs::system::{Local, ResMut};

use super::{
    Gallery, GalleryEntry, GalleryState, Reload, catalog::WATCH_INTERVAL, state::SelectedFile,
};

fn is_own(gallery: &Gallery, state: &GalleryState, index: usize) -> bool {
    gallery
        .get(index)
        .and_then(GalleryEntry::source)
        .is_some_and(|path| state.wrote(path))
}

pub(super) fn reload_changed_files(
    mut gallery: ResMut<Gallery>,
    mut state: ResMut<GalleryState>,
    mut updates: Local<u32>,
) {
    if !gallery.is_watching() || state.is_running_all() || state.is_running_listed() {
        return;
    }
    *updates = updates.wrapping_add(1);
    if !(*updates).is_multiple_of(WATCH_INTERVAL) {
        return;
    }
    let reloads = gallery.poll_files();
    if reloads.is_empty() {
        return;
    }
    for reload in reloads {
        match reload {
            Reload::Added(index) => {
                state.insert_entry(index);
                if !is_own(&gallery, &state, index) {
                    "A new scenario file was added".clone_into(&mut state.status);
                }
            }
            Reload::Changed(index) => {
                let Some(entry) = gallery.get(index) else {
                    continue;
                };
                let name = gallery.distinct_name(index).unwrap_or_default();
                if let Some(error) = entry.error() {
                    let first = error.lines().next().unwrap_or_default();
                    state.status = format!("{name} does not load: {first}");
                } else {
                    state.forget_results(index);
                    if !is_own(&gallery, &state, index) {
                        state.status = format!("Reloaded {name}");
                    }
                    if state.selected() == Some(index) && !state.is_recording() {
                        state.selected_file = SelectedFile::Reloaded;
                    }
                }
            }
        }
    }
    state.revision = state.revision.wrapping_add(1);
}
