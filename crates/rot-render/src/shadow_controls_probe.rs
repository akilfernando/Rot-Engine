//! Opt-in Vulkan readback through the runtime viewport, from component
//! scenes: Cast Shadows per renderer, Shadow Distance and Softness.
use super::particle_probe::Harness;
use super::*;
use rot_scene::component_scene::{
    CameraClip, Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
    TransformCameraPose, TransformProjection,
};
use rot_scene::{CastShadows, Light, LightKind, Primitive, Session, SunShadow, Transform};

const SIZE: [u32; 2] = [640, 400];
const FOV_DEGREES: f32 = 60.0;

pub(super) fn node(
    id: &str,
    transform: Transform,
    components: Vec<ComponentInstance>,
) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        parent: None,
        transform,
        enabled: true,
        components,
    }
}

pub(super) fn at(translation: [f32; 3], scale: [f32; 3]) -> Transform {
    Transform {
        translation,
        scale,
        ..Transform::default()
    }
}

pub(super) fn renderer(
    id: &str,
    geometry: Geometry,
    tint: [f32; 4],
    cast_shadows: CastShadows,
) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::MeshRenderer {
            geometry,
            tint,
            material: None,
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            cast_shadows,
            is_static: false,
        },
    }
}

/// A floor of the built-in Plane, `size` metres across.
pub(super) fn floor(size: [f32; 2], center: [f32; 2]) -> ObjectNode {
    node(
        "floor",
        at(
            [center[0], 0.0, center[1]],
            [size[0] / 10.0, 1.0, size[1] / 10.0],
        ),
        vec![renderer(
            "floor-mesh",
            Geometry::Primitive {
                shape: Primitive::Plane,
            },
            [0.8, 0.8, 0.8, 1.0],
            CastShadows::On,
        )],
    )
}

/// The Basic 3D sun: toward the light is (0.4, 0.8, 0.6), normalized.
pub(super) fn sun(shadow: SunShadow) -> ObjectNode {
    let light = Light::directional(None);
    node(
        "sun",
        light.transform.clone(),
        vec![ComponentInstance {
            id: "sun-light".into(),
            enabled: true,
            kind: Component::Light {
                color: [1.0; 3],
                intensity: 1.5,
                kind: LightKind::Directional { shadow },
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            },
        }],
    )
}

pub(super) fn scene(objects: Vec<ObjectNode>) -> ComponentScene {
    scene_within(objects, None)
}

pub(super) fn scene_within(
    objects: Vec<ObjectNode>,
    shadow_distance: Option<f32>,
) -> ComponentScene {
    let mut scene = ComponentScene::from_legacy(
        &Session::new(rot_scene::Scene::empty("shadow-controls")).unwrap(),
    )
    .unwrap();
    scene.display = rot_scene::DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.ambient = Some(rot_scene::Ambient {
        color: [1.0; 3],
        intensity: 0.1,
    });
    scene.objects = objects;
    scene.shadow_distance = shadow_distance;
    scene
}

#[derive(Clone, Copy)]
pub(super) struct View {
    pub eye: Vec3,
    pub target: Vec3,
}

impl View {
    fn pose(self) -> TransformCameraPose {
        let forward = (self.target - self.eye).normalize();
        let up = forward.cross(Vec3::Y).cross(forward).normalize();
        TransformCameraPose {
            eye: self.eye.to_array(),
            forward: forward.to_array(),
            up: up.to_array(),
            projection: TransformProjection::Perspective {
                vertical_fov_degrees: FOV_DEGREES,
            },
            aspect_ratio: None,
            clip: Some(CameraClip {
                near: 0.1,
                far: Some(200.0),
            }),
        }
    }

    fn view_projection(self) -> Mat4 {
        Mat4::perspective_rh(
            FOV_DEGREES.to_radians(),
            SIZE[0] as f32 / SIZE[1] as f32,
            0.1,
            200.0,
        ) * Mat4::look_at_rh(self.eye, self.target, Vec3::Y)
    }

