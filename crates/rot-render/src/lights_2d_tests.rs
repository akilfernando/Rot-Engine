//! Which lights each Lit draw takes, without a GPU.
use super::*;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::sprite::SpriteRenderer;
use rot_scene::{ComponentDrawPlan, Transform};

pub(super) fn node(id: &str, at: [f32; 3], kind: Component) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        parent: None,
        transform: Transform {
            translation: at,
            ..Transform::default()
        },
        enabled: true,
        components: vec![ComponentInstance {
            id: format!("{id}-part"),
            enabled: true,
            kind,
        }],
    }
}

pub(super) fn sprite(id: &str, at: [f32; 3], sprite: SpriteRenderer) -> ObjectNode {
    node(id, at, Component::SpriteRenderer(sprite))
}

pub(super) fn light(id: &str, at: [f32; 3], light: Light2d) -> ObjectNode {
    node(id, at, Component::Light2d(light))
}

pub(super) fn global(color: [f32; 3]) -> Light2d {
    Light2d {
        kind: Light2dKind::Global,
        color,
        ..Light2d::default()
    }
}

pub(super) fn level(objects: Vec<ObjectNode>) -> ComponentScene {
    let empty = rot_scene::Session::new(Scene::empty("lights")).unwrap();
    let mut scene = ComponentScene::from_legacy(&empty).unwrap();
    scene.background = Some(rot_scene::BackgroundColor::new([0.0; 3]).unwrap());
    scene.objects = objects;
    scene
}

/// Four units across and up, five in front of the sprites' plane.
fn camera() -> Mat4 {
    Mat4::orthographic_rh(-2.0, 2.0, -2.0, 2.0, 0.1, 100.0)
        * Mat4::look_at_rh(Vec3::Z * 5.0, Vec3::ZERO, Vec3::Y)
}

fn prepare(scene: &ComponentScene) -> PreparedDraws {
    scene.validate().unwrap();
    let frame = ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
    build_draw_groups::<false>(
        &DrawScene::from_frame(&frame),
        frame.scene(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &[],
        false,
        camera(),
        [0.0, 0.0, 5.0, 0.0],
        false,
    )
}

fn lit(order: i32) -> SpriteRenderer {
    SpriteRenderer {
        lit: true,
        sorting_order: order,
        ..SpriteRenderer::default()
    }
}

/// Every drawn instance's light, back to front.
fn lanes(draws: &PreparedDraws) -> Vec<[f32; 4]> {
    (draws.groups.iter().flat_map(|group| &group.instances))
        .map(|instance| instance.emission_color)
        .collect()
}

fn reach(min_order: i32, max_order: i32) -> Light2d {
    Light2d {
        min_order,
        max_order,
        ..Light2d::default()
    }
}

#[test]
fn a_view_without_a_lit_sprite_plans_no_light() {
    let objects = vec![
        sprite("plain", [0.0; 3], SpriteRenderer::default()),
        light("torch", [0.0; 3], Light2d::default()),
    ];
    let draws = prepare(&level(objects));
    assert!(draws.lights_2d.is_none());
    assert_eq!(lanes(&draws), [[0.0; 4]]);
    assert!(!draws.groups[0].binding.lit_2d);
    // Nor does one whose Lit sprite is out of view.
    let away = sprite("away", [50.0, 0.0, 0.0], lit(0));
    let torch = light("torch", [0.0; 3], Light2d::default());
    assert!(prepare(&level(vec![away, torch])).lights_2d.is_none());
}

#[test]
fn draws_with_different_lights_share_a_batch() {
    let mut objects: Vec<_> = (0..6)
        .map(|index| sprite(&format!("s{index}"), [0.0; 3], lit(index)))
        .collect();
    objects.push(light("low", [0.0; 3], reach(0, 1)));
    objects.push(light("high", [0.0; 3], reach(4, 9)));
    objects.push(light("ambient", [0.0; 3], global([0.25, 0.5, 0.75])));
    let draws = prepare(&level(objects));
    assert_eq!(draws.groups.len(), 1, "one draw for six lit sprites");
    let layers: Vec<f32> = lanes(&draws).iter().map(|lane| lane[3]).collect();
    assert_eq!(layers, [1.0, 1.0, 0.0, 0.0, 2.0, 2.0]);
    assert!(lanes(&draws)
        .iter()
        .all(|lane| lane[..3] == [0.25, 0.5, 0.75]));
    let lights = draws.lights_2d.unwrap();
    assert_eq!(lights.layers, [0..1, 1..2]);
    // An unlit sprite between two lit ones is a draw of its own.
    let between = |order| SpriteRenderer {
        lit: order != 1,
        ..lit(order)
    };
    let objects = (0..3)
        .map(|index| sprite(&format!("s{index}"), [0.0; 3], between(index)))
        .collect();
    assert_eq!(prepare(&level(objects)).groups.len(), 3);
}

#[test]
fn past_the_limit_the_lights_that_cover_least_are_dropped() {
    let mut objects = vec![sprite("hero", [0.0; 3], lit(0))];
    for index in 0..70 {
        // The first ten are the smallest; the rest are all alike.
        let outer_radius = if index < 10 { 0.1 } else { 0.5 };
        objects.push(light(
            &format!("l{index:02}"),
            [0.0; 3],
            Light2d {
                outer_radius,
                intensity: 1.0 + index as f32 / 100.0,
                ..Light2d::default()
            },
        ));
    }
    // Neither is in the way: one is out of view, one reaches nothing drawn.
    objects.push(light("away", [90.0, 0.0, 0.0], Light2d::default()));
    objects.push(light("elsewhere", [0.0; 3], reach(5, 6)));
    let lights = prepare(&level(objects)).lights_2d.unwrap();
    assert_eq!((lights.lamps.len(), lights.dropped), (64, 6));
    let small = (lights.lamps.iter()).filter(|lamp| lamp.center_outer[3] == 0.1);
    let kept: Vec<f32> = small.map(|lamp| lamp.color[0]).collect();
    assert_eq!(kept, [1.0, 1.01, 1.02, 1.03], "the first in the Hierarchy");
}

#[test]
fn past_eight_sets_an_order_takes_the_nearest_one() {
    let mut objects = Vec::new();
    for index in 0..10 {
        objects.push(sprite(&format!("s{index}"), [0.0; 3], lit(index)));
        // Order n is reached by the lights 0 to n.
        objects.push(light(&format!("l{index}"), [0.0; 3], reach(index, 9)));
    }
    let draws = prepare(&level(objects));
    let layers: Vec<f32> = lanes(&draws).iter().map(|lane| lane[3]).collect();
    assert_eq!(layers, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 8.0, 8.0]);
    assert_eq!(draws.lights_2d.unwrap().layers.len(), MAX_LAYERS);
}

