//! Where a newly created object lands: in front of the Scene view's camera
//! at its focus distance, as Unity places a new GameObject at the Scene
//! view's pivot. An object created under a chosen parent keeps its place
//! on that parent.

use super::ComponentWorkspace;
use glam::DVec3;
use rot_scene::Transform;

impl ComponentWorkspace {
    /// `transform` with its translation moved to the Scene view's focus plus
    /// `offset`. Unchanged under a chosen `parent`, before the Scene view
    /// has drawn, or where the focus is beyond the scene's limits. In a
    /// prefab stage the point is held on the prefab's root.
    pub(super) fn at_view_focus(
        &self,
        parent: Option<&str>,
        transform: Transform,
        offset: [f32; 3],
    ) -> Transform {
        let Some(camera) = self.view.navigation.camera.filter(|_| parent.is_none()) else {
            return transform;
        };
        let world = DVec3::from_array(camera.target.map(f64::from))
            + DVec3::from_array(offset.map(f64::from));
        let local = self
            .session
            .prefab_root()
            .and_then(|root| {
                let objects = &self.session.scene().objects;
                let index = objects.iter().position(|object| object.id == root)?;
                self.preview_world.get(index)
            })
            .map_or(world, |root| root.inverse().transform_point3(world));
        let placed = Transform {
            translation: local.as_vec3().to_array(),
            ..transform.clone()
        };
        if placed.validate().is_ok() {
            placed
        } else {
            transform
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ComponentWorkspace;
    use crate::workspace::{Action, Workspace};
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};

    fn editor(folder: &tempfile::TempDir) -> ComponentWorkspace {
        let path = folder.path().join("scene.scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("placed")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        let mut editor = ComponentWorkspace::new(path, session);
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        editor
    }

    const FOCUS: [f32; 3] = [12.0, 1.5, -7.0];

    fn look_away_from_the_origin(editor: &mut ComponentWorkspace) {
        editor.view.navigation.camera = Some(rot_render::CameraState {
            target: FOCUS,
            yaw: 0.65,
            pitch: 0.45,
            distance: 8.0,
            orthographic: false,
        });
    }

    #[test]
    fn created_objects_land_at_the_scene_view_focus_in_one_undo_step() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        look_away_from_the_origin(&mut editor);
        for action in [
            Action::CreateLight,
            Action::CreateSpotLight,
            Action::CreateAreaLight,
            Action::CreateDirectionalLight,
            Action::CreateEmpty,
            Action::CreateCube,
            Action::CreateSphere,
            Action::CreateCapsule,
            Action::CreateTriangularPrism,
            Action::CreateCylinder,
            Action::CreatePlane,
            Action::CreateDecal,
            Action::CreateWater,
            Action::CreateSprite,
            Action::CreatePhysicsSprite,
            Action::CreateTilemap,
            Action::CreateLight2d,
            Action::GameCamera,
        ] {
            let revision = editor.session.revision();
            editor.command(action);
            assert_eq!(editor.session.revision(), revision + 1, "{action:?}");
            let created = editor.session.scene().objects.last().unwrap();
            assert_eq!(created.parent, None, "{action:?}");
            assert_eq!(created.transform.translation, FOCUS, "{action:?}");
        }
        // A road comes with its points, which stand around it.
        let revision = editor.session.revision();
        editor.command(Action::CreateRoad);
        assert_eq!(editor.session.revision(), revision + 1);
        let objects = &editor.session.scene().objects;
        let [road, points @ ..] = &objects[objects.len() - 4..] else {
            unreachable!("a road and three points");
        };
        assert_eq!(
            (road.parent.as_ref(), road.transform.translation),
            (None, FOCUS)
        );
        assert!(points
            .iter()
            .all(|point| point.parent.as_ref() == Some(&road.id)));
        // The 2D Camera looks at the focus from its usual distance.
        editor.command(Action::Create2dCamera);
        let camera = editor.session.scene().objects.last().unwrap();
        assert_eq!(
            camera.transform.translation,
            [FOCUS[0], FOCUS[1], FOCUS[2] + 10.0]
        );
        // A directional light keeps its sun angle.
        let sun = rot_scene::Light::directional(None).transform.rotation;
        let created_sun = editor
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.name == Action::CreateDirectionalLight.label())
            .unwrap();
        assert_eq!(created_sun.transform.rotation, sun);
    }

    #[test]
    fn an_object_created_under_a_parent_keeps_its_place_on_the_parent() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        look_away_from_the_origin(&mut editor);
        editor.command(Action::CreateCube);
        let cube = editor.session.scene().objects[0].id.clone();
        editor.create(Action::CreateLight, Some(cube.clone()));
        editor.create(Action::CreateSphere, Some(cube.clone()));
        let objects = &editor.session.scene().objects;
        assert_eq!(objects[1].transform.translation, [0.0, 2.0, 0.0]);
        assert_eq!(objects[2].transform.translation, [0.0; 3]);
    }

    #[test]
    fn with_no_view_yet_objects_land_at_the_origin() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        editor.view.navigation.camera = None;
        editor.command(Action::CreateCube);
        let cube = editor.session.scene().objects.last().unwrap();
        assert_eq!(cube.transform.translation, [0.0; 3]);
    }
}
