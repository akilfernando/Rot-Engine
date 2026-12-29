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
                cross_fade: false,
                shapes: Default::default(),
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

/// A 4 by 4 water surface `y` above the origin, its waves `height` tall.
fn pond(y: f32, height: f32) -> ComponentScene {
    let mut scene = scene(0.0, PLAIN);
    scene.materials.clear();
    let object = &mut scene.objects[0];
    object.transform.translation = [0.0, y, 0.0];
    object.components = vec![ComponentInstance {
        id: "pond-water".into(),
        enabled: true,
        kind: Component::Water(rot_scene::water::Water {
            size: [4.0, 4.0],
            wave_height: height,
            ..rot_scene::water::Water::default()
        }),
    }];
    scene
}

#[test]
fn water_stays_visible_while_its_waves_can_reach_the_frustum() {
    // The view's top edge is at y = 1, and the surface lies edge-on to it.
    // A crest reaches up to the Wave Height above the rest level.
    assert_eq!(drawn(&pond(0.5, 0.0)), (true, 0), "inside: drawn");
    assert_eq!(drawn(&pond(1.3, 0.0)), (false, 1), "calm: culled as before");
    assert_eq!(drawn(&pond(1.3, 0.5)), (true, 0), "a crest can reach in");
    assert_eq!(drawn(&pond(1.3, 0.2)), (false, 1), "too low to reach");
    // Taller than the metre a creator's shader may move a vertex.
    assert_eq!(drawn(&pond(3.5, 3.0)), (true, 0), "a tall swell");
    assert_eq!(drawn(&pond(-3.5, 3.0)), (true, 0), "and its troughs");
    assert_eq!(drawn(&pond(-4.5, 3.0)), (false, 1));
}

#[test]
fn a_water_dragged_in_the_scene_view_takes_the_view_under_it_along() {
    let under = |y: f32, underwater: bool| {
        let mut scene = pond(y, 0.0);
        let Component::Water(water) = &mut scene.objects[0].components[0].kind else {
            unreachable!()
        };
        water.underwater = underwater;
        project(&scene).unwrap()
    };
    assert!(under(1.0, false).draw_scene().waters.is_empty());
    let mut preview = under(1.0, true);
    let surface = |preview: &ComponentPreview| {
        let draw = preview.draw_scene();
        draw.waters[0].volume.surface_at(0.0, 0.0, 0.0)
    };
    assert_eq!(surface(&preview), 1.0);
    let world = DMat4::from_translation(DVec3::new(0.0, 3.0, 0.0));
    preview
        .update_object_worlds([(0, world)].into_iter())
        .unwrap();
    assert_eq!(surface(&preview), 3.0);
    let start = DVec3::new(0.0, 3.0, 0.0);
    preview
        .translate_object_worlds(&[(0, start)], DVec3::Y)
        .unwrap();
    assert_eq!(surface(&preview), 4.0);
}
