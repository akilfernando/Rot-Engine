//! Object > 3D Object > Road Along Path, Component > Flatten Along Path, and
//! leveling the ground under a road.
use super::component_inspector::AddComponent;
use super::ComponentWorkspace;
use crate::strings::Text;
use rot_scene::component_scene::{Component, ComponentInstance, ObjectNode};
use rot_scene::path_mesh::PathMesh;
use rot_scene::{ColliderShape, SceneError, Transform};

/// Where a new road's points stand, from its middle: a gentle bend.
const POINTS: [[f32; 3]; 3] = [[0.0, 0.0, -10.0], [3.0, 0.0, 0.0], [0.0, 0.0, 10.0]];
/// Dark grey, as asphalt, until it has a material.
const TINT: [f32; 4] = [0.12, 0.12, 0.13, 1.0];

impl ComponentWorkspace {
    /// A smooth Path of three points with a Path Mesh that follows the
    /// ground, a Mesh Renderer and a Mesh Collider, as one Undo step.
    pub(super) fn create_road(&mut self, parent: Option<String>) -> Result<(), SceneError> {
        let parent = parent.or_else(|| self.session.prefab_root().map(str::to_owned));
        let transform = self.at_view_focus(parent.as_deref(), Transform::default(), [0.0; 3]);
        let (id, _) = self.fresh_object_ids(None, "road")?;
        let part = |suffix: &str, kind: AddComponent| kind.instance(format!("{id}-{suffix}"));
        let mut renderer = part("mesh", AddComponent::MeshRenderer);
        if let Component::MeshRenderer { tint, .. } = &mut renderer.kind {
            *tint = TINT;
        }
        let mut collider = part("collider", AddComponent::Collider);
        if let Component::Collider { shape, .. } = &mut collider.kind {
            *shape = ColliderShape::Mesh { convex: false };
        }
        let object = |id: String, name: String, parent, transform, components| ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id,
            name,
            enabled: true,
            parent,
            transform,
            components,
        };
        let components = vec![
            part("path", AddComponent::Path),
            ComponentInstance {
                id: format!("{id}-path-mesh"),
                enabled: true,
                kind: Component::PathMesh(PathMesh {
                    follow_ground: true,
                    ..PathMesh::default()
                }),
            },
            renderer,
            collider,
        ];
        let mut objects = vec![object(
            id.clone(),
            Text::Road.plain().into(),
            parent,
            transform,
            components,
        )];
        for (index, translation) in POINTS.into_iter().enumerate() {
            let number = (index + 1).to_string();
            objects.push(object(
                format!("{id}-point-{number}"),
                Text::RoadPoint.plain().replace("{number}", &number),
                Some(id.clone()),
                Transform {
                    translation,
                    ..Transform::default()
                },
                Vec::new(),
            ));
        }
        let revision = self.session.revision();
        self.session.put_objects(revision, objects)?;
        self.session
            .label_edit(revision, Text::HistoryCreateObject.plain());
        self.select(Some(id));
        self.refresh();
        Ok(())
    }

    /// The selected object, when it has a Path Mesh to level ground under.
    pub(super) fn flatten_target(&self) -> Option<usize> {
        if !cfg!(target_os = "linux")
            || self.runtime.in_play_mode()
            || self.prefab_stage.is_some()
            || self.selection.len() != 1
        {
            return None;
        }
        let index = self.selected_index?;
        let object = self.session.scene().objects.get(index)?;
        rot_scene::path_mesh::of(&object.components).map(|_| index)
    }

    /// Level the terrain under the selected road, with one write and one
    /// step on Undo.
    #[cfg(target_os = "linux")]
    pub(super) fn flatten_along_path(&mut self) {
        if let Err(message) = self.try_flatten_along_path() {
            self.error = Some(message.plain().into());
        }
    }

    #[cfg(target_os = "linux")]
    fn try_flatten_along_path(&mut self) -> Result<(), Text> {
        use crate::scene_editor::project_assets::FileAction;
        use rot_scene::path_mesh::{level_line, LevelError};
        let index = self
            .flatten_target()
            .ok_or(Text::PathMeshFlattenNeedsMesh)?;
        let scene = self.session.scene();
        let hierarchy = rot_scene::component_scene::ObjectHierarchy::build(&scene.objects)
            .map_err(|_| Text::PathMeshFlattenNeedsMesh)?;
        if self.preview_world.len() != scene.objects.len() {
            return Err(Text::PathMeshFlattenNeedsMesh);
        }
        let found = level_line(
            scene,
            &hierarchy.parents,
            &hierarchy.effectively_enabled,
            &self.meshes,
            &self.preview_world,
            index,
        )
        .map_err(|error| match error {
            LevelError::NoMesh => Text::PathMeshFlattenNeedsMesh,
            LevelError::NoTerrain => Text::PathMeshFlattenNoTerrain,
            LevelError::Tilted => Text::PathMeshFlattenTilted,
        })?;
        let width = rot_scene::path_mesh::of(&scene.objects[index].components)
            .ok_or(Text::PathMeshFlattenNeedsMesh)?
            .1
            .width;
        let source = self
            .terrain_source(&found.asset)
            .ok_or(Text::PathMeshFlattenNoTerrain)?;
        let catalog = self
            .assets
            .as_ref()
            .map(|store| store.state_identity())
            .ok_or(Text::PathMeshFlattenNoTerrain)?;
        // Level a grid square past each edge, so no slope reaches under the
        // road, then blend back over half its width.
        let path = rot_assets::TerrainPath {
            line: found.line,
            half_width: width / 2.0 + found.square,
            soft_edge: (width / 2.0).max(found.square * 2.0),
            scale: found.scale,
        };
        self.submit_asset_action(catalog, FileAction::LevelTerrain { source, path });
        Ok(())
    }
}

// A new terrain and its strokes are Linux only, as Flatten Along Path is.
#[cfg(all(test, target_os = "linux"))]
#[path = "component_road_tests.rs"]
mod tests;
