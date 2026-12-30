use super::*;
use crate::lighting_gpu::{LocalLightGpu, PackedLighting};
use crate::*;
use rot_scene::camera_culling::object_layers;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, Geometry};
use rot_scene::physics_settings::PhysicsSettings;
use rot_scene::{
    Ambient, ComponentDrawPlan, Light, LightKind, Lighting, LocalShadow, SceneDrawFrame, SunShadow,
    Transform, AFFECTS_ALL_LAYERS,
};
use std::mem::{offset_of, size_of};

pub(super) const HERO: u8 = 3;

pub(super) fn settings() -> PhysicsSettings {
    let mut settings = PhysicsSettings::default();
    settings.set_layer_name(HERO, Some("Hero".into())).unwrap();
    settings
}

/// The first frame of `scene` with its objects' layers, as Play and the
/// editor's views give it to the renderer.
pub(super) fn frame(scene: &ComponentScene) -> SceneDrawFrame {
    let mut frame = ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
    frame.set_object_layers(object_layers(scene, &settings(), None));
    frame
}

#[test]
fn an_instance_keeps_its_terrain_flag_and_every_layer_beside_it() {
    let mut instance = Instance::zeroed();
    for flag in [0.0, 1.0] {
        for layer in 0..32 {
            let tag = tag(flag, layer);
            assert_eq!(tag > 0.5, flag > 0.5, "the shaders' flag test: {tag}");
            instance.normal[2][3] = tag;
            assert_eq!(object_layer(&instance), u32::from(layer));
            assert!(!reaches(1 << layer, &instance));
            assert!(reaches(!(1 << layer), &instance));
            assert!(reaches(0, &instance));
        }
        // Default writes the bytes a draw had before layers.
        assert_eq!(tag(flag, 0).to_bits(), flag.to_bits());
    }
}

fn lit(affects_layers: u32) -> Lighting {
    let shadow = LocalShadow {
        enabled: true,
        ..LocalShadow::default()
    };
    let mut lights = BTreeMap::new();
    for (id, mut light) in [
        ("a-point", Light::point(None)),
        ("b-spot", Light::spot(None)),
        ("c-sun", Light::directional(None)),
        ("d-area", Light::area(None)),
    ] {
        match &mut light.kind {
            LightKind::Point { shadow: s, .. }
            | LightKind::Spot { shadow: s, .. }
            | LightKind::Area { shadow: s, .. } => *s = shadow,
            LightKind::Directional { shadow } => {
                *shadow = SunShadow {
                    enabled: true,
                    ..SunShadow::default()
                }
            }
        }
        light.affects_layers = affects_layers;
        lights.insert(id.to_owned(), light);
    }
    Lighting::Authored {
        ambient: Ambient::default(),
        lights,
    }
}

#[test]
fn packed_lights_carry_the_layers_they_leave_out_and_a_bake_clears_them() {
    let every = PackedLighting::try_pack(&lit(AFFECTS_ALL_LAYERS)).unwrap();
    assert_eq!(every.uniform.point_excluded_layers, [0; 4]);
    assert_eq!(every.uniform.sun_excluded_layers, [0; 4]);
    assert!(every.local_lights.iter().all(|l| l.excluded_layers == 0));

    let hero = 1_u32 << HERO;
    let mut some = PackedLighting::try_pack(&lit(!hero)).unwrap();
    assert_eq!(some.uniform.point_excluded_layers, [hero, hero, hero, 0]);
    assert_eq!(some.uniform.sun_excluded_layers, [hero, 0, 0, 0]);
    assert_eq!(some.local_lights.len(), 3);
    assert!(some.local_lights.iter().all(|l| l.excluded_layers == hero));
    assert_eq!(some.local_shadow_casters.len(), 3);
    assert!(some
        .local_shadow_casters
        .iter()
        .all(|caster| caster.excluded_layers == hero));

    some.light_every_layer();
    assert_eq!(
        bytemuck::bytes_of(&some.uniform),
        bytemuck::bytes_of(&every.uniform)
    );
    assert_eq!(some.local_lights, every.local_lights);
    assert_eq!(some.local_shadow_casters, every.local_shadow_casters);
}

