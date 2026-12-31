//! Adding and removing components while a game runs: which kinds a script
//! may change, what an added one starts with, and the scene's own checks on
//! one edited object without reading the rest of the scene.
use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde_json::{json, Value};

use crate::component_scene::{Component, ComponentInstance, ComponentScene, Geometry, ObjectNode};
use crate::SceneError;

/// The kinds a script can add and remove in Play, by scene file name.
pub const RUNTIME_COMPONENTS: &[&str] = &[
    "audio_source",
    "collider",
    "decal",
    "force_volume",
    "lens_flare",
    "light",
    "light_2d",
    "line_renderer",
    "look_at",
    "mesh_renderer",
    "nav_obstacle",
    "particle_system",
    "rigid_body",
    "sprite_renderer",
    "trail_renderer",
];

/// The fields an added component starts with where the scene file has no
/// default of its own: what the editor's Add Component gives.
pub fn starting_fields(kind: &str) -> serde_json::Map<String, Value> {
    let fields = match kind {
        "light" => json!({
            "color": [1, 1, 1],
            "intensity": 1,
            "kind": {"type": "point", "range": 5},
        }),
        "mesh_renderer" => json!({"geometry": {"type": "cube"}, "tint": [1, 1, 1, 1]}),
        "collider" => json!({
            "role": "blocker",
            "offset": [0, 0, 0],
            "shape": {"type": "box", "half_extents": [0.5, 0.5, 0.5]},
        }),
        _ => return serde_json::Map::new(),
    };
    match fields {
        Value::Object(fields) => fields,
        _ => unreachable!("each entry above is an object"),
    }
}

/// An object as the checks read it: its parent, and the components it has
/// once the changes made so far apply.
pub struct EditedObject<'a> {
    pub id: &'a str,
    pub parent: Option<&'a str>,
    pub components: Vec<&'a ComponentInstance>,
}

/// Which of an object's components a small check scene keeps.
#[derive(Clone, Copy, PartialEq)]
enum Keep {
    /// The edited object: all that a rule about its components reads.
    Edited,
    /// A parent: its Vehicle, which forbids colliders under its wheels.
    Above,
    /// An object another names: its sub emitters, for rings of them.
    Named,
}

impl Keep {
    fn keeps(self, component: &Component) -> bool {
        match component {
            Component::Vehicle(_) | Component::RigidBody { .. } => {
                matches!(self, Self::Edited | Self::Above)
            }
            Component::ParticleSystem(_) => true,
            Component::AudioSource(_)
            | Component::SpriteRenderer(_)
            | Component::Tilemap(_)
            | Component::Water(_)
            | Component::Decal(_)
            | Component::LensFlare(_)
            | Component::Light2d(_)
            | Component::LineRenderer(_)
            | Component::TrailRenderer(_)
            | Component::NavAgent(_)
            | Component::NavObstacle(_)
            | Component::NetSync(_)
            | Component::LookAt(_)
            | Component::ForceVolume(_)
            | Component::WindZone(_)
            | Component::Breakable(_)
            | Component::TargetGroup(_)
            | Component::WorldPart(_)
            | Component::MeshRenderer { .. }
            | Component::Light { .. }
            | Component::Collider { .. }
            | Component::CharacterController { .. } => self == Self::Edited,
            // No rule joins these to a kind a script can add, and most name
            // other objects or files the check scene does not hold.
            Component::AudioListener
            | Component::KeepAcrossScenes
            | Component::ReflectionProbe(_)
            | Component::LightProbe(_)
            | Component::LightProbeVolume(_)
            | Component::UiCanvas(_)
            | Component::UiRect(_)
            | Component::UiText(_)
            | Component::UiImage(_)
            | Component::UiButton(_)
            | Component::UiSlider(_)
            | Component::UiInputField(_)
            | Component::UiToggle(_)
            | Component::UiLayout(_)
            | Component::UiDropdown(_)
            | Component::UiOnScreenControl(_)
            | Component::NavLink(_)
            | Component::NavArea(_)
            | Component::AiController(_)
            | Component::BehaviorTree(_)
            | Component::Timeline(_)
            | Component::Foliage(_)
            | Component::TwoBoneIk(_)
            | Component::AudioReverbZone(_)
            | Component::PostProcessVolume(_)
            | Component::CameraArea(_)
            | Component::AnimationPlayer(_)
            | Component::Path(_)
            | Component::PathMesh(_)
            | Component::Camera { .. }
            | Component::Animator { .. }
            | Component::Script { .. }
            | Component::Joint { .. }
            | Component::Skin { .. } => false,
        }
    }
}

