//! Scene parts: a saved scene baked into a spawnable group so a running game
//! can add it beside the current scene with `host.load_additive`. The bake
//! reuses the runtime prefab route; nothing is loaded mid-run.
use super::{Component, ComponentScene, ObjectNode, PrefabSource, RuntimePrefab};
use crate::{BindingTarget, PropertyValue, SceneError, Transform};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[cfg(test)]
#[path = "component_scene_part_tests.rs"]
mod tests;

/// The `runtime_prefabs` key a scene part is baked under, beside prefab
/// asset IDs. The prefix and the hash of the file name keep the two apart.
pub fn scene_part_key(file: &str) -> String {
    let hash = Sha256::digest(file.as_bytes());
    format!("scene-part-{:x}", hash)[..43].to_owned()
}

/// The name of a part's root: the file name without `.scene.json`.
pub fn scene_part_name(file: &str) -> &str {
    file.strip_suffix(".scene.json")
        .or_else(|| file.strip_suffix(".json"))
        .filter(|stem| !stem.is_empty())
        .unwrap_or(file)
}

/// Turn the saved scene `file` into a group: its top-level objects go under
/// one new root named after the file, its scene-wide fields are left to the
/// running scene and its editing links are dropped. Script files are baked
/// afterwards by the caller, then [`RuntimePrefab::new`] accepts it.
///
/// Refuses, naming the object, what a part cannot hold: an Application-target
/// script and a Net Sync component. A UI Canvas may sit under the part's
/// root, and each loaded copy's Timeline names that copy's own objects and
/// components.
pub fn scene_part_document(
    file: &str,
    scene: ComponentScene,
) -> Result<ComponentScene, SceneError> {
    let name = scene_part_name(file);
    let refuse = |object: &ObjectNode, what: &str| {
        SceneError::Invalid(format!(
            "Scene {file}: {} has {what}, which a scene loaded additively cannot hold.",
            object.name
        ))
    };
    for object in &scene.objects {
        for component in &object.components {
            match &component.kind {
                Component::Script { binding, .. }
                    if binding.target == BindingTarget::Application =>
                {
                    return Err(refuse(object, "an Application script"));
                }
                Component::NetSync(_) => return Err(refuse(object, "a Net Sync component")),
                _ => {}
            }
        }
    }
    let ids: HashSet<_> = scene
        .objects
        .iter()
        .map(|object| object.id.as_str())
        .chain(
            scene
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .map(|component| component.id.as_str()),
        )
        .collect();
    let mut root = String::from("scene-part-root");
    let mut suffix = 0;
    while ids.contains(root.as_str()) {
        suffix += 1;
        root = format!("scene-part-root-{suffix}");
    }
    let mut objects = Vec::with_capacity(scene.objects.len() + 1);
    objects.push(ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: root.clone(),
        name: name.to_owned(),
        enabled: true,
        parent: None,
        transform: Transform::default(),
        components: Vec::new(),
    });
    objects.extend(scene.objects.into_iter().map(|mut object| {
        if object.parent.is_none() {
            object.parent = Some(root.clone());
        }
        object
    }));
    let document = ComponentScene {
        folders: Default::default(),
        id: scene.id,
        objects,
        prefabs: BTreeMap::new(),
        runtime_prefabs: BTreeMap::new(),
        open_parts: Vec::new(),
        materials: scene.materials,
        display: Default::default(),
        background: None,
        sky: None,
        sky_image: None,
        fog: None,
        post_process: None,
        screen_color: None,
        ambient: None,
        sources: scene.sources,
        script_files: scene.script_files,
        script_modules: BTreeMap::new(),
        animation_clips: scene.animation_clips,
        timeline_sequences: scene.timeline_sequences,
        physics_materials: scene.physics_materials,
        actions: BTreeMap::new(),
        hud: Default::default(),
        gameplay_camera: None,
        gravity: None,
        shadow_distance: None,
        wind: None,
        baked_lighting: None,
        lightmap_texels_per_metre: None,
    };
    PrefabSource::validate_document(&document)
        .map_err(|error| SceneError::Invalid(format!("Scene {file}: {error}")))?;
    Ok(document)
}

/// Bake a part whose scripts need no files, or whose files are already in
/// `scene.script_files`.
pub fn scene_part(file: &str, scene: ComponentScene) -> Result<RuntimePrefab, SceneError> {
    RuntimePrefab::new(&scene_part_key(file), scene_part_document(file, scene)?)
}

/// The scene files that only World Parts bring into `scene`. One that a
/// script may add too can come at any time, so it is not among them.
pub fn part_only_files(scene: &ComponentScene) -> BTreeSet<String> {
    let documents =
        std::iter::once(scene).chain(scene.runtime_prefabs.values().map(|prefab| prefab.scene()));
    let (mut parts, mut added) = (BTreeSet::new(), BTreeSet::new());
    for component in documents
        .flat_map(|scene| &scene.objects)
        .flat_map(|object| &object.components)
    {
        match &component.kind {
            Component::WorldPart(part) => parts.extend(part.scene.clone()),
            Component::Script { binding, .. } => {
                for value in binding.properties.values() {
                    match value {
                        PropertyValue::SceneRef(file) => added.extend(file.clone()),
                        PropertyValue::SceneList(files) => {
                            added.extend(files.iter().flatten().cloned());
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    parts.retain(|file| !added.contains(file));
    parts
}

/// Refuse a chain of scene references that returns to a scene already in
/// it. `top` is the scene being baked (its ID and the files it refers to);
/// `parts` maps each referenced file to its scene ID and the files it refers
/// to in turn.
pub fn check_scene_part_chains(
    top: (&str, &BTreeSet<String>),
    parts: &BTreeMap<String, (String, BTreeSet<String>)>,
) -> Result<(), SceneError> {
    fn visit(
        file: &str,
        top: &str,
        parts: &BTreeMap<String, (String, BTreeSet<String>)>,
        stack: &mut Vec<String>,
        done: &mut BTreeSet<String>,
    ) -> Result<(), SceneError> {
        let chain = |stack: &[String], last: &str| {
            stack
                .iter()
                .map(String::as_str)
                .chain([last])
                .collect::<Vec<_>>()
                .join(" → ")
        };
        if let Some(start) = stack.iter().position(|outer| outer == file) {
            return Err(SceneError::Invalid(format!(
                "A scene cannot load itself additively: {}.",
                chain(&stack[start..], file)
            )));
        }
        let Some((id, links)) = parts.get(file) else {
            return Ok(());
        };
        if id == top {
            return Err(SceneError::Invalid(format!(
                "A scene cannot load itself additively: {}.",
                chain(stack, file)
            )));
        }
        if done.contains(file) {
            return Ok(());
        }
        stack.push(file.to_owned());
        for link in links {
            visit(link, top, parts, stack, done)?;
        }
        stack.pop();
        done.insert(file.to_owned());
        Ok(())
    }
    let (id, links) = top;
    let mut done = BTreeSet::new();
    for link in links {
        let mut stack = vec![id.to_owned()];
        visit(link, id, parts, &mut stack, &mut done)?;
    }
    Ok(())
}
