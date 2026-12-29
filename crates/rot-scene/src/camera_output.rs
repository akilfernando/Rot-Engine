//! Authored camera outputs and validated ordering for named render textures.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::component_scene::{Component, ComponentInstance, ComponentScene, TransformCameraPose};
use crate::{validate_id, SceneError};

pub const MAX_RENDER_TEXTURE_DIMENSION: u32 = 4096;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RenderTextureName(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenderTextureFormat {
    #[serde(rename = "rgba8_srgb")]
    Rgba8Srgb,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum CameraOutput {
    Viewport {
        /// Normalized x, y, width and height, with y measured from the bottom.
        rect: [f32; 4],
        primary: bool,
        order: i32,
    },
    Texture {
        name: RenderTextureName,
        size: [u32; 2],
        format: RenderTextureFormat,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        excluded_objects: Vec<String>,
    },
}

impl CameraOutput {
    pub fn is_primary(output: Option<&Self>) -> bool {
        matches!(output, None | Some(Self::Viewport { primary: true, .. }))
    }

    fn validate(&self, camera: &str) -> Result<(), SceneError> {
        let invalid = |message: &str| SceneError::Invalid(format!("Camera {camera} {message}"));
        match self {
            Self::Viewport { rect, .. } => {
                let [x, y, w, h] = *rect;
                // Match the precision of the authored coordinates at the edge
                // so common decimal pairs such as 0.2 and 0.8 can fill an axis.
                let upper_edge = 1.0 + f64::from(f32::EPSILON) / 2.0;
                if !rect.iter().all(|value| (0.0..=1.0).contains(value))
                    || w <= 0.0
                    || h <= 0.0
                    || f64::from(x) + f64::from(w) > upper_edge
                    || f64::from(y) + f64::from(h) > upper_edge
                {
                    return Err(invalid(
                        "viewport must be a finite, positive rectangle inside 0..1.",
                    ));
                }
            }
            Self::Texture { name, size, .. } => {
                validate_id(&name.0).map_err(|error| {
                    invalid(&format!("render texture name {:?}: {error}", name.0))
                })?;
                if !size
                    .iter()
                    .all(|value| (1..=MAX_RENDER_TEXTURE_DIMENSION).contains(value))
                {
                    return Err(invalid(&format!(
                        "render texture {} dimensions must be 1..={MAX_RENDER_TEXTURE_DIMENSION}.",
                        name.0
                    )));
                }
            }
        }
        Ok(())
    }
}

/// An enabled independent output, with its camera resolved from the current frame.
#[derive(Clone, Debug)]
pub struct CameraOutputView {
    pub component_id: Arc<str>,
    pub output: Arc<CameraOutput>,
    pub pose: TransformCameraPose,
}

pub(crate) struct AuthoredOutput<'a> {
    pub owner: usize,
    pub component: &'a ComponentInstance,
    pub output: &'a CameraOutput,
}

/// Resolve the same ordering for validation and draw plan construction. Edges
/// account for disabled cameras, objects and renderers, which Lua can enable.
pub(crate) fn ordered_outputs<'a, V>(
    scene: &'a ComponentScene,
    indices: &HashMap<impl std::borrow::Borrow<str> + Eq + std::hash::Hash, V>,
) -> Result<Vec<AuthoredOutput<'a>>, SceneError> {
    let mut textures = BTreeMap::new();
    let mut viewports = Vec::new();
    for (owner, object) in scene.objects.iter().enumerate() {
        for component in &object.components {
            let Component::Camera {
                output: Some(output),
                ..
            } = &component.kind
            else {
                continue;
            };
            output.validate(&component.id)?;
            let entry = AuthoredOutput {
                owner,
                component,
                output,
            };
            match output {
                CameraOutput::Viewport { .. } => viewports.push(entry),
                CameraOutput::Texture {
                    name,
                    excluded_objects,
                    ..
                } => {
                    for id in excluded_objects {
                        if !indices.contains_key(id.as_str()) {
                            return Err(SceneError::Invalid(format!(
                                "Camera {} render texture {} excludes missing object {id}.",
                                component.id, name.0
                            )));
                        }
                    }
                    if let Some(other) = textures.insert(name, entry) {
                        return Err(SceneError::Invalid(format!(
                            "Duplicate render texture {} on Cameras {} and {}.",
                            name.0, other.component.id, component.id
                        )));
                    }
                }
            }
        }
    }
    let mut readers: BTreeMap<&RenderTextureName, HashSet<&str>> = BTreeMap::new();
    let mut has_readers = false;
    for (id, material) in &scene.materials {
        if let Some(name) = &material.base_color_render_texture {
            has_readers = true;
            if !textures.contains_key(name) {
                return Err(SceneError::Invalid(format!(
                    "Material {id} references missing render texture {}.",
                    name.0
                )));
            }
        }
    }
    if has_readers {
        for object in &scene.objects {
            for component in &object.components {
                if let Some((_, Some(material), _)) = component.kind.render_geometry() {
                    if let Some(name) = scene
                        .materials
                        .get(material)
                        .and_then(|mat| mat.base_color_render_texture.as_ref())
                    {
                        readers.entry(name).or_default().insert(&object.id);
                    }
                }
            }
        }
    }
    // A producer samples every named texture whose owner set is not fully
    // excluded. Keep only the exclusion sets and dependency counts, so a
    // densely connected document cannot allocate one record per edge.
    let mut pending = BTreeMap::new();
    let mut ready = BTreeSet::new();
    for (&name, entry) in &textures {
        let CameraOutput::Texture {
            excluded_objects, ..
        } = entry.output
        else {
            unreachable!("collected texture output");
        };
        let excluded: HashSet<_> = excluded_objects.iter().map(String::as_str).collect();
        if readers
            .get(name)
            .is_some_and(|owners| !owners.is_subset(&excluded))
        {
            return Err(SceneError::Invalid(format!(
                "Camera {} render texture {} samples itself. Exclude every object using this texture.",
                entry.component.id, name.0
            )));
        }
        let count = readers
            .values()
            .filter(|owners| !owners.is_subset(&excluded))
            .count();
        if count == 0 {
            ready.insert(name);
        } else {
            pending.insert(name, (excluded, count));
        }
    }
    let mut outputs = Vec::with_capacity(textures.len() + viewports.len());
    while let Some(name) = ready.pop_first() {
        outputs.push(textures.remove(name).expect("ready render texture"));
        pending.remove(name);
        if let Some(owners) = readers.get(name) {
            for (&user, (excluded, count)) in &mut pending {
                if *count != 0 && !owners.is_subset(excluded) {
                    *count -= 1;
                    if *count == 0 {
                        ready.insert(user);
                    }
                }
            }
        }
    }
    if !textures.is_empty() {
        let names = textures
            .keys()
            .map(|name| name.0.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(SceneError::Invalid(format!(
            "Render texture dependency cycle prevents rendering {names}."
        )));
    }
    viewports.sort_unstable_by_key(|entry| match entry.output {
        CameraOutput::Viewport { order, .. } => (*order, entry.component.id.as_str()),
        CameraOutput::Texture { .. } => unreachable!("collected viewport output"),
    });
    outputs.extend(viewports);
    Ok(outputs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{CameraView, Geometry, ObjectNode, RuntimePrefab};
    use crate::{cooked_scene, ComponentDrawPlan, OpaqueMaterial, Scene, Session};
    use serde_json::json;

    fn camera(output: Option<CameraOutput>) -> Component {
        Component::Camera {
            view: CameraView::transform_perspective(45.0),
            priority: 0,
            output,
            post_processing: Default::default(),
            hidden_layers: 0,
        }
    }

    fn texture(name: &str, excluded: &[&str]) -> CameraOutput {
        CameraOutput::Texture {
            name: RenderTextureName(name.into()),
            size: [256, 128],
            format: RenderTextureFormat::Rgba8Srgb,
            excluded_objects: excluded.iter().map(|id| (*id).into()).collect(),
        }
    }

    fn object(id: &str, enabled: bool, kind: Component) -> ObjectNode {
        ObjectNode {
            id: id.into(),
            name: id.into(),
            enabled,
            parent: None,
            transform: Default::default(),
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            components: vec![ComponentInstance {
                id: format!("{id}-component"),
                enabled: true,
                kind,
            }],
        }
    }

    fn target_scene() -> ComponentScene {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("outputs")).unwrap()).unwrap();
        scene.objects.push(object(
            "left",
            true,
            camera(Some(CameraOutput::Viewport {
                rect: [0.0, 0.0, 0.5, 1.0],
                primary: true,
                order: -1,
            })),
        ));
        scene.objects.push(object(
            "right",
            true,
            camera(Some(CameraOutput::Viewport {
                rect: [0.5, 0.0, 0.5, 1.0],
                primary: false,
                order: 1,
            })),
        ));
        scene.objects.push(object(
            "first-camera",
            true,
            camera(Some(texture("z-first", &["screen-a", "screen-b"]))),
        ));
        scene.objects.push(object(
            "second-camera",
            true,
            camera(Some(texture("a-second", &["screen-b"]))),
        ));
        for (id, target, enabled) in [
            ("screen-a", "z-first", true),
            ("screen-b", "a-second", false),
        ] {
            scene.materials.insert(
                id.into(),
                OpaqueMaterial {
                    base_color_render_texture: Some(RenderTextureName(target.into())),
                    ..Default::default()
                },
            );
            scene.objects.push(object(
                id,
                enabled,
                Component::MeshRenderer {
                    geometry: Geometry::Cube,
                    material: Some(id.into()),
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    tint: [1.0; 4],
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            ));
        }
        scene
    }

    #[test]
    fn legacy_camera_and_material_omit_new_fields() {
        let old = json!({"type":"camera", "view":{"type":"transform_perspective","vertical_fov_degrees":45.0}});
        let camera: Component = serde_json::from_value(old.clone()).unwrap();
        assert!(matches!(camera, Component::Camera { output: None, .. }));
        assert_eq!(serde_json::to_value(camera).unwrap(), old);
        let old_material = json!({"tint":[1.0,1.0,1.0],"filter":"linear","address":"repeat"});
        let material: OpaqueMaterial = serde_json::from_value(old_material.clone()).unwrap();
        assert_eq!(serde_json::to_value(&material).unwrap(), old_material);
    }

    #[test]
    fn textures_are_ordered_before_viewports_and_survive_cooking() {
        let scene = target_scene();
        let identity = cooked_scene::Identity {
            source: [1; 32],
            settings: [2; 32],
            dependencies: [3; 32],
        };
        let decoded =
            cooked_scene::decode(&cooked_scene::encode(&scene, identity).unwrap()).unwrap();
        assert_eq!(*decoded, scene);
        let frame =
            ComponentDrawPlan::build_initial_frame(&decoded, 1, &Default::default()).unwrap();
        assert_eq!(
            frame.active_camera().unwrap().component_id,
            "left-component"
        );
        assert_eq!(frame.primary_viewport(), Some(([0.0, 0.0, 0.5, 1.0], -1)));
        assert_eq!(
            frame
                .camera_outputs()
                .iter()
                .map(|view| view.component_id.as_ref())
                .collect::<Vec<_>>(),
            [
                "first-camera-component",
                "second-camera-component",
                "right-component"
            ]
        );
        assert!(matches!(
            &*frame.camera_outputs()[0].output,
            CameraOutput::Texture { excluded_objects, .. } if excluded_objects == &["screen-a", "screen-b"]
        ));
    }

    #[test]
    fn runtime_prefab_instances_scope_texture_names_and_exclusions() {
        let mut source = target_scene();
        source.objects.truncate(5);
        source.objects[2].components[0].kind = camera(Some(texture("z-first", &["screen-a"])));
        source.objects.remove(3);
        source.materials.remove("screen-b");
        for object in &mut source.objects[1..] {
            object.parent = Some("left".into());
        }
        let prefab = RuntimePrefab::new("monitor", source.clone()).unwrap();
        source.objects.clear();
        source.materials.clear();
        let mut names = BTreeSet::new();
        for root in ["placed-a", "placed-b"] {
            let placed = prefab
                .instantiate("monitor", root, Default::default(), None)
                .unwrap();
            let owner = placed
                .objects
                .iter()
                .find(|object| object.name == "screen-a")
                .unwrap();
            let output = placed
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .find_map(|component| match &component.kind {
                    Component::Camera {
                        output:
                            Some(CameraOutput::Texture {
                                name,
                                excluded_objects,
                                ..
                            }),
                        ..
                    } => Some((name, excluded_objects)),
                    _ => None,
                })
                .unwrap();
            assert_eq!(output.1, std::slice::from_ref(&owner.id));
            assert!(names.insert(output.0.clone()));
            let material = placed.materials.values().next().unwrap();
            assert_eq!(&material.base_color_render_texture, &Some(output.0.clone()));
            // Each prefab producer must also exclude the other instance's screen
            // if both producers see each other. Check the materialization in
            // isolation before authoring those cross-instance exclusions.
            source.objects = placed.objects;
            source.materials = placed.materials;
            source.validate().unwrap();
        }
    }

    #[test]
    fn invalid_target_references_and_feedback_are_reported() {
        let valid = target_scene();
        let invalid = |scene: &ComponentScene, expected: &str| {
            let message = scene.validate().unwrap_err().to_string();
            assert!(message.contains(expected), "{message}");
        };
        let mut scene = valid.clone();
        scene
            .materials
            .get_mut("screen-a")
            .unwrap()
            .base_color_render_texture = Some(RenderTextureName("missing".into()));
        invalid(
            &scene,
            "Material screen-a references missing render texture missing",
        );

        let mut scene = valid.clone();
        scene
            .materials
            .get_mut("screen-a")
            .unwrap()
            .base_color_texture = Some("asset".into());
        invalid(&scene, "Base Color must use either");

        let edit = |scene: &mut ComponentScene, index: usize, target: CameraOutput| {
            scene.objects[index].components[0].kind = camera(Some(target));
        };
        let mut scene = valid.clone();
        edit(&mut scene, 2, texture("a-second", &[]));
        invalid(&scene, "Duplicate render texture a-second");
        let mut scene = valid.clone();
        edit(&mut scene, 2, texture("z-first", &["missing"]));
        invalid(&scene, "excludes missing object missing");

        let mut scene = valid.clone();
        scene.objects[4].parent = Some("left".into());
        edit(&mut scene, 2, texture("z-first", &["left", "screen-b"]));
        invalid(&scene, "z-first samples itself");

        let mut scene = valid.clone();
        edit(&mut scene, 2, texture("z-first", &["screen-a"]));
        invalid(
            &scene,
            "dependency cycle prevents rendering a-second, z-first",
        );

        let mut scene = valid.clone();
        let mut oversized = texture("z-first", &["screen-a", "screen-b"]);
        if let CameraOutput::Texture { size, .. } = &mut oversized {
            *size = [MAX_RENDER_TEXTURE_DIMENSION + 1, 256];
        }
        edit(&mut scene, 2, oversized);
        invalid(&scene, "dimensions must be 1..=4096");

        let mut scene = valid.clone();
        edit(
            &mut scene,
            1,
            CameraOutput::Viewport {
                rect: [0.6, 0.0, 0.5, 1.0],
                primary: false,
                order: 1,
            },
        );
        invalid(
            &scene,
            "viewport must be a finite, positive rectangle inside 0..1",
        );
        assert!(serde_json::from_value::<CameraOutput>(
            json!({"type":"texture","name":"bad","size":[64,64],"format":"rgba16_float"})
        )
        .is_err());

        let mut scene = valid;
        scene.gameplay_camera = Some("right-component".into());
        invalid(&scene, "auxiliary output and cannot be the gameplay Camera");
    }
}