/// Check one edited object by the rules a scene file is held to, with the
/// same messages. `find` returns any object with its components as edited;
/// only the parents and the objects the edited one names are read, so the
/// cost does not grow with the scene. Whether a named material exists is
/// left to the caller.
pub fn validate_edited_object<'a>(
    id: &str,
    find: &dyn Fn(&str) -> Option<EditedObject<'a>>,
) -> Result<(), SceneError> {
    let mut held = HashSet::new();
    let mut nodes = Vec::new();
    let mut wanted = vec![(id.to_owned(), Keep::Edited)];
    let mut next = 0;
    while let Some((id, keep)) = wanted.get(next).cloned() {
        next += 1;
        if held.contains(&id) {
            continue;
        }
        let Some(object) = find(&id) else {
            // A rule names the missing object.
            continue;
        };
        held.insert(id.clone());
        let parent = object.parent.filter(|_| keep != Keep::Named);
        if let Some(parent) = parent {
            wanted.insert(next, (parent.to_owned(), Keep::Above));
        }
        let components: Vec<ComponentInstance> = object
            .components
            .iter()
            .filter(|component| keep.keeps(&component.kind))
            .map(|component| without_material(component))
            .collect();
        for component in &components {
            match &component.kind {
                Component::ParticleSystem(system) => wanted.extend(
                    system
                        .sub_emitters
                        .iter()
                        .map(|sub| (sub.target.clone(), Keep::Named)),
                ),
                Component::LookAt(look) => {
                    wanted.extend(look.target.iter().map(|id| (id.clone(), Keep::Named)));
                }
                _ => {}
            }
        }
        let node = ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            name: id.clone(),
            id,
            enabled: true,
            parent: parent.map(str::to_owned),
            transform: Default::default(),
            components,
        };
        // Parents first, as a scene lists them, so that of two broken rules
        // the same one is named.
        if keep == Keep::Above {
            nodes.insert(0, node);
        } else {
            nodes.push(node);
        }
    }
    for component in nodes.iter_mut().flat_map(|node| &mut node.components) {
        if let Component::Vehicle(vehicle) = &mut component.kind {
            for wheel in &mut vehicle.wheels {
                if wheel.object.as_ref().is_some_and(|id| !held.contains(id)) {
                    wheel.object = None;
                }
            }
        }
    }
    check_scene(nodes).validate().map(drop)
}

fn without_material(component: &ComponentInstance) -> ComponentInstance {
    let mut component = component.clone();
    if let Some(material) = component.kind.render_material_mut() {
        *material = None;
    }
    component
}

fn check_scene(objects: Vec<ObjectNode>) -> ComponentScene {
    ComponentScene {
        folders: Default::default(),
        id: "edited".into(),
        objects,
        prefabs: BTreeMap::new(),
        runtime_prefabs: BTreeMap::new(),
        open_parts: Vec::new(),
        materials: BTreeMap::new(),
        display: Default::default(),
        background: None,
        sky: None,
        sky_image: None,
        fog: None,
        post_process: None,
        screen_color: None,
        ambient: None,
        sources: BTreeMap::new(),
        script_files: BTreeMap::new(),
        script_modules: BTreeMap::new(),
        animation_clips: BTreeMap::new(),
        timeline_sequences: BTreeMap::new(),
        physics_materials: BTreeMap::new(),
        actions: BTreeMap::new(),
        hud: Default::default(),
        gameplay_camera: None,
        gravity: None,
        shadow_distance: None,
        wind: None,
        baked_lighting: None,
        lightmap_texels_per_metre: None,
    }
}

/// The meshes, pictures and sounds a scene and the prefabs it can spawn
/// already draw and play. Play and a built game hold these; an added
/// component can name no others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CarriedAssets {
    pub meshes: BTreeSet<String>,
    /// Textures drawn as pictures by sprites, particles, decals, tilemaps,
    /// Game UI images and light cookies.
    pub pictures: BTreeSet<String>,
    /// Textures decals read as Normal Maps.
    pub normal_maps: BTreeSet<String>,
    /// Materials drawn or named by a script property, whose textures are
    /// loaded. The scene may hold others that nothing uses.
    pub materials: BTreeSet<String>,
    pub sounds: BTreeSet<String>,
}

impl CarriedAssets {
    pub fn of(scene: &ComponentScene) -> Self {
        let mut carried = Self::of_objects(scene);
        for prefab in scene.runtime_prefabs.values() {
            carried.extend(&Self::of(prefab.scene()));
        }
        carried
    }

