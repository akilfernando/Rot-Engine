//! The scripts a running scene can stop in, for a debugger in another
//! process: it knows the project's files, and the game's own names for them
//! change from scene to scene.
use std::collections::BTreeMap;
use std::sync::Arc;

use rot_scene::component_scene::ComponentScene;
use rot_scene::Authoring;

use crate::{source_hash, Engine, Runtime};

/// A script as breakpoints name it, with the file it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningScript {
    /// The `source_id` of a breakpoint in it.
    pub id: String,
    /// The project path, such as `Assets/Door.lua`; empty for a script
    /// without a file.
    pub path: String,
    /// The SHA-256 of its text.
    pub hash: String,
}

/// The scripts of one scene found so far. A script stays listed when the last
/// object that ran it goes.
#[derive(Default)]
pub struct RunningScripts {
    seen: Option<Arc<Authoring>>,
    scripts: BTreeMap<String, RunningScript>,
}

impl RunningScripts {
    pub fn list(&self) -> Vec<RunningScript> {
        self.scripts.values().cloned().collect()
    }

    /// Look for scripts that came since the last call, as when a prefab or a
    /// World Part comes in. Costs a comparison while no object came or went.
    /// True when there are new ones.
    pub fn update(&mut self, engine: &Engine, runtime: &Runtime, scene: &ComponentScene) -> bool {
        let first = self.seen.is_none();
        if self
            .seen
            .as_ref()
            .is_some_and(|seen| Arc::ptr_eq(seen, &runtime.authoring))
        {
            return false;
        }
        self.seen = Some(Arc::clone(&runtime.authoring));
        let before = self.scripts.len();
        if first {
            // Prefabs too, before the first one is spawned.
            let prefabs = scene.runtime_prefabs.values().map(|prefab| prefab.scene());
            for scene in std::iter::once(scene).chain(prefabs) {
                for (id, file) in &scene.script_files {
                    self.add(id, Some(&file.path), &file.text);
                }
            }
            for file in engine.project_modules.borrow().files.values() {
                self.add(&file.asset_id, Some(&file.path), &file.text);
            }
        }
        let live = runtime.component_scene().map(|scene| &scene.script_files);
        for (id, source) in &runtime.authoring.sources {
            // A label is a path cut to 128 bytes: only for want of a file.
            let file = live.and_then(|files| files.get(id));
            let path = file.map(|file| file.path.as_str());
            self.add(id, path.or(source.label.as_deref()), &source.text);
        }
        self.scripts.len() != before
    }

    fn add(&mut self, id: &str, path: Option<&str>, text: &str) {
        if !self.scripts.contains_key(id) {
            let script = RunningScript {
                id: id.into(),
                path: path.unwrap_or_default().into(),
                hash: source_hash(text),
            };
            self.scripts.insert(id.into(), script);
        }
    }
}
