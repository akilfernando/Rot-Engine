//! Culling Layers: a Camera can leave out objects on chosen Layers, such as
//! a minimap camera that skips the player's weapon. The camera stores the
//! layers it hides, so a layer made later shows in every view by default.
//! Lights, UI, debug shapes and the Scene view are never culled. A Light's
//! Affects Layers reads the same object layers.
use crate::component_scene::{Component, ComponentScene};
use crate::physics_settings::{LayerAssignment, PhysicsSettings, DEFAULT_LAYER, LAYER_COUNT};
use crate::AFFECTS_ALL_LAYERS;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// One camera that hides at least one layer, for a view to look up by ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraCulling {
    pub camera: String,
    /// Bit `n` hides layer `n`.
    pub hidden: u32,
}

/// Every Camera that hides a layer, sorted by component ID; none in a scene
/// whose cameras draw every layer.
pub fn camera_culling(scene: &ComponentScene) -> Option<Arc<[CameraCulling]>> {
    let mut culling: Vec<_> = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            Component::Camera { hidden_layers, .. } if *hidden_layers != 0 => Some(CameraCulling {
                camera: component.id.clone(),
                hidden: *hidden_layers,
            }),
            _ => None,
        })
        .collect();
    culling.sort_by(|a, b| a.camera.cmp(&b.camera));
    (!culling.is_empty()).then(|| culling.into())
}

/// The layers the camera hides in a sorted list from [`camera_culling`];
/// 0 when it draws every layer or no camera is named.
pub fn hidden_of(culling: &[CameraCulling], camera: Option<&str>) -> u32 {
    let Some(camera) = camera else {
        return 0;
    };
    culling
        .binary_search_by(|entry| entry.camera.as_str().cmp(camera))
        .map_or(0, |index| culling[index].hidden)
}

/// Every object's effective layer, from its own assignment or a running
/// game's `object:set_layer`, as physics resolves it. Objects on Default
/// are not stored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObjectLayers {
    layers: HashMap<String, u8>,
    /// Bit `n` is set while layer `n` has a name. A deleted layer's bit
    /// hides nothing, so deleting a layer shows its objects everywhere.
    named: u32,
}

impl ObjectLayers {
    /// Resolve every object in `scene` against the project's layers, with
    /// run-time assignments by object ID taking the place of authored ones.
    pub fn resolve(
        scene: &ComponentScene,
        settings: &PhysicsSettings,
        overrides: Option<&BTreeMap<String, LayerAssignment>>,
    ) -> Self {
        let layers = scene
            .objects
            .iter()
            .filter_map(|object| {
                let assignment = overrides
                    .and_then(|layers| layers.get(&object.id))
                    .copied()
                    .unwrap_or_else(|| object.layer_assignment());
                let layer = settings.effective_layer(assignment);
                (layer != DEFAULT_LAYER).then(|| (object.id.clone(), layer))
            })
            .collect();
        Self {
            layers,
            named: named_layers(settings),
        }
    }

    /// The object's layer; Default for an unknown ID.
    pub fn layer_of(&self, object: &str) -> u8 {
        self.layers.get(object).copied().unwrap_or(DEFAULT_LAYER)
    }

    /// Whether a camera hiding `hidden` leaves this object out.
    pub fn hides(&self, hidden: u32, object: &str) -> bool {
        hidden & self.named & (1 << self.layer_of(object)) != 0
    }
}

/// Layers resolved without project settings: every object is on Default,
/// the only layer that always exists.
pub fn hides_without_layers(hidden: u32) -> bool {
    hidden & (1 << DEFAULT_LAYER) != 0
}

fn named_layers(settings: &PhysicsSettings) -> u32 {
    (0..LAYER_COUNT as u8)
        .filter(|&layer| settings.name(layer).is_some())
        .fold(0, |mask, layer| mask | 1 << layer)
}

