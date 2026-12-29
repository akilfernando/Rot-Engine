//! Create > 2D: Sprite, Physics Sprite, 2D Camera, Tilemap and Light 2D. Each is one Undo step.
use super::ComponentWorkspace;
use crate::scene_editor::component_workspace::component_inspector::AddComponent;
use crate::workspace::Action;
use rot_scene::component_scene::{
    CameraView, Component, ComponentInstance, ObjectNode, OrthographicClip, TransformLens,
    TransformOrthographic,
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
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        }],
    }
}

/// The Sprite Renderer to fit a Box Collider to, the box's half extents and
/// its centre, when the object has exactly one sprite and no Mesh Renderer.
/// The box is the rectangle the sprite draws for its Frame, pivot included.
/// It is in object space, so the object's scale applies to the collider as it
/// applies to the sprite; the depth is 1.
pub(super) fn sprite_box(owner: &ObjectNode) -> Option<(String, [f32; 3], [f32; 3])> {
    let mut sprites = owner
        .components
        .iter()
        .filter_map(|component| match &component.kind {
            Component::SpriteRenderer(sprite) => Some((
                component.id.as_str(),
                sprite.quad(sprite.frame, sprite.flip_x, sprite.flip_y),
            )),
            _ => None,
        });
    let (id, ([width, height], [x, y])) = sprites.next()?;
    let has_mesh = owner
        .components
        .iter()
        .any(|component| matches!(component.kind, Component::MeshRenderer { .. }));
    (sprites.next().is_none() && !has_mesh).then(|| {
        (
            id.to_owned(),
            [width / 2.0, height / 2.0, COLLIDER_DEPTH / 2.0],
            [x, y, 0.0],
        )
    })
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
            Action::CreateTilemap => "tilemap",
            Action::CreateLight2d => "light",
            _ => return None,
        };
        Some(
            self.fresh_object_ids(None, suffix)
                .and_then(|(id, component_id)| {
                    let transform =
                        self.at_view_focus(parent.as_deref(), Transform::default(), [0.0; 3]);
                    let object = match action {
                        Action::Create2dCamera => {
                            let camera = camera_2d_object(id, component_id, action.label());
                            ObjectNode {
                                transform: self.at_view_focus(
                                    parent.as_deref(),
                                    camera.transform.clone(),
                                    [0.0, 0.0, CAMERA_DISTANCE],
                                ),
                                parent,
                                ..camera
                            }
                        }
                        _ => {
                            let components = match action {
                                Action::CreatePhysicsSprite => {
                                    physics_sprite_components(&component_id)
                                }
                                Action::CreateTilemap => {
                                    vec![AddComponent::Tilemap.instance(component_id)]
                                }
                                Action::CreateLight2d => {
                                    vec![AddComponent::Light2d.instance(component_id)]
                                }
                                _ => vec![AddComponent::SpriteRenderer.instance(component_id)],
                            };
                            ObjectNode {
                                tags: Vec::new(),
                                layer: 0,
                                layer_generation: 0,
                                id,
                                name: action.label().into(),
                                enabled: true,
                                parent,
                                transform,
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
    use rot_scene::RigidBodyType;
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

    #[test]
    fn fit_sizes_a_box_to_the_sprite_when_there_is_no_mesh_renderer() {
        use crate::scene_editor::component_workspace::component_collider_fit::FitKind;
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        editor.command(Action::CreatePhysicsSprite);
        let mut object = editor.session.scene().objects.last().unwrap().clone();
        for component in &mut object.components {
            match &mut component.kind {
                Component::SpriteRenderer(sprite) => sprite.size = [2.0, 3.0],
                Component::Collider { shape, .. } => {
                    *shape = ColliderShape::Box {
                        half_extents: [9.0; 3],
                    }
                }
                _ => {}
            }
        }
        object.transform.scale = [2.0, 2.0, 1.0];
        let revision = editor.session.revision();
        let next = editor.session.put_object(revision, object.clone()).unwrap();
        let collider = object.components[1].id.clone();
        let fit =
            editor.fit_collider_to_mesh(FitKind::Box, next, None, &object.id, &collider, None);
        assert!(fit.is_ok(), "{:?}", fit.err());
        let fitted = editor
            .session
            .scene()
            .objects
            .iter()
            .find(|o| o.id == object.id)
            .unwrap();
        let Component::Collider { shape, offset, .. } = &fitted.components[1].kind else {
            panic!("collider")
        };
        // Object space: the object's scale multiplies sprite and collider alike.
        assert_eq!(
            *shape,
            ColliderShape::Box {
                half_extents: [1.0, 1.5, 0.5]
            }
        );
        assert_eq!(*offset, [0.0; 3]);
    }

    /// A cut frame standing on a bottom-centre pivot: the box is the frame's
    /// rectangle, its centre half its height above the origin.
    #[test]
    fn fit_sizes_a_box_to_the_frame_drawn_with_its_pivot() {
        use crate::scene_editor::component_workspace::component_collider_fit::FitKind;
        use rot_scene::sprite::SheetFrame;
        let folder = tempfile::tempdir().unwrap();
        let mut editor = editor(&folder);
        editor.command(Action::CreatePhysicsSprite);
        let mut object = editor.session.scene().objects.last().unwrap().clone();
        if let Component::SpriteRenderer(sprite) = &mut object.components[0].kind {
            sprite.sheet_size = [64, 64];
            sprite.frames = vec![
                SheetFrame::new([0, 0, 16, 16]),
                SheetFrame {
                    rect: [16, 0, 32, 48],
                    pivot: [0.5, 0.0],
                },
            ];
            sprite.pixels_per_unit = 16.0;
            sprite.frame = 1;
        }
        let revision = editor.session.revision();
        let next = editor.session.put_object(revision, object.clone()).unwrap();
        let collider = object.components[1].id.clone();
        editor
            .fit_collider_to_mesh(FitKind::Box, next, None, &object.id, &collider, None)
            .unwrap();
        let fitted = editor.session.scene().objects.last().unwrap();
        let Component::Collider { shape, offset, .. } = &fitted.components[1].kind else {
            panic!("collider")
        };
        assert_eq!(
            *shape,
            ColliderShape::Box {
                half_extents: [1.0, 1.5, 0.5]
            }
        );
        assert_eq!(*offset, [0.0, 1.5, 0.0]);
    }
}
