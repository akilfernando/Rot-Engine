//! Material Function files in the editor: the files read from Assets, the
//! scene's stored copies kept current by digest, a file opened in the graph
//! canvas, and Apply, which writes the file and updates every scene
//! material that places it in one Undo step.
use super::{graph_editor, project_directory, ComponentWorkspace, Draft};
use crate::strings::Text;
use rot_scene::component_scene::ProjectFileEdit;
use rot_scene::{
    LoadedMaterialFunction, MaterialFunction, MaterialFunctionLibrary, MaterialGraph,
    MaterialNodeKind, OpaqueMaterial, SceneError,
};
use std::collections::BTreeMap;
use std::sync::Arc;

#[path = "material_function_mcp.rs"]
pub(in crate::scene_editor) mod mcp;
#[cfg(test)]
#[path = "material_function_editor_tests.rs"]
mod tests;

/// The file name of `source` without its folder and ending.
pub(in crate::scene_editor) fn function_file_name(source: &str) -> String {
    let leaf = source.rsplit('/').next().unwrap_or(source);
    leaf.strip_suffix(rot_scene::MATERIAL_FUNCTION_EXTENSION)
        .unwrap_or(leaf)
        .to_owned()
}

/// Whether `material`'s graph places the function file `asset`, directly
/// or inside another function.
fn places(material: &OpaqueMaterial, asset: &str) -> bool {
    material
        .material_graph
        .as_ref()
        .is_some_and(|graph| graph.authored().reaches_function(asset))
}

/// `material` with each Function node given the files in `library` that
/// differ from its stored copy; `None` when nothing differs.
fn refreshed(
    material: &OpaqueMaterial,
    library: &MaterialFunctionLibrary,
) -> Option<Result<OpaqueMaterial, rot_scene::MaterialGraphError>> {
    let mut graph = material.material_graph.as_ref()?.authored().clone();
    if !graph.refresh_functions(library) {
        return None;
    }
    let mut next = material.clone();
    Some(next.set_material_graph(graph).map(|()| next))
}

/// A material's name for messages: its own name, else its ID.
fn material_name<'a>(id: &'a str, material: &'a OpaqueMaterial) -> &'a str {
    material.name.as_deref().unwrap_or(id)
}

impl ComponentWorkspace {
    /// Keep the readable Material Function files of an Assets snapshot.
    pub(in crate::scene_editor) fn adopt_material_functions(
        &mut self,
        files: Vec<rot_assets::MaterialFunctionFile>,
    ) {
        let mut library: MaterialFunctionLibrary = files
            .iter()
            .filter_map(|file| {
                let loaded = LoadedMaterialFunction::read(&file.bytes).ok()?;
                Some((file.id.clone(), loaded))
            })
            .collect();
        rot_scene::link_material_functions(&mut library);
        self.material_function_files = files
            .into_iter()
            .map(|file| (file.id.clone(), file))
            .collect();
        if library != self.material_functions {
            self.material_functions = library;
            self.refresh_resolved_functions();
            self.material_refresh_pending = true;
        }
    }

    /// Record a function file this editor just wrote or restored.
    pub(in crate::scene_editor) fn accept_material_function_bytes(
        &mut self,
        asset: String,
        source: String,
        bytes: Arc<[u8]>,
    ) {
        #[cfg(any(target_os = "linux", windows))]
        self.own_files.wrote(&asset);
        let digest = rot_scene::material_function_digest(&bytes);
        if let Ok(loaded) = LoadedMaterialFunction::read(&bytes) {
            self.material_functions.insert(asset.clone(), loaded);
        } else {
            self.material_functions.remove(&asset);
        }
        // Files that place this one take its new copy.
        rot_scene::link_material_functions(&mut self.material_functions);
        self.material_function_files.insert(
            asset.clone(),
            rot_assets::MaterialFunctionFile {
                id: asset,
                source,
                hash: digest,
                bytes,
            },
        );
        self.refresh_resolved_functions();
    }

    /// The function files for the graph canvas, by name.
    pub(in crate::scene_editor) fn material_function_choices(
        &self,
    ) -> Vec<graph_editor::FunctionFile> {
        let mut choices: Vec<_> = self
            .material_function_files
            .values()
            .map(|file| graph_editor::FunctionFile {
                id: file.id.clone(),
                name: function_file_name(&file.source),
                loaded: self.material_functions.get(&file.id).cloned(),
            })
            .collect();
        choices.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        choices
    }

    /// Give the material files' resolved copies the current functions, so
    /// a material assigned from Assets places the file as it is now. The
    /// files on disk keep their copy until they are saved again.
    pub(in crate::scene_editor) fn refresh_resolved_functions(&mut self) {
        for resolved in self.material_resolved.values_mut() {
            if let Some(Ok(material)) = refreshed(&resolved.material, &self.material_functions) {
                resolved.material = material;
            }
        }
    }