/// The byte offsets and size of a struct a shader declares.
fn layout(source: &str, name: &str) -> (Vec<u32>, u32) {
    let module = wgpu::naga::front::wgsl::parse_str(source).unwrap();
    let (_, ty) = module
        .types
        .iter()
        .find(|(_, ty)| ty.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("the shader declares {name}"));
    let wgpu::naga::TypeInner::Struct { members, span } = &ty.inner else {
        panic!("{name} is a struct");
    };
    (members.iter().map(|m| m.offset).collect(), *span)
}

#[test]
fn light_structs_match_every_shader_that_reads_them() {
    let rust = vec![
        offset_of!(LocalLightGpu, position_range) as u32,
        offset_of!(LocalLightGpu, color_inv_range_sq) as u32,
        offset_of!(LocalLightGpu, spot_axis_outer) as u32,
        offset_of!(LocalLightGpu, params) as u32,
        offset_of!(LocalLightGpu, excluded_layers) as u32,
    ];
    assert_eq!(rust, [0, 16, 32, 48, 60]);
    assert_eq!(size_of::<LocalLightGpu>(), 64);
    for source in [surface_shader(), include_str!("cluster_cull.wgsl")] {
        assert_eq!(layout(source, "LocalLight"), (rust.clone(), 64));
    }
    for source in [surface_shader(), default_shader()] {
        let (offsets, span) = layout(source, "Lighting");
        assert_eq!(offsets, [0, 16, 32, 48, 64, 192, 256, 272]);
        assert_eq!(span, size_of::<lighting_gpu::LightingPacket>() as u32);
    }
}

fn cube(id: &str, layer: u8) -> rot_scene::component_scene::ObjectNode {
    let mut node = shadow_controls_probe::node(
        id,
        Transform::default(),
        vec![shadow_controls_probe::renderer(
            &format!("{id}-mesh"),
            Geometry::Cube,
            [1.0; 4],
            Default::default(),
        )],
    );
    node.layer = layer;
    node
}

fn sun(affects: u32) -> rot_scene::component_scene::ObjectNode {
    let light = Light::directional(None);
    shadow_controls_probe::node(
        "sun",
        light.transform.clone(),
        vec![ComponentInstance {
            id: "sun-light".into(),
            enabled: true,
            kind: Component::Light {
                color: light.color,
                intensity: light.intensity,
                kind: light.kind,
                affects_layers: affects,
                cookie: None,
                light_shafts: false,
            },
        }],
    )
}

fn layers_drawn(scene: &ComponentScene) -> Vec<u32> {
    let frame = frame(scene);
    let draw = DrawScene::from_frame(&frame);
    let groups = build_draw_groups::<false>(
        &draw,
        draw.scene,
        &Default::default(),
        &Default::default(),
        &[],
        false,
        Mat4::IDENTITY,
        [0.0; 4],
        true,
    )
    .groups;
    let mut layers: Vec<_> = groups
        .iter()
        .flat_map(|group| &group.instances)
        .map(object_layer)
        .collect();
    layers.sort_unstable();
    layers
}

#[test]
fn draws_carry_their_objects_layer_once_a_light_leaves_one_out() {
    let objects = |affects| {
        shadow_controls_probe::scene(vec![sun(affects), cube("hero", HERO), cube("crate", 0)])
    };
    assert_eq!(layers_drawn(&objects(!(1 << HERO))), [0, u32::from(HERO)]);
    // Nothing to leave out: every draw is written as it always was.
    assert_eq!(layers_drawn(&objects(AFFECTS_ALL_LAYERS)), [0, 0]);
}