/// Whether a camera hides a layer or a light leaves one out, so frames of
/// `scene` need objects' layers.
pub fn needs_layers(scene: &ComponentScene) -> bool {
    scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .any(|component| match component.kind {
            Component::Camera { hidden_layers, .. } => hidden_layers != 0,
            Component::Light { affects_layers, .. } => affects_layers != AFFECTS_ALL_LAYERS,
            _ => false,
        })
}

/// Object layers for a frame of `scene`, when one of its cameras hides a
/// layer or one of its lights leaves one out; none otherwise, so a scene
/// without either pays nothing.
pub fn object_layers(
    scene: &ComponentScene,
    settings: &PhysicsSettings,
    overrides: Option<&BTreeMap<String, LayerAssignment>>,
) -> Option<Arc<ObjectLayers>> {
    needs_layers(scene).then(|| Arc::new(ObjectLayers::resolve(scene, settings, overrides)))
}

/// A camera's hidden layers with `layer` cleared, for when the layer is
/// deleted; None when the camera did not hide it.
pub fn without_layer(hidden: u32, layer: u8) -> Option<u32> {
    let bit = 1u32.checked_shl(u32::from(layer))?;
    (hidden & bit != 0).then_some(hidden & !bit)
}

/// A light's Affects Layers with `layer` lit again, for when the layer is
/// deleted; None when the light did not leave it out.
pub fn with_layer(affects: u32, layer: u8) -> Option<u32> {
    let bit = 1u32.checked_shl(u32::from(layer))?;
    (affects & bit == 0).then_some(affects | bit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{
        CameraView, ComponentInstance, ObjectNode, OrthographicClip, TransformLens,
        TransformOrthographic,
    };
    use crate::Transform;

    fn object(id: &str, layer: u8, components: Vec<ComponentInstance>) -> ObjectNode {
        ObjectNode {
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            tags: Vec::new(),
            layer,
            layer_generation: 0,
            components,
        }
    }

    fn camera(id: &str, hidden_layers: u32) -> ComponentInstance {
        ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::Camera {
                view: CameraView::Transform(TransformLens::Orthographic(
                    TransformOrthographic::new(
                        2.0,
                        None,
                        OrthographicClip {
                            near: 0.1,
                            far: 100.0,
                        },
                    ),
                )),
                priority: 0,
                output: None,
                post_processing: Default::default(),
                hidden_layers,
            },
        }
    }

    fn scene(objects: Vec<ObjectNode>) -> ComponentScene {
        let mut scene = ComponentScene::from_legacy(
            &crate::Session::new(crate::Scene::empty("culling")).unwrap(),
        )
        .unwrap();
        scene.objects = objects;
        scene
    }

    fn settings() -> PhysicsSettings {
        let mut settings = PhysicsSettings::default();
        settings.set_layer_name(3, Some("Weapon".into())).unwrap();
        settings
    }

    #[test]
    fn cameras_that_hide_a_layer_are_listed_by_id() {
        let scene = scene(vec![
            object("b", 0, vec![camera("minimap", 1 << 3)]),
            object("a", 0, vec![camera("main", 0), camera("alpha", 1)]),
        ]);
        let culling = camera_culling(&scene).unwrap();
        let ids: Vec<_> = culling.iter().map(|c| c.camera.as_str()).collect();
        assert_eq!(ids, ["alpha", "minimap"]);
        assert_eq!(hidden_of(&culling, Some("minimap")), 1 << 3);
        assert_eq!(hidden_of(&culling, Some("main")), 0);
        assert_eq!(hidden_of(&culling, None), 0);
        let open = self::scene(vec![object("a", 0, vec![camera("main", 0)])]);
        assert!(camera_culling(&open).is_none());
        assert!(object_layers(&open, &settings(), None).is_none());
    }

    #[test]
    fn objects_resolve_to_named_layers_and_run_time_assignments_win() {
        let settings = settings();
        let scene = scene(vec![
            object("camera", 0, vec![camera("minimap", 1 << 3)]),
            object("sword", 3, Vec::new()),
            object("shield", 0, Vec::new()),
            // Layer 5 has no name: the object counts as Default.
            object("stray", 5, Vec::new()),
        ]);
        let layers = object_layers(&scene, &settings, None).unwrap();
        assert_eq!(layers.layer_of("sword"), 3);
        assert_eq!(layers.layer_of("shield"), 0);
        assert_eq!(layers.layer_of("stray"), 0);
        assert!(layers.hides(1 << 3, "sword"));
        assert!(!layers.hides(1 << 3, "shield"));
        let overrides = BTreeMap::from([
            (
                "shield".to_owned(),
                LayerAssignment {
                    layer: 3,
                    layer_generation: 0,
                },
            ),
            (
                "sword".to_owned(),
                LayerAssignment {
                    layer: 0,
                    layer_generation: 0,
                },
            ),
        ]);
        let moved = ObjectLayers::resolve(&scene, &settings, Some(&overrides));
        assert!(moved.hides(1 << 3, "shield"));
        assert!(!moved.hides(1 << 3, "sword"));
    }

    #[test]
    fn a_deleted_layer_hides_nothing_and_its_bit_clears() {
        let mut settings = settings();
        let scene = scene(vec![object("sword", 3, Vec::new())]);
        assert!(ObjectLayers::resolve(&scene, &settings, None).hides(1 << 3, "sword"));
        settings.set_layer_name(3, None).unwrap();
        let layers = ObjectLayers::resolve(&scene, &settings, None);
        assert_eq!(layers.layer_of("sword"), 0);
        assert!(!layers.hides(1 << 3, "sword"));
        assert_eq!(without_layer(0b1010, 3), Some(0b0010));
        assert_eq!(without_layer(0b0010, 3), None);
        // Default always exists, so hiding it hides an unassigned object.
        assert!(layers.hides(1, "sword"));
        assert!(hides_without_layers(1));
        assert!(!hides_without_layers(1 << 3));
    }

    fn light(id: &str, affects_layers: u32) -> ComponentInstance {
        let light = crate::Light::point(None);
        ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::Light {
                color: light.color,
                intensity: light.intensity,
                kind: light.kind,
                affects_layers,
                cookie: None,
                light_shafts: false,
            },
        }
    }

    #[test]
    fn a_light_that_leaves_a_layer_out_asks_for_object_layers() {
        let lit = |affects| {
            scene(vec![
                object("lamp", 0, vec![light("bulb", affects)]),
                object("sword", 3, Vec::new()),
            ])
        };
        assert!(object_layers(&lit(AFFECTS_ALL_LAYERS), &settings(), None).is_none());
        let layers = object_layers(&lit(!(1 << 3)), &settings(), None).unwrap();
        assert_eq!((layers.layer_of("sword"), layers.layer_of("lamp")), (3, 0));
        assert_eq!(with_layer(!(1 << 3), 3), Some(AFFECTS_ALL_LAYERS));
        assert_eq!(with_layer(!(1 << 3), 4), None);
    }

    #[test]
    fn affects_layers_is_saved_only_when_a_layer_is_left_out() {
        let text = |affects| serde_json::to_string(&light("bulb", affects)).unwrap();
        let every = text(AFFECTS_ALL_LAYERS);
        assert!(!every.contains("affects_layers"), "{every}");
        let some = text(!(1 << 3));
        assert!(some.contains("\"affects_layers\":4294967287"), "{some}");
        for text in [&every, &some] {
            let read: ComponentInstance = serde_json::from_str(text).unwrap();
            assert_eq!(&serde_json::to_string(&read).unwrap(), text);
        }
        for bad in ["-1", "4294967296", "1.5", "[0]", "null"] {
            let text = some.replace("4294967287", bad);
            assert!(
                serde_json::from_str::<ComponentInstance>(&text).is_err(),
                "{bad}"
            );
        }
        // The classic scene's lights save the same way.
        let plain = serde_json::to_string(&crate::Light::point(None)).unwrap();
        assert!(!plain.contains("affects_layers"), "{plain}");
    }
}
