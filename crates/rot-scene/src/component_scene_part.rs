//! Scene parts: a saved scene baked into a spawnable group so a running game
//! can add it beside the current scene with `host.load_additive`. The bake
//! reuses the runtime prefab route; nothing is loaded mid-run.
use super::{Component, ComponentScene, ObjectNode, PrefabSource, RuntimePrefab};
use crate::{BindingTarget, SceneError, Transform};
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
/// script, a Net Sync component, a UI Canvas (a canvas must be a top-level
/// object, and a part's objects sit under its root) and a Timeline (spawned
/// groups do not remap the objects its tracks name).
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
                Component::UiCanvas(_) => return Err(refuse(object, "a UI Canvas")),
                // A spawned group keeps its Timeline's object IDs as authored,
                // so its tracks would name objects that are not there.
                Component::Timeline(_) => return Err(refuse(object, "a Timeline")),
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
        id: scene.id,
        objects,
        prefabs: BTreeMap::new(),
        runtime_prefabs: BTreeMap::new(),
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
        actions: BTreeMap::new(),
        hud: Default::default(),
        gameplay_camera: None,
        gravity: None,
        shadow_distance: None,
        wind: None,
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
