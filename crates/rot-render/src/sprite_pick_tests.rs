//! Picking and framing a sprite use the rectangle it draws: a cut frame's
//! size and pivot, and a runtime frame's change of either.
use super::*;
use rot_scene::component_scene::{Component, ComponentInstance, ObjectNode};
use rot_scene::sprite::{SheetFrame, SpriteDraw, SpriteFrame, SpriteRenderer};
use rot_scene::Session;

fn standing() -> SpriteRenderer {
    SpriteRenderer {
        sheet_size: [64, 32],
        frames: vec![
            SheetFrame {
                rect: [0, 0, 16, 32],
                pivot: [0.5, 0.0],
            },
            SheetFrame {
                rect: [16, 0, 48, 16],
                pivot: [0.0, 0.0],
            },
        ],
        pixels_per_unit: 16.0,
        ..SpriteRenderer::default()
    }
}

#[test]
fn a_pivoted_frame_is_picked_where_it_draws_and_a_runtime_frame_moves_the_hit() {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("pivot")).unwrap()).unwrap();
    scene.objects = vec![ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "hero".into(),
        name: "Hero".into(),
        parent: None,
        transform: Transform::default(),
        enabled: true,
        components: vec![ComponentInstance {
            id: "hero-sprite".into(),
            enabled: true,
            kind: Component::SpriteRenderer(standing()),
        }],
    }];
    scene.validate().unwrap();
    let preview = project(&scene).unwrap();
    let view = Mat4::look_at_rh(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
    let vp = Mat4::orthographic_rh(-4.0, 4.0, -4.0, 4.0, 0.1, 100.0) * view;
    let meshes = BTreeMap::new();
    let hit = |draw: DrawScene<'_>, x: f32, y: f32| {
        let ndc = vp.project_point3(Vec3::new(x, y, 0.0));
        super::super::pick(draw, &meshes, vp, ndc.x, ndc.y)
    };
    // 1 by 2 units standing on the origin: hit above it, not below.
    assert_eq!(hit(preview.draw_scene(), 0.0, 1.8).as_deref(), Some("hero"));
    assert_eq!(hit(preview.draw_scene(), 0.0, -0.2), None);
    assert_eq!(hit(preview.draw_scene(), 0.7, 1.0), None);
    // Framing fits the same rectangle: its centre is 1 above the origin.
    let ids = ["hero"].into_iter().collect();
    let framed = preview
        .framed_camera(&ids, &meshes, 1.0, None, None)
        .unwrap();
    assert!((framed.target[1] - 1.0).abs() < 1e-4, "{framed:?}");
    // Play shows frame 1, 3 by 1 units to the right of the origin.
    let sprite = standing();
    let draw = SpriteDraw {
        uv_transform: Some(sprite.uv_transform(1)),
        quad: sprite.quad_change(1, false, false),
        sorting_order: 0,
    };
    let table = SpriteFrame([(SpriteRenderer::material_id("hero-sprite"), draw)].into());
    // The Scene view's preview draws the same table over the plan's.
    let previewed = preview.sprites_with(SpriteRenderer::material_id("hero-sprite"), draw);
    assert_eq!(previewed, table);
    let shown = DrawScene {
        sprites: Some(&table),
        ..preview.draw_scene()
    };
    assert_eq!(hit(shown, 2.5, 0.5).as_deref(), Some("hero"));
    assert_eq!(hit(shown, 0.0, 1.8), None);
}