    /// Bring each scene material's function copies up to date with the
    /// files, by digest. A material whose function no longer fits keeps
    /// its stored copy; a missing file leaves it as it is. Each problem is
    /// told once in the Console.
    pub(in crate::scene_editor) fn reconcile_material_functions(&mut self) {
        if self.assets.is_none() {
            return;
        }
        let mut updates = Vec::new();
        let mut warnings = Vec::new();
        // Each missing file, with the materials that place it.
        let mut missing: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (id, material) in &self.session.scene().materials {
            let Some(graph) = material.material_graph.as_ref() else {
                continue;
            };
            for function in graph.authored().function_ids() {
                if !self.material_function_files.contains_key(function) {
                    let users = missing.entry(function).or_default();
                    let name = format!("{:?}", material_name(id, material));
                    if !users.contains(&name) {
                        users.push(name);
                    }
                }
            }
            match refreshed(material, &self.material_functions) {
                Some(Ok(next)) => updates.push((id.clone(), next)),
                Some(Err(error)) => {
                    let names = graph
                        .authored()
                        .function_ids()
                        .collect::<Vec<_>>()
                        .join(", ");
                    warnings.push((
                        format!("stale {id} {error}"),
                        Text::MaterialFunctionStaleWarning
                            .plain()
                            .replace("{material}", &format!("{:?}", material_name(id, material)))
                            .replace("{function}", &names)
                            .replace("{error}", &error.to_string()),
                    ));
                }
                None => {}
            }
        }
        for (function, users) in missing {
            warnings.push((
                format!("missing {function}"),
                Text::MaterialFunctionMissingWarning
                    .plain()
                    .replace("{function}", &format!("{function:?}"))
                    .replace("{materials}", &users.join(", ")),
            ));
        }
        let revision = self.session.revision();
        for (id, value) in updates {
            let _ = self
                .session
                .refresh_material(self.session.revision(), &id, value);
        }
        if self.session.revision() != revision {
            self.refresh();
        }
        for (key, message) in warnings {
            if self.material_function_warnings.insert(key) {
                self.console.push(
                    crate::console::Level::Warning,
                    Text::MaterialFunctionKind.plain(),
                    message,
                );
            }
        }
    }

    /// Open the file the Function node at `index` places in the canvas.
    pub(in crate::scene_editor) fn open_material_function(
        &self,
        mut graph: graph_editor::Draft,
        index: usize,
    ) -> graph_editor::Draft {
        let Some(MaterialNodeKind::Function { function, .. }) =
            graph.graph.nodes.get(index).map(|node| &node.kind)
        else {
            return graph;
        };
        let choice = self
            .material_function_choices()
            .into_iter()
            .find(|choice| choice.id == *function);
        let file = self.material_function_files.get(function);
        let (Some(choice), Some(file)) = (choice, file) else {
            graph.error = Some(Text::MaterialFunctionNotFound.plain().into());
            return graph;
        };
        match MaterialFunction::read_json(&file.bytes) {
            Ok(body) => graph.open_function(&choice, file.bytes.clone(), body),
            Err(error) => {
                graph.error = Some(error.to_string());
                graph
            }
        }
    }

    /// Apply the function open in `graph` with [`Self::write_material_function`].
    /// `editing` names the material the function was opened from, whose
    /// graph in the canvas is checked too. Returns the file as written.
    pub(in crate::scene_editor) fn apply_material_function(
        &mut self,
        graph: &graph_editor::Draft,
        editing: &str,
    ) -> Result<LoadedMaterialFunction, String> {
        let (Some(mode), Some(body)) = (graph.function_mode(), graph.function_body()) else {
            return Err(Text::MaterialFunctionNotFound.plain().into());
        };
        self.write_material_function(
            &mode.asset,
            &mode.before,
            body,
            Some((editing, &mode.material.graph)),
        )
    }