    pub fn pixel_of(self, world: Vec3) -> Option<(usize, usize)> {
        let ndc = self.view_projection().project_point3(world);
        if ndc.x.abs() > 0.97 || ndc.y.abs() > 0.97 || !(0.0..=1.0).contains(&ndc.z) {
            return None;
        }
        Some((
            ((ndc.x * 0.5 + 0.5) * SIZE[0] as f32) as usize,
            ((0.5 - ndc.y * 0.5) * SIZE[1] as f32) as usize,
        ))
    }
}

pub(super) struct Shot {
    pub image: Vec<u8>,
    pub view: View,
    pub shadow_draw_calls: usize,
}

impl Shot {
    /// Red, green and blue at a pixel, as integers.
    pub fn rgb_at(&self, (x, y): (usize, usize)) -> [i32; 3] {
        let index = (y * SIZE[0] as usize + x) * 4;
        [0, 1, 2].map(|channel| i32::from(self.image[index + channel]))
    }

    /// The sum of red, green and blue averaged over 3x3 pixels.
    pub fn brightness(&self, world: Vec3) -> i32 {
        let (x, y) = self.view.pixel_of(world).expect("point in view");
        let mut sum = 0;
        for dy in 0..3 {
            for dx in 0..3 {
                sum += self.rgb_at((x + dx - 1, y + dy - 1)).iter().sum::<i32>();
            }
        }
        sum / 9
    }
}

pub(super) fn harness() -> Harness {
    Harness::new(SIZE, 1)
}

pub(super) fn shoot(harness: &Harness, scene: &ComponentScene, view: View) -> Shot {
    let frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
    shoot_frame(harness, &frame, view)
}

