//! Script Gizmos: a file in `Editor/` that declares `gizmos = { script =
//! "gate.lua", draw = function(draw, object) ... end }` draws in the Scene
//! view for every object whose enabled Script uses that file.
//!
//! The draw functions run without being chosen, so they get no `editor`
//! table and only draw (`rot_behavior::draw_editor_gizmos`). A pass runs in
//! Edit mode only, when the scene, an asset, the selection, the gizmo
//! scripts or the Script Gizmos switch changed; its shapes are cached and
//! only projected each frame. While a drag or a scrub shows a pose the
//! scene does not have yet, the gizmos are hidden and no pass runs; the
//! pass after the drop draws the new pose. In Prefab Mode the session holds
//! the prefab's draft, so the gizmos are those of the prefab's objects.
//! A project with no gizmo script pays one count check per frame.
//!
//! A script error turns that file's gizmos off, with one Console error,
//! until the file's text changes. A limit warns once per file text.
//!
//! A pass also records the handles a file draws (`draw.handle_slider` and
//! the others). `component_collider/script_handles.rs` hit tests and drags
//! them; on release the file's `gizmos.on_handle` runs as a command.
use super::{buttons::names, ComponentWorkspace, Entry, FOLDER};
use crate::console::Level;
use crate::strings::Text;
use glam::EulerRot;
use rot_behavior::{
    EditorGizmoHandle, EditorGizmoLimit, EditorGizmoObject, EditorGizmoRoom, EditorScriptGizmos,
    MAX_GIZMO_HANDLES, MAX_GIZMO_SHAPES,
};
use rot_scene::component_scene::Component;
use rot_scene::debug_draw::DebugShape;
use std::collections::{HashMap, HashSet};

/// One file that declares gizmos, as it last loaded.
#[derive(Clone, PartialEq)]
struct GizmoScript {
    file: String,
    text: String,
    gizmos: EditorScriptGizmos,
}

/// What a cached pass was drawn from.
#[derive(Clone, PartialEq)]
struct Key {
    scene: u64,
    assets: u64,
    scripts: u64,
    selection: Vec<String>,
}

#[derive(Default)]
pub(super) struct Gizmos {
    scripts: Vec<GizmoScript>,
    /// Moves when `scripts` changes.
    generation: u64,
    key: Option<Key>,
    shapes: Vec<DebugShape>,
    /// The handles the last pass drew, with the file that drew each.
    handles: Vec<(String, EditorGizmoHandle)>,
    /// Files turned off by an error, with the text that failed.
    off: HashMap<String, String>,
    /// Limits already reported for each file's text.
    warned: HashMap<String, (String, HashSet<EditorGizmoLimit>)>,
    /// Passes run, for tests.
    #[cfg(test)]
    pub(super) passes: usize,
}

impl Gizmos {
    /// After a scan: note the files that declare gizmos now.
    pub(super) fn refresh(&mut self, entries: &[Entry]) {
        let scripts: Vec<_> = entries
            .iter()
            .filter_map(|entry| {
                let gizmos = entry.declaration.as_ref().ok()?.gizmos.clone()?;
                Some(GizmoScript {
                    file: entry.file.clone(),
                    text: entry.text.clone(),
                    gizmos,
                })
            })
            .collect();
        if scripts != self.scripts {
            self.scripts = scripts;
            self.generation = self.generation.wrapping_add(1);
        }
    }
}

impl ComponentWorkspace {
    /// Each Scene view frame: bring the cached gizmos up to date if
    /// anything they depend on changed. Returns whether to paint them.
    pub(in crate::scene_editor) fn script_gizmos_frame(&mut self) -> bool {
        if self.editor_scripts.gizmos.scripts.is_empty() {
            return false;
        }
        if !self.workspace.prefs.script_gizmos
            || self.runtime.in_play_mode()
            || self.runtime.displayed_frame().is_some()
        {
            // Off or in Play: run again when shown again.
            self.editor_scripts.gizmos.key = None;
            self.editor_scripts.gizmos.handles.clear();
            return false;
        }
        // A component number being dragged is in no scene yet: the shapes of
        // the saved one stay.
        if self.edit_pending_beside_value() {
            // A handle drag keeps the shapes it was started from.
            return self.script_handles.active();
        }
        let mut selection: Vec<String> = self.selection.iter().cloned().collect();
        selection.sort_unstable();
        let key = Key {
            scene: self.session.revision(),
            assets: self.material_asset_revision(),
            scripts: self.editor_scripts.gizmos.generation,
            selection,
        };
        if self.editor_scripts.gizmos.key.as_ref() != Some(&key) {
            self.run_script_gizmos();
            self.editor_scripts.gizmos.key = Some(key);
        }
        true
    }

    /// The shapes the last pass drew.
    pub(in crate::scene_editor) fn script_gizmo_shapes(&self) -> &[DebugShape] {
        &self.editor_scripts.gizmos.shapes
    }

    /// The handles the last pass drew, each with the file that drew it.
    pub(in crate::scene_editor) fn script_gizmo_handles(&self) -> &[(String, EditorGizmoHandle)] {
        &self.editor_scripts.gizmos.handles
    }