#[test]
fn a_hidden_layers_lights_light_nothing_in_that_view() {
    let mut torch = light("torch", [0.0; 3], global([1.0; 3]));
    torch.layer = 3;
    let scene = level(vec![sprite("hero", [0.0; 3], lit(0)), torch]);
    let frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
    let excluded = ["torch".to_owned()];
    let plan = |excluded_objects| {
        let draw = DrawScene {
            excluded_objects,
            ..DrawScene::from_frame(&frame)
        };
        Lanes::plan(&draw, camera(), [0].into_iter())
            .unwrap()
            .lane(0)
    };
    assert_eq!(plan(&[]), [1.0, 1.0, 1.0, 0.0]);
    assert_eq!(plan(&excluded), [0.0; 4]);
}

#[test]
fn a_light_counts_by_how_much_of_the_view_it_covers() {
    let at = |center: Vec3, outer_radius: f32| DrawLight2d {
        owner_id: "torch".into(),
        kind: Light2dKind::Point,
        color: [1.0; 3],
        inner_radius: 0.0,
        outer_radius,
        angle: 360.0,
        center,
        right: Vec3::X,
        up: Vec3::Y,
        reach: [[i32::MIN, i32::MAX]].into(),
    };
    let covered = |light: &DrawLight2d| coverage(light, camera());
    assert!((covered(&at(Vec3::ZERO, 1.0)) - 1.0).abs() < 1e-5);
    assert!((covered(&at(Vec3::ZERO, 50.0)) - 4.0).abs() < 1e-5);
    // Half of it past the right edge.
    assert!((covered(&at(Vec3::X * 2.0, 1.0)) - 0.5).abs() < 1e-5);
    assert_eq!(covered(&at(Vec3::X * 4.0, 1.0)), 0.0);
    assert_eq!(covered(&at(Vec3::Z * 9.0, 1.0)), 0.0, "behind the camera");
    // Seen from its side it is a line.
    let edge_on = DrawLight2d {
        right: Vec3::Z,
        ..at(Vec3::ZERO, 1.0)
    };
    assert_eq!(covered(&edge_on), 0.0);
    let perspective = Mat4::perspective_rh(1.0, 1.0, 0.1, 100.0);
    let across = DrawLight2d {
        up: Vec3::Z,
        ..at(Vec3::new(0.0, -1.0, 0.0), 5.0)
    };
    assert_eq!(coverage(&across, perspective), 4.0, "around the camera");
}

#[test]
fn big_views_add_light_up_at_half_size() {
    assert_eq!(light_size([1280, 720]), [1280, 720]);
    assert_eq!(light_size([320, 180]), [320, 180]);
    assert_eq!(light_size([1921, 1080]), [961, 540]);
}

/// Binding 1 is the scene's own lighting packet, and its materials leave
/// room for the light texture.
#[test]
fn the_lit_sprite_shader_reads_one_texture_beside_the_materials() {
    let source = include_str!("lit_sprites.wgsl");
    let module = wgpu::naga::front::wgsl::parse_str(source).unwrap();
    let textures = (module.global_variables.iter())
        .filter(|(_, variable)| {
            matches!(
                module.types[variable.ty].inner,
                wgpu::naga::TypeInner::Image { .. }
            )
        })
        .count();
    assert_eq!(textures, 2, "the picture and the light");
    let ibl = (module.types.iter())
        .find(|(_, ty)| ty.name.as_deref() == Some("IblUniform"))
        .unwrap();
    let wgpu::naga::TypeInner::Struct { span, .. } = ibl.1.inner else {
        panic!("a struct");
    };
    assert_eq!(span as usize, size_of::<ibl_gpu::IblUniform>());
}