/// [`shoot`] for a frame made by the caller.
pub(super) fn shoot_frame(
    harness: &Harness,
    frame: &rot_scene::SceneDrawFrame,
    view: View,
) -> Shot {
    let textures = BTreeMap::new();
    // The first frames build the shaders and shadow maps; read a later one.
    harness.draw_from(frame, &textures, false, ShadingMode::Lit, view.pose());
    while harness
        .render
        .renderer
        .write()
        .callback_resources
        .get_mut::<Resources>()
        .unwrap()
        .surface_banks
        .finish_pending()
    {}
    harness.draw_from(frame, &textures, false, ShadingMode::Lit, view.pose());
    let image = harness.draw_from(frame, &textures, true, ShadingMode::Lit, view.pose());
    let shadow_draw_calls = view_metrics(&harness.render, ViewKey::Scene)
        .unwrap()
        .lock()
        .unwrap()
        .shadow_draw_calls;
    Shot {
        image,
        view,
        shadow_draw_calls,
    }
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn cast_shadows_gpu_probe() {
    let harness = harness();
    let view = View {
        eye: Vec3::new(0.0, 0.5 + 7.0 * 0.35_f32.sin(), 7.0 * 0.35_f32.cos()),
        target: Vec3::new(0.0, 0.5, 0.0),
    };
    let red = [1.0, 0.15, 0.15, 1.0];
    let shot = |mode: CastShadows, shadows: bool| {
        let cube = node(
            "cube",
            at([0.0, 0.5, 0.0], [1.0; 3]),
            vec![renderer("cube-mesh", Geometry::Cube, red, mode)],
        );
        let shadow = SunShadow {
            enabled: shadows,
            ..SunShadow::default()
        };
        shoot(
            &harness,
            &scene(vec![sun(shadow), floor([40.0, 40.0], [0.0, 0.0]), cube]),
            view,
        )
    };
    // Left of the cube's base, inside its shadow: the sun casts toward -X, -Z.
    let beside = Vec3::new(-0.62, 0.0, 0.0);
    let top = Vec3::new(0.0, 1.0, 0.1);
    let unshadowed = shot(CastShadows::On, false);
    let on = shot(CastShadows::On, true);
    let off = shot(CastShadows::Off, true);
    let only = shot(CastShadows::ShadowsOnly, true);
    let [lit, dark, off_value, only_value] =
        [&unshadowed, &on, &off, &only].map(|shot| shot.brightness(beside));
    let redness = |shot: &Shot| {
        let [r, g, _] = shot.rgb_at(shot.view.pixel_of(top).unwrap());
        r - g
    };
    eprintln!(
        "GPU probe: Cast Shadows floor beside the cube: no shadow {lit}, On {dark}, Off {off_value}, Shadows Only {only_value}; \
         cube top red minus green: On {}, Shadows Only {}; shadow draws: On {}, Off {}, Shadows Only {}",
        redness(&on),
        redness(&only),
        on.shadow_draw_calls,
        off.shadow_draw_calls,
        only.shadow_draw_calls,
    );
    assert!(lit - dark >= 40, "On must shade the floor: {lit} vs {dark}");
    assert!(
        (off_value - lit).abs() <= 6,
        "Off must leave the floor lit: {off_value} vs {lit}"
    );
    assert!(
        (only_value - dark).abs() <= 6,
        "Shadows Only must still shade the floor: {only_value} vs {dark}"
    );
    assert!(redness(&on) >= 60, "the cube is drawn with On");
    assert!(
        redness(&only) <= 10,
        "Shadows Only must not draw the cube: {}",
        redness(&only)
    );
    assert!(redness(&off) >= 60, "the cube is drawn with Off");
    assert!(
        off.shadow_draw_calls < on.shadow_draw_calls,
        "shadow draws must fall when the cube stops casting: {} vs {}",
        off.shadow_draw_calls,
        on.shadow_draw_calls
    );
    assert_eq!(only.shadow_draw_calls, on.shadow_draw_calls);
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn shadow_distance_gpu_probe() {
    let harness = harness();
    // Looking down a long floor: a cube 20 m ahead of the camera.
    let view = View {
        eye: Vec3::new(0.0, 3.0, 4.0),
        target: Vec3::new(0.0, 0.0, -16.0),
    };
    let cube_at = Vec3::new(0.0, 0.5, -16.0);
    let beside = Vec3::new(-0.62, 0.0, -16.0);
    let near_beside = Vec3::new(-0.62, 0.0, -1.0);
    let shot = |distance: Option<f32>| {
        let cube = |id: &str, at_z: f32| {
            node(
                id,
                at([0.0, 0.5, at_z], [1.0; 3]),
                vec![renderer(
                    &format!("{id}-mesh"),
                    Geometry::Cube,
                    [0.9, 0.9, 0.9, 1.0],
                    CastShadows::On,
                )],
            )
        };
        let shadow = SunShadow {
            enabled: true,
            ..SunShadow::default()
        };
        shoot(
            &harness,
            &scene_within(
                vec![
                    sun(shadow),
                    floor([40.0, 80.0], [0.0, -20.0]),
                    cube("far", cube_at.z),
                    cube("near", -1.0),
                ],
                distance,
            ),
            view,
        )
    };
    let lit = {
        let shadow = SunShadow::default();
        shoot(
            &harness,
            &scene_within(vec![sun(shadow), floor([40.0, 80.0], [0.0, -20.0])], None),
            view,
        )
    };
    let automatic = shot(None);
    let ten = shot(Some(10.0));
    let depth = (beside - view.eye).dot((view.target - view.eye).normalize());
    let [open, auto_far, ten_far] = [&lit, &automatic, &ten].map(|shot| shot.brightness(beside));
    let [auto_near, ten_near] = [&automatic, &ten].map(|shot| shot.brightness(near_beside));
    eprintln!(
        "GPU probe: Shadow Distance floor beside a cube {depth:.1} m away: unshadowed {open}, automatic {auto_far}, 10 m {ten_far}; \
         beside a cube 5 m away: unshadowed {}, automatic {auto_near}, 10 m {ten_near}",
        lit.brightness(near_beside)
    );
    assert!(depth > 19.0);
    assert!(
        open - auto_far >= 40,
        "automatic shades the far floor: {open} vs {auto_far}"
    );
    assert!(
        (ten_far - open).abs() <= 6,
        "10 m leaves the far floor lit: {ten_far} vs {open}"
    );
    assert!(
        lit.brightness(near_beside) - ten_near >= 40,
        "10 m still shades the near floor: {ten_near}"
    );
}

/// Screen pixels across the shadow edge where the floor is between 10% and
/// 90% of the way from shadowed to lit, along a line crossing the edge.
fn edge_width(shot: &Shot, from: Vec3, to: Vec3) -> f32 {
    let samples: Vec<_> = (0..=400)
        .map(|step| {
            let point = from.lerp(to, step as f32 / 400.0);
            let pixel = shot.view.pixel_of(point).expect("edge in view");
            (pixel, shot.rgb_at(pixel).iter().sum::<i32>())
        })
        .collect();
    let lit = samples.first().unwrap().1;
    let dark = samples.last().unwrap().1;
    let range = (lit - dark) as f32;
    let inside: Vec<_> = samples
        .iter()
        .filter(|(_, value)| (0.1..=0.9).contains(&((*value - dark) as f32 / range)))
        .map(|(pixel, _)| *pixel)
        .collect();
    let (Some(first), Some(last)) = (inside.first(), inside.last()) else {
        return 0.0;
    };
    let dx = first.0 as f32 - last.0 as f32;
    let dy = first.1 as f32 - last.1 as f32;
    (dx * dx + dy * dy).sqrt() + 1.0
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn shadow_softness_gpu_probe() {
    let harness = harness();
    let view = View {
        eye: Vec3::new(0.0, 0.5 + 7.0 * 0.35_f32.sin(), 7.0 * 0.35_f32.cos()),
        target: Vec3::new(0.0, 0.5, 0.0),
    };
    // Close to the edge, so a shadow texel spans several pixels.
    let close = View {
        eye: Vec3::new(-1.0, 1.5, 0.5),
        target: Vec3::new(-1.0, 0.0, -1.0),
    };
    let shot = |softness: f32, view: View| {
        let cube = node(
            "cube",
            at([0.0, 0.5, 0.0], [1.0; 3]),
            vec![renderer(
                "cube-mesh",
                Geometry::Cube,
                [0.9, 0.9, 0.9, 1.0],
                CastShadows::On,
            )],
        );
        let shadow = SunShadow {
            enabled: true,
            softness,
            ..SunShadow::default()
        };
        shoot(
            &harness,
            &scene(vec![sun(shadow), floor([40.0, 40.0], [0.0, 0.0]), cube]),
            view,
        )
    };
    // Across the shadow's left edge, which runs along Z at x = -1 behind
    // the cube: lit floor at the start, shadow at the end.
    let from = Vec3::new(-1.5, 0.0, -1.0);
    let to = Vec3::new(-0.6, 0.0, -1.0);
    let [sharp_width, soft_width] =
        [0.0, 1.0].map(|softness| edge_width(&shot(softness, close), from, to));
    let beside = Vec3::new(-0.62, 0.0, 0.0);
    let [sharp_base, soft_base] =
        [0.0, 1.0].map(|softness| shot(softness, view).brightness(beside));
    eprintln!(
        "GPU probe: Softness edge width in pixels: 0 -> {sharp_width:.1}, 1 -> {soft_width:.1}; \
         floor at the cube's base: 0 -> {sharp_base}, 1 -> {soft_base}"
    );
    assert!(
        soft_width >= sharp_width * 2.0,
        "Softness 1 must widen the edge: {sharp_width} vs {soft_width}"
    );
    assert!(
        (soft_base - sharp_base).abs() <= 12,
        "no light leaks at the cube's base: {sharp_base} vs {soft_base}"
    );
}
