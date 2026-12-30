//! Project files this editor wrote or restored itself, against an Assets
//! scan that read them before that. Without this a late scan would bring
//! the old bytes back until the next one.

use super::super::project_assets::Snapshot;
use super::ComponentWorkspace;
use std::collections::BTreeMap;
use std::time::Instant;

#[derive(Default)]
pub(in crate::scene_editor) struct OwnFiles {
    /// When each asset's file was last written here.
    written: BTreeMap<String, Instant>,
    /// A scan was overruled: another must tell whether it was only late.
    ask_again: bool,
}

impl OwnFiles {
    pub(in crate::scene_editor) fn wrote(&mut self, asset: &str) {
        self.written.insert(asset.to_owned(), Instant::now());
    }
}

/// Put the editor's file in the place of one read before `written`. A file
/// the editor has taken away again goes; one the scan has not met yet comes
/// with the next. Returns whether anything differed.
fn keep<T: Clone + PartialEq>(
    files: &mut Vec<T>,
    id: impl Fn(&T) -> &str,
    late: impl Fn(&str) -> bool,
    current: impl Fn(&str) -> Option<T>,
) -> bool {
    let mut differed = false;
    files.retain_mut(|file| {
        if !late(id(file)) {
            return true;
        }
        match current(id(file)) {
            Some(own) if own == *file => true,
            Some(own) => {
                *file = own;
                differed = true;
                true
            }
            None => {
                differed = true;
                false
            }
        }
    });
    differed
}

impl ComponentWorkspace {
    /// Keep what this editor wrote after `snapshot` was read.
    pub(in crate::scene_editor) fn keep_own_files(&mut self, snapshot: &mut Snapshot) {
        let read_at = snapshot.read_at;
        self.own_files.written.retain(|_, at| *at > read_at);
        if self.own_files.written.is_empty() {
            return;
        }
        let written = &self.own_files.written;
        let late = |id: &str| written.contains_key(id);
        let prefabs = keep(
            &mut snapshot.prefabs,
            |file| &file.id,
            late,
            |id| self.prefab_files.get(id).cloned(),
        );
        let materials = keep(
            &mut snapshot.materials,
            |file| &file.id,
            late,
            |id| {
                (self.material_files.get(id))
                    .or_else(|| self.broken_material_files.get(id).map(|(file, _)| file))
                    .cloned()
            },
        );
        let clips = keep(
            &mut snapshot.clips,
            |file| &file.id,
            late,
            |id| {
                (self.animation_clip_files.get(id))
                    .or_else(|| self.timeline_files.get(id))
                    .or_else(|| self.material_function_files.get(id))
                    .or_else(|| self.physics_material_files.get(id))
                    .or_else(|| self.sprite_atlases.file(id))
                    .cloned()
            },
        );
        self.own_files.ask_again |= prefabs || materials || clips;
    }

    /// Ask for a scan that tells the files again even when they are as they
    /// were: one changed by another program at that moment still shows.
    pub(in crate::scene_editor) fn ask_for_own_files(&mut self) {
        if self.own_files.ask_again {
            self.own_files.ask_again =
                (self.asset_watcher.as_ref()).is_some_and(|worker| worker.read_again().is_err());
        }
    }
}

#[cfg(test)]
#[path = "own_files_tests.rs"]
mod tests;
