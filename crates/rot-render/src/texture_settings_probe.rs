//! Offscreen check that a texture's own Filter reaches the sampler: a
//! two-texel texture on a sprite blends between its texels when Smooth and
//! keeps each texel square when Pixel.
use super::particle_probe::Harness;
use super::*;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::sprite::SpriteRenderer;
use rot_scene::{ComponentDrawPlan, SceneDrawFrame, Transform};

/// Black on the left, white on the right.
fn two_texels(filter: rot_assets::TextureFilterMode) -> Arc<rot_assets::Texture> {
    let level = |width: u32, height: u32, bytes: Vec<u8>| rot_assets::TextureMip {
        width,
        height,
        bytes,
    };
    let texture = rot_assets::Texture {
        sampling: rot_assets::TextureSampling {
            filter,
            ..Default::default()
        },
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
        width: 2,
        height: 1,
        mips: vec![
            level(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]),
            level(1, 1, vec![128, 128, 128, 255]),
        ],
    };
    rot_assets::validate_texture(&texture).unwrap();
    Arc::new(texture)
}

/// One 2 × 2 sprite at the origin showing the whole texture.
fn frame() -> SceneDrawFrame {
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(Scene::empty("texels")).unwrap())
            .unwrap();
    scene.objects = vec![ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "texels".into(),
        name: "Texels".into(),
        parent: None,
        transform: Transform::default(),
        enabled: true,
        components: vec![ComponentInstance {
            id: "texels-sprite".into(),
            enabled: true,
            kind: Component::SpriteRenderer(SpriteRenderer {
                texture: Some("texels".into()),
                size: [2.0, 2.0],
                ..SpriteRenderer::default()
            }),
        }],
    }];
    scene.validate().unwrap();
    ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap()
}

#[test]
#[ignore = "offscreen Vulkan texture filter readback"]
fn texture_filter_setting_probe() {
    let harness = Harness::new([256, 192], 1);
    let draw = |filter| {
        let textures = [("texels".into(), two_texels(filter))].into();
        harness.draw(&frame(), &textures, true)
    };
    let smooth = draw(rot_assets::TextureFilterMode::Smooth);
    let pixel = draw(rot_assets::TextureFilterMode::Pixel);
    // The texel centres are at x = -0.5 and 0.5; x = ±0.1 lies between them.
    let mut report = Vec::new();
    for x in [-0.1, 0.1] {
        let soft = harness.pixel(&smooth, x, 0.0);
        let sharp = harness.pixel(&pixel, x, 0.0);
        report.push(format!("x {x}: Smooth {soft:?}, Pixel {sharp:?}"));
        let expected = if x < 0.0 { 0 } else { 255 };
        assert!(
            sharp.iter().all(|channel| (channel - expected).abs() < 16),
            "Pixel keeps the texel: {sharp:?}"
        );
        assert!(
            soft.iter().all(|channel| (channel - expected).abs() > 40),
            "Smooth blends toward the other texel: {soft:?}"
        );
    }
    eprintln!("{}", report.join("; "));
}
