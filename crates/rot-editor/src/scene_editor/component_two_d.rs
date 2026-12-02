//! Create > 2D: Sprite, Physics Sprite and 2D Camera. Each is one Undo step.
use super::ComponentWorkspace;
use crate::scene_editor::component_workspace::component_inspector::AddComponent;
use crate::workspace::Action;
use rot_scene::component_scene::{
    CameraView, Component, ComponentInstance, ObjectNode, OrthographicClip, RigidBodyType,
    TransformLens, TransformOrthographic,
};
use rot_scene::{ColliderRole, ColliderShape, SceneError, Transform};

/// Height of the world a new 2D Camera shows, in scene units.
const CAMERA_VERTICAL_SIZE: f32 = 10.0;
/// Distance of a new 2D Camera from the sprite plane at Z 0.
const CAMERA_DISTANCE: f32 = 10.0;
/// A 2D collider is a thin slab: depth 1 along Z.
const COLLIDER_DEPTH: f32 = 1.0;

/// The components of a Physics Sprite: a sprite, a Box Collider of the
/// sprite's size with depth 1, and a Dynamic Rigid Body that stays in the XY
/// plane (Freeze Position Z, Freeze Rotation X, Y and Z).
pub(super) fn physics_sprite_components(id: &str) -> Vec<ComponentInstance> {
    let sprite = rot_scene::sprite::SpriteRenderer::default();
    let [width, height] = sprite.size;
    let mut body = AddComponent::RigidBody.instance(format!("{id}-rigid-body"));
    if let Component::RigidBody {
        lock_translation,
        lock_rotation,
        ..
    } = &mut body.kind
    {
        *lock_translation = [false, false, true];
        *lock_rotation = [true; 3];
    }
    let mut collider = AddComponent::Collider.instance(format!("{id}-collider"));
    if let Component::Collider { shape, role, .. } = &mut collider.kind {
        *role = ColliderRole::Blocker;
        *shape = ColliderShape::Box {
            half_extents: [width / 2.0, height / 2.0, COLLIDER_DEPTH / 2.0],
        };
    }
    vec![
        ComponentInstance {
            id: format!("{id}-sprite"),
            enabled: true,
            kind: Component::SpriteRenderer(sprite),
        },
        collider,
        body,
    ]
}

/// An orthographic Camera 10 units in front of the sprite plane, showing 10
/// units of height.
pub(super) fn camera_2d_object(id: String, component_id: String, name: &str) -> ObjectNode {
    let lens = TransformOrthographic::new(
        CAMERA_VERTICAL_SIZE,
        None,
        OrthographicClip {
            near: 0.1,
            far: 100.0,
        },
    );
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id,
        name: name.into(),
        enabled: true,
        parent: None,
        transform: Transform {
            translation: [0.0, 0.0, CAMERA_DISTANCE],
            ..Default::default()
        },
        components: vec![ComponentInstance {
            id: component_id,
            enabled: true,
            kind: Component::Camera {
                priority: 0,
                output: None,
                view: CameraView::Transform(TransformLens::Orthographic(lens)),
            },
        }],
    }
}

impl ComponentWorkspace {
    /// Creates the 2D object `action` names. `None` when `action` is not one.
    pub(super) fn create_two_d(
        &mut self,
        action: Action,
        parent: Option<String>,
    ) -> Option<Result<String, SceneError>> {
        let suffix = match action {
            Action::CreateSprite => "sprite",
            Action::CreatePhysicsSprite => "physics-sprite",
            Action::Create2dCamera => "camera",
            _ => return None,
        };
        Some(
            self.fresh_object_ids(None, suffix)
                .and_then(|(id, component_id)| {
                    let object = match action {
                        Action::Create2dCamera => ObjectNode {
                            parent,
                            ..camera_2d_object(id, component_id, action.label())
                        },
                        _ => {
                            let components = if action == Action::CreatePhysicsSprite {
                                physics_sprite_components(&component_id)
                            } else {
                                vec![AddComponent::SpriteRenderer.instance(component_id)]
                            };
                            ObjectNode {
                                tags: Vec::new(),
                                layer: 0,
                                layer_generation: 0,
                                id,
                                name: action.label().into(),
                                enabled: true,
                                parent,
                                transform: Transform::default(),
                                components,
                            }
                        }
                    };
                    self.insert_object(object)
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Workspace;
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};

    fn editor(folder: &tempfile::TempDir) -> ComponentWorkspace {
        let path = folder.path().join("scene.scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        editor
    }

    #[test]
    fn physics_sprite_is_a_planar_dynamic_body_with_a_sprite_sized_box() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        let count = editor.session.scene().objects.len();
        let revision = editor.session.revision();
        editor.command(Action::CreatePhysicsSprite);
        assert_eq!(editor.session.revision(), revision + 1, "one Undo step");
        let created = editor.session.scene().objects.last().unwrap().clone();
        assert_eq!(editor.session.scene().objects.len(), count + 1);
        assert_eq!(created.name, "Physics Sprite");
        let mut kinds = created.components.iter().map(|c| &c.kind);
        let Some(Component::SpriteRenderer(sprite)) = kinds.next() else {
            panic!("a Sprite Renderer first")
        };
        let Some(Component::Collider { role, shape, .. }) = kinds.next() else {
            panic!("a Collider second")
        };
        assert_eq!(*role, ColliderRole::Blocker);
        assert_eq!(
            *shape,
            ColliderShape::Box {
                half_extents: [sprite.size[0] / 2.0, sprite.size[1] / 2.0, 0.5]
            }
        );
        let Some(Component::RigidBody {
            body_type,
            lock_translation,
            lock_rotation,
            ..
        }) = kinds.next()
        else {
            panic!("a Rigid Body third")
        };
        assert_eq!(*body_type, RigidBodyType::Dynamic);
        assert_eq!(*lock_translation, [false, false, true]);
        assert_eq!(*lock_rotation, [true; 3]);
        assert!(kinds.next().is_none());
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene().objects.len(), count);
    }

    #[test]
    fn camera_2d_is_orthographic_ten_back_and_ten_tall() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        let revision = editor.session.revision();
        editor.command(Action::Create2dCamera);
        assert_eq!(editor.session.revision(), revision + 1, "one Undo step");
        let created = editor.session.scene().objects.last().unwrap();
        assert_eq!(created.name, "2D Camera");
        assert_eq!(created.transform.translation, [0.0, 0.0, 10.0]);
        let [camera] = created.components.as_slice() else {
            panic!("one component")
        };
        let Component::Camera {
            view: CameraView::Transform(TransformLens::Orthographic(lens)),
            ..
        } = &camera.kind
        else {
            panic!("an orthographic camera")
        };
        assert_eq!(lens.vertical_size, 10.0);
        editor.command(Action::Undo);
        assert!(editor
            .session
            .scene()
            .objects
            .iter()
            .all(|object| object.name != "2D Camera"));
    }

    #[test]
    fn sprite_moved_into_the_2d_menu_still_creates_a_plain_sprite() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        editor.command(Action::CreateSprite);
        let created = editor.session.scene().objects.last().unwrap();
        assert_eq!(created.name, "Sprite");
        assert!(matches!(
            created.components.as_slice(),
            [ComponentInstance {
                kind: Component::SpriteRenderer(_),
                ..
            }]
        ));
    }
}