    /// The object table `on_handle` receives for `object` from `file`, as
    /// a pass would build it now.
    pub(super) fn gizmo_object(&self, file: &str, object: &str) -> Option<EditorGizmoObject> {
        let script = self
            .editor_scripts
            .gizmos
            .scripts
            .iter()
            .find(|script| script.file == file)?;
        self.gizmo_objects(&script.gizmos)
            .into_iter()
            .find(|found| found.id == object)
    }

    fn run_script_gizmos(&mut self) {
        #[cfg(test)]
        {
            self.editor_scripts.gizmos.passes += 1;
        }
        let scripts = self.editor_scripts.gizmos.scripts.clone();
        let mut shapes = Vec::new();
        let mut handles = Vec::new();
        let mut messages = Vec::new();
        for script in scripts {
            if self.editor_scripts.gizmos.off.get(&script.file) == Some(&script.text) {
                continue;
            }
            let objects = self.gizmo_objects(&script.gizmos);
            if objects.is_empty() {
                continue;
            }
            let chunk = format!("{FOLDER}/{}", script.file);
            let room = EditorGizmoRoom {
                shapes: MAX_GIZMO_SHAPES.saturating_sub(shapes.len()),
                handles: MAX_GIZMO_HANDLES.saturating_sub(handles.len()),
            };
            let pass = rot_behavior::draw_editor_gizmos(&chunk, &script.text, &objects, room);
            let gizmos = &mut self.editor_scripts.gizmos;
            messages.extend(pass.printed.into_iter().map(|line| (Level::Info, line)));
            let warned = gizmos
                .warned
                .entry(script.file.clone())
                .or_insert_with(|| (script.text.clone(), HashSet::new()));
            if warned.0 != script.text {
                *warned = (script.text.clone(), HashSet::new());
            }
            for (kind, warning) in pass.warnings {
                if warned.1.insert(kind) {
                    messages.push((
                        Level::Warning,
                        Text::ScriptGizmosLimit
                            .plain()
                            .replace("{file}", &chunk)
                            .replace("{warning}", &warning),
                    ));
                }
            }
            match pass.error {
                Some(error) => {
                    gizmos.off.insert(script.file, script.text);
                    messages.push((
                        Level::Error,
                        Text::ScriptGizmosOff
                            .plain()
                            .replace("{file}", &chunk)
                            .replace("{error}", &error),
                    ));
                }
                None => {
                    shapes.extend(pass.shapes);
                    handles.extend(
                        pass.handles
                            .into_iter()
                            .map(|handle| (script.file.clone(), handle)),
                    );
                }
            }
        }
        self.editor_scripts.gizmos.shapes = shapes;
        self.editor_scripts.gizmos.handles = handles;
        for (level, message) in messages {
            self.console
                .push(level, Text::EditorScriptSource.plain(), message);
        }
    }

    /// The enabled objects in the open scene with an enabled Script whose
    /// file is `gizmos.script`, in scene order.
    fn gizmo_objects(&self, gizmos: &EditorScriptGizmos) -> Vec<EditorGizmoObject> {
        let Some(store) = self.assets.as_ref() else {
            return Vec::new();
        };
        let objects = &self.session.scene().objects;
        let active = |index: usize| {
            let mut at = Some(index);
            while let Some(index) = at {
                if !objects.get(index).is_some_and(|object| object.enabled) {
                    return false;
                }
                at = self.parents.get(index).copied().flatten();
            }
            true
        };
        let mut found = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            let selected = self.selection.contains(&object.id);
            if gizmos.selected_only && !selected {
                continue;
            }
            let Some((component, binding)) = object.components.iter().find_map(|component| {
                let Component::Script {
                    binding,
                    source_kind: Some(_),
                    ..
                } = &component.kind
                else {
                    return None;
                };
                let info = store.asset_info(&binding.source_id)?;
                (component.enabled && names(&gizmos.script, &info.source))
                    .then_some((component.id.clone(), binding))
            }) else {
                continue;
            };
            let Some(world) = self.preview_world.get(index).filter(|_| active(index)) else {
                continue;
            };
            let (_, rotation, translation) = world.to_scale_rotation_translation();
            let (z, y, x) = rotation.normalize().to_euler(EulerRot::ZYX);
            let declared = self
                .property_metadata(&binding.source_id)
                .and_then(|metadata| metadata.as_ref().as_ref().ok().cloned().flatten())
                .unwrap_or_default();
            let rot_behavior::ScriptProperties {
                fields: mut properties,
                hints,
                // The layout shapes the Inspector only; gizmos read values.
                layout: _,
                layout_warning: _,
            } = declared;
            for (name, value) in &binding.properties {
                match properties.iter_mut().find(|(field, _)| field == name) {
                    // The value the script reads: clamped to a range, or
                    // the default when it no longer fits.
                    Some((_, slot)) => {
                        if let Some(fitted) =
                            rot_behavior::fitted_property(Some(value), slot, hints.get(name))
                        {
                            *slot = fitted.into_owned();
                        }
                    }
                    None => properties.push((name.clone(), value.clone())),
                }
            }
            found.push(EditorGizmoObject {
                id: object.id.clone(),
                name: object.name.clone(),
                component,
                selected,
                position: translation.to_array(),
                rotation: [x, y, z],
                scale: [world.x_axis, world.y_axis, world.z_axis]
                    .map(|axis| axis.truncate().length()),
                properties,
            });
        }
        found
    }
}

#[cfg(test)]
#[path = "editor_script_gizmos_tests.rs"]
mod tests;