    /// The same of the scene's own objects, without the prefabs and scenes
    /// that wait to be placed in it.
    pub fn of_objects(scene: &ComponentScene) -> Self {
        let references = crate::material_script::object_script_asset_references;
        let mut carried = Self {
            sounds: scene.object_sound_references().assets,
            materials: scene.objects.iter().flat_map(references).cloned().collect(),
            ..Self::default()
        };
        for component in scene.objects.iter().flat_map(|object| &object.components) {
            if let Some((geometry, material, _)) = component.kind.render_geometry() {
                if let Geometry::Imported { asset } = geometry {
                    carried.meshes.insert(asset.clone());
                }
                carried.materials.extend(material.clone());
            }
            if let Component::Light {
                cookie: Some(cookie),
                ..
            } = &component.kind
            {
                carried.pictures.insert(cookie.texture.clone());
            }
            if let Component::SpriteRenderer(sprite) = &component.kind {
                carried.meshes.extend(sprite.rig.clone());
            }
            if let Component::LensFlare(flare) = &component.kind {
                carried.pictures.extend(flare.textures().cloned());
            }
            let picture = match &component.kind {
                Component::UiImage(image) => &image.texture,
                Component::ParticleSystem(system) => &system.texture,
                Component::LineRenderer(line) => &line.texture,
                Component::TrailRenderer(trail) => &trail.texture,
                Component::SpriteRenderer(sprite) => &sprite.texture,
                Component::Tilemap(tilemap) => &tilemap.texture,
                Component::Decal(decal) => {
                    carried.normal_maps.extend(decal.normal_texture.clone());
                    &decal.texture
                }
                _ => continue,
            };
            carried.pictures.extend(picture.clone());
        }
        carried
    }

    /// Take in what another holds.
    pub fn extend(&mut self, other: &Self) {
        let Self {
            meshes,
            pictures,
            normal_maps,
            materials,
            sounds,
        } = other;
        self.meshes.extend(meshes.iter().cloned());
        self.pictures.extend(pictures.iter().cloned());
        self.normal_maps.extend(normal_maps.iter().cloned());
        self.materials.extend(materials.iter().cloned());
        self.sounds.extend(sounds.iter().cloned());
    }

    /// Why `component` cannot be drawn or heard, if it names an asset the
    /// game does not hold. A material or Physics Material is the caller's
    /// to check.
    pub fn missing(&self, component: &Component) -> Option<String> {
        let picture = |id: &Option<String>| {
            id.as_ref()
                .filter(|id| !self.pictures.contains(*id))
                .map(|id| {
                    format!(
                        "texture \"{id}\" is not loaded: no sprite, particle, decal, tilemap, \
                         light, lens flare, line, trail or UI image in this scene or its prefabs shows it"
                    )
                })
        };
        let mesh = component
            .render_geometry()
            .and_then(|(geometry, _, lod_levels)| {
                std::iter::once(geometry)
                    .chain(lod_levels.iter().map(|level| &level.geometry))
                    .find_map(|geometry| match geometry {
                        Geometry::Imported { asset } if !self.meshes.contains(asset) => {
                            Some(format!(
                                "mesh \"{asset}\" is not loaded: nothing in this scene or its \
                                 prefabs draws it"
                            ))
                        }
                        _ => None,
                    })
            });
        if mesh.is_some() {
            return mesh;
        }
        match component {
            Component::SpriteRenderer(sprite) => picture(&sprite.texture).or_else(|| {
                (sprite.rig.as_ref())
                    .filter(|id| !self.meshes.contains(*id))
                    .map(|id| {
                        format!(
                            "rig \"{id}\" is not loaded: no sprite in this scene or its \
                             prefabs has it"
                        )
                    })
            }),
            Component::ParticleSystem(system) => picture(&system.texture),
            Component::LineRenderer(line) => picture(&line.texture),
            Component::TrailRenderer(trail) => picture(&trail.texture),
            Component::LensFlare(flare) => flare
                .elements
                .iter()
                .find_map(|element| picture(&element.texture)),
            Component::Light {
                cookie: Some(cookie),
                ..
            } => picture(&Some(cookie.texture.clone())),
            Component::Decal(decal) => picture(&decal.texture).or_else(|| {
                decal
                    .normal_texture
                    .as_ref()
                    .filter(|id| !self.normal_maps.contains(*id))
                    .map(|id| {
                        format!(
                            "normal map \"{id}\" is not loaded: no decal in this scene or its \
                             prefabs uses it"
                        )
                    })
            }),
            Component::AudioSource(source) => source
                .clip_ids()
                .find(|id| !self.sounds.contains(*id))
                .map(|id| {
                    format!(
                        "sound \"{id}\" is not loaded: assign it to a \"sound\" script property \
                         or an Audio Source"
                    )
                }),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "component_edit_tests.rs"]
mod tests;