    /// Replace the function file `asset`, read as `before`, with `body`:
    /// refuse a renamed or removed input that a material connects and an
    /// edit that a scene material cannot compile, then write the file over
    /// `before` and update every scene material that places it, in one Undo
    /// step. `opened` is a material graph being edited outside the scene.
    pub(in crate::scene_editor) fn write_material_function(
        &mut self,
        asset: &str,
        before: &Arc<[u8]>,
        mut body: MaterialFunction,
        opened: Option<(&str, &MaterialGraph)>,
    ) -> Result<LoadedMaterialFunction, String> {
        // The functions it places, at every level, as the files are now;
        // one that leads back to this file, or nests too deep, is refused.
        body.link(&self.material_functions, Some(asset))
            .and_then(|()| body.validate())
            .map_err(|error| self.function_names_in(error.to_string()))?;
        let mut others: Vec<(String, &OpaqueMaterial)> = self
            .session
            .scene()
            .materials
            .iter()
            .map(|(id, material)| (id.clone(), material))
            .collect();
        others.extend(
            self.material_resolved
                .iter()
                .filter(|(id, _)| !self.session.scene().materials.contains_key(*id))
                .map(|(id, resolved)| (id.clone(), &resolved.material)),
        );
        let after: Arc<[u8]> = body.to_json().into_bytes().into();
        let loaded = LoadedMaterialFunction {
            digest: rot_scene::material_function_digest(&after),
            body: Arc::new(body),
        };
        let mut placed: Vec<(String, MaterialGraph)> = others
            .iter()
            .filter(|(_, material)| places(material, asset))
            .map(|(id, material)| {
                let name = material_name(id, material).to_owned();
                (
                    name,
                    material.material_graph.as_ref().unwrap().authored().clone(),
                )
            })
            .collect();
        if let Some((name, graph)) = opened {
            placed.push((name.to_owned(), graph.clone()));
        }
        input_renames_refused(asset, before, &loaded.body, &placed)?;
        self.inner_input_renames_refused(asset, before, &loaded.body)?;
        let mut materials = BTreeMap::new();
        for (id, material) in &self.session.scene().materials {
            if !places(material, asset) {
                continue;
            }
            let mut graph = material.material_graph.as_ref().unwrap().authored().clone();
            graph.refresh_function(asset, &loaded);
            let mut next = material.clone();
            next.set_material_graph(graph).map_err(|error| {
                Text::MaterialFunctionBreaks
                    .plain()
                    .replace("{material}", &format!("{:?}", material_name(id, material)))
                    .replace("{error}", &error.to_string())
            })?;
            materials.insert(id.clone(), next);
        }
        let current = self
            .material_function_files
            .get(asset)
            .ok_or_else(|| Text::MaterialFunctionNotFound.plain().to_owned())?;
        if current.bytes != *before {
            return Err(Text::MaterialFunctionChanged.plain().into());
        }
        if *after == **before {
            return Ok(loaded);
        }
        let root = project_directory(&self.path).to_path_buf();
        let (asset, path, before) = (asset.to_owned(), current.source.clone(), before.clone());
        let edit = ProjectFileEdit::MaterialFunction {
            asset: asset.clone(),
            path: path.clone(),
            before: before.clone(),
            after: after.clone(),
        };
        let revision = self.session.revision();
        self.session
            .set_materials_with_project_file(revision, materials, edit, || {
                rot_assets::publish_project_material_function(
                    &root,
                    &path,
                    &asset,
                    Some(&before),
                    Some(&after),
                )
                .map_err(|error| SceneError::Invalid(error.to_string()))
            })
            .map_err(|error| match error {
                SceneError::Invalid(message) => message,
                other => other.to_string(),
            })?;
        self.session
            .label_edit(revision, Text::MaterialFunctionEdit.plain());
        self.accept_material_function_bytes(asset, path, after);
        self.refresh();
        Ok(loaded)
    }

    /// `message` with each function file ID it quotes given as the file's
    /// name, as Assets shows it.
    pub(in crate::scene_editor) fn function_names_in(&self, mut message: String) -> String {
        for file in self.material_function_files.values() {
            let quoted = format!("{:?}", file.id);
            if message.contains(&quoted) {
                message =
                    message.replace(&quoted, &format!("{:?}", function_file_name(&file.source)));
            }
        }
        message
    }

    /// Refuse an input of `asset` that `body` renames or removes while
    /// another function file connects it, naming that file.
    fn inner_input_renames_refused(
        &self,
        asset: &str,
        before: &[u8],
        body: &MaterialFunction,
    ) -> Result<(), String> {
        let placed: Vec<(String, MaterialGraph)> = self
            .material_functions
            .iter()
            .filter(|(id, _)| id.as_str() != asset)
            .map(|(id, loaded)| {
                let name = self
                    .material_function_files
                    .get(id)
                    .map_or_else(|| id.clone(), |file| function_file_name(&file.source));
                (
                    name,
                    MaterialGraph {
                        nodes: loaded.body.nodes.clone(),
                    },
                )
            })
            .collect();
        input_renames_refused(asset, before, body, &placed)
    }

    /// After a function edit: the material form's copy places the file as
    /// written and follows the scene's revision.
    pub(super) fn follow_material_function(
        &self,
        draft: &mut Draft,
        asset: &str,
        loaded: &LoadedMaterialFunction,
    ) {
        if let Some(graph) = draft.value.material_graph.as_ref() {
            let mut graph = graph.authored().clone();
            if graph.refresh_function(asset, loaded) {
                let _ = draft.value.set_material_graph(graph);
            }
        }
        draft.revision = self.session.revision();
        draft.asset_revision = self.material_asset_revision();
    }
}

/// Refuse an input of the file as read from `before` that `body` renames
/// or removes while a material connects it, naming the material.
fn input_renames_refused(
    asset: &str,
    before: &[u8],
    body: &MaterialFunction,
    placed: &[(String, MaterialGraph)],
) -> Result<(), String> {
    let Ok(opened) = MaterialFunction::read_json(before) else {
        return Ok(());
    };
    let gone = opened
        .inputs
        .iter()
        .map(|input| &input.name)
        .filter(|name| body.input_index(name).is_none());
    for name in gone {
        for (material, graph) in placed {
            let connected = graph.nodes.iter().any(|node| {
                matches!(
                    &node.kind,
                    MaterialNodeKind::Function { function, inputs, .. }
                        if function == asset && inputs.contains_key(name)
                )
            });
            if connected {
                return Err(Text::MaterialFunctionInputInUse
                    .plain()
                    .replace("{input}", &format!("{name:?}"))
                    .replace("{material}", &format!("{material:?}")));
            }
        }
    }
    Ok(())
}
