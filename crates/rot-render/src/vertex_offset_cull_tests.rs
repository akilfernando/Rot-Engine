//! A draw whose material moves vertices keeps a metre of room around its
//! rest bounds when it is culled; a plain draw is culled as before.
use super::*;
use crate::{build_draw_groups, PreparedDraws};
use rot_scene::component_scene::{ComponentInstance, ObjectNode};
use rot_scene::{CastShadows, Session, Transform};

const SWAY: &str = "fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return vec3<f32>(sin(time) * base.y, 0.0, 0.0); }";
const PLAIN: &str =
    "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }";

/// One unit cube at `x`, painted with a material carrying `source`.
fn scene(x: f32, source: &str) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("vertex-offset")).unwrap()).unwrap();
    let mut material = rot_scene::OpaqueMaterial::default();
    material.set_surface_shader(Some(source.into())).unwrap();
    scene.materials.insert("paint".into(), material);
    scene.objects = vec![ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "cube".into(),
        name: "cube".into(),
        parent: None,
        transform: Transform {
            translation: [x, 0.0, 0.0],
            ..Transform::default()
        },
        enabled: true,
        components: vec![ComponentInstance {
            id: "renderer".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: Some("paint".into()),
                lod_levels: Vec::new(),
                cast_shadows: CastShadows::On,
                is_static: false,
            },
        }],
    }];
    scene
}

/// Whether the cube is drawn in an orthographic view of x and y within
/// [-1, 1], looking down -Z, and the cull count.
fn drawn(scene: &ComponentScene) -> (bool, usize) {
    let preview = project(scene).unwrap();
    let draw = preview.draw_scene();
    let view = Mat4::look_at_rh(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
    let projection = Mat4::orthographic_rh(-1.0, 1.0, -1.0, 1.0, 0.1, 100.0);
    let PreparedDraws {
        groups,
        culled_objects,
        ..
    } = build_draw_groups::<false>(
        &draw,
        preview.scene(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &[],
        false,
        projection * view,
        [0.0, 0.0, 1.0, 0.0],
        false,
    );
    let visible = groups.iter().any(|group| !group.visible_range.is_empty());
    if let Some(group) = groups.first() {
        assert_eq!(
            crate::shadow_gpu::vertex_pad(group),
            if crate::material_shader::moves_vertices(group.binding.surface.as_deref().unwrap()) {
                1.0
            } else {
                0.0
            }
        );
    }
    (visible, culled_objects)
}

#[test]
fn a_draw_whose_material_moves_vertices_stays_visible_within_a_metre_of_the_frustum() {
    // The cube's half-width is 0.5 and the view's edge is at x = 1: at
    // x = 2.4 its nearest face is 0.9 m outside, at 2.6 it is 1.1 m.
    assert_eq!(drawn(&scene(0.0, PLAIN)), (true, 0), "inside: drawn");
    assert_eq!(
        drawn(&scene(2.4, PLAIN)),
        (false, 1),
        "plain: culled as before"
    );
    assert_eq!(
        drawn(&scene(2.4, SWAY)),
        (true, 0),
        "moving: kept 0.9 m out"
    );
    assert_eq!(
        drawn(&scene(2.6, SWAY)),
        (false, 1),
        "moving: culled past 1 m"
    );
    // The same on the other side.
    assert_eq!(drawn(&scene(-2.4, SWAY)), (true, 0));
    assert_eq!(drawn(&scene(-2.4, PLAIN)), (false, 1));
}
