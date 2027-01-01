//! Opt-in Vulkan readback of Area Lights: the picture against a reference
//! that adds up many small points of the shape with the surface shader's own
//! response, near and far, on rough and smooth floors.
use super::tests::area;
use crate::particle_probe::Harness;
use crate::*;
use glam::DVec3;
use half::f16;
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    Ambient, AreaShape, DisplayProfile, Light, LightKind, Lighting, MaterialResponse, Object,
    OpaqueMaterial, Scene, SceneDrawFrame, Transform,
};

/// A floor's material: its response and how much of it is metal.
pub(crate) type Floor = (MaterialResponse, f32);

pub(crate) const SIZE: [u32; 2] = [240, 160];
const FOV: f32 = 50.0;
pub(crate) const EYE: Vec3 = Vec3::new(0.0, 1.6, 4.0);
pub(crate) const RECTANGLE: AreaShape = AreaShape::Rectangle {
    width: 2.0,
    height: 0.8,
};
const DISC: AreaShape = AreaShape::Disc { radius: 0.7 };

fn camera(eye: Vec3, target: Vec3) -> TransformCameraPose {
    let forward = (target - eye).normalize();
    TransformCameraPose {
        eye: eye.to_array(),
        forward: forward.to_array(),
        up: forward.cross(Vec3::Y).cross(forward).normalize().to_array(),
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: FOV,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(200.0),
        }),
    }
}

/// The floor's point under a pixel's middle.
pub(crate) fn floor_point(eye: Vec3, target: Vec3, pixel: [u32; 2]) -> Option<Vec3> {
    let forward = (target - eye).normalize();
    let right = forward.cross(Vec3::Y).normalize();
    let up = right.cross(forward);
    let half = (FOV * 0.5).to_radians().tan();
    let x =
        ((pixel[0] as f32 + 0.5) / SIZE[0] as f32 * 2.0 - 1.0) * SIZE[0] as f32 / SIZE[1] as f32;
    let y = 1.0 - (pixel[1] as f32 + 0.5) / SIZE[1] as f32 * 2.0;
    let ray = forward + right * (x * half) + up * (y * half);
    (ray.y < 0.0).then(|| eye - ray * (eye.y / ray.y))
}

pub(crate) fn room((response, metallic): Floor, lights: Vec<Light>) -> Scene {
    let mut scene = Scene::empty("area-lights");
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.sky = None;
    scene.lighting = Lighting::Authored {
        ambient: Ambient {
            color: [0.0; 3],
            intensity: 0.0,
        },
        lights: lights
            .into_iter()
            .enumerate()
            .map(|(index, light)| (format!("light-{index:02}"), light))
            .collect(),
    };
    scene.materials.insert(
        "floor".into(),
        OpaqueMaterial {
            tint: [0.6, 0.5, 0.4],
            response,
            metallic,
            ..Default::default()
        },
    );
    let mut floor = Object::cube("floor", None);
    floor.transform.translation = [0.0, -0.5, 0.0];
    floor.transform.scale = [80.0, 1.0, 80.0];
    floor.color = [1.0; 4];
    floor.material = Some("floor".into());
    scene.objects.push(floor);
    scene
}

fn target_view(harness: &Harness) -> wgpu::Texture {
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>().unwrap();
    let target = resources.views[ViewKey::Scene.index()]
        .as_ref()
        .unwrap()
        .target
        .as_ref()
        .unwrap();
    assert_eq!(target.format, HDR_COLOR);
    target.color.texture().clone()
}

/// The scene-linear picture, once every shader it draws with is ready.
fn shoot(harness: &Harness, scene: &Scene, eye: Vec3, target: Vec3) -> Vec<Vec3> {
    shoot_with(harness, scene, eye, target, &BTreeMap::new())
}

pub(crate) fn shoot_with(
    harness: &Harness,
    scene: &Scene,
    eye: Vec3,
    target: Vec3,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
) -> Vec<Vec3> {
    let frame = SceneDrawFrame::new(scene.clone(), None);
    for _ in 0..3 {
        harness.draw_from(
            &frame,
            textures,
            false,
            ShadingMode::Lit,
            camera(eye, target),
        );
    }
    let bytes = matched_sdr::read_texture(
        &harness.render.device,
        &harness.render.queue,
        &target_view(harness),
    );
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|texel| {
            Vec3::from_array(std::array::from_fn(|channel| {
                f16::from_le_bytes([texel[channel * 2], texel[channel * 2 + 1]]).to_f32()
            }))
        })
        .collect()
}

/// The surface shader's `rot_diffuse_share` in f64.
pub(crate) fn diffuse_share(nv: f64, roughness: f64) -> f64 {
    let alpha = roughness.clamp(0.08, 1.0).powi(2);
    let slant = 1.0 - nv.clamp(0.0, 1.0);
    1.0 - slant.powi(5) / (1.0 + (6.0 + 54.0 * alpha) * alpha * slant * slant)
}

/// The surface shader's `direct_response` in f64.
fn response(material: Floor, n: DVec3, view: DVec3, light: DVec3) -> DVec3 {
    let albedo = DVec3::new(0.6, 0.5, 0.4);
    let (roughness, metallic) = match material {
        (MaterialResponse::LegacyDiffuse, _) => return albedo * n.dot(light).max(0.0),
        (MaterialResponse::Dielectric { roughness }, metallic) => (roughness, f64::from(metallic)),
        (MaterialResponse::Unlit | MaterialResponse::Lit2d, _) => unreachable!(),
    };
    let (nl, nv) = (n.dot(light), n.dot(view));
    if nl <= 0.0 || nv <= 0.0 {
        return DVec3::ZERO;
    }
    let half = (view + light).normalize();
    let (nh, vh) = (n.dot(half), view.dot(half));
    let a2 = f64::from(roughness.clamp(0.08, 1.0)).powi(4);
    let d = a2 / (std::f64::consts::PI * (1.0 - nh * nh + a2 * nh * nh).powi(2));
    let lambda = nl * (nv * nv * (1.0 - a2) + a2).sqrt() + nv * (nl * nl * (1.0 - a2) + a2).sqrt();
    let f0 = DVec3::splat(0.04).lerp(albedo, metallic);
    let fresnel = f0 + (DVec3::ONE - f0) * (1.0 - vh).powi(5);
    let diffuse = albedo * (1.0 - metallic) * (DVec3::ONE - fresnel) / std::f64::consts::PI
        * diffuse_share(nv, f64::from(roughness));
    (diffuse + fresnel * (d * 0.5 / lambda)) * nl
}

/// `light` as `n * n` small points over its shape, without its range.
fn reference(light: &Light, material: Floor, point: Vec3, eye: Vec3, n: u32) -> DVec3 {
    gathered(light, point, eye, n, |view, direction| {
        response(material, DVec3::Y, view, direction)
    })
}

/// What a surface with this response to `(view, light)` directions gets
/// from the shape.
pub(crate) fn gathered(
    light: &Light,
    point: Vec3,
    eye: Vec3,
    n: u32,
    respond: impl Fn(DVec3, DVec3) -> DVec3,
) -> DVec3 {
    let LightKind::Area {
        shape, two_sided, ..
    } = &light.kind
    else {
        unreachable!()
    };
    let [right, up, axis] = super::axes(light.transform.rotation).map(|axis| axis.as_dvec3());
    let [half_width, half_height] = shape.half_size().map(f64::from);
    let center = Vec3::from(light.transform.translation).as_dvec3() - point.as_dvec3();
    let view = (eye - point).as_dvec3().normalize();
    let mut sum = DVec3::ZERO;
    for cell in 0..n * n {
        let u = (f64::from(cell % n) + 0.5) / f64::from(n);
        let v = (f64::from(cell / n) + 0.5) / f64::from(n);
        let [x, y] = match shape {
            AreaShape::Rectangle { .. } => [2.0 * u - 1.0, 2.0 * v - 1.0],
            AreaShape::Disc { .. } => {
                let (sin, cos) = (std::f64::consts::TAU * v).sin_cos();
                [u.sqrt() * cos, u.sqrt() * sin]
            }
        };
        let to = center + right * (half_width * x) + up * (half_height * y);
        let d2 = to.length_squared();
        let direction = to / d2.sqrt();
        let facing = direction.dot(axis);
        let facing = if *two_sided {
            facing.abs()
        } else {
            facing.max(0.0)
        };
        sum += respond(view, direction) * (facing / d2);
    }
    sum * f64::from(light.intensity) / f64::from(n * n)
}

pub(crate) fn placed(
    shape: AreaShape,
    translation: [f32; 3],
    rotation: [f32; 3],
    intensity: f32,
) -> Light {
    let mut light = area(shape, false, false);
    light.transform = Transform {
        translation,
        rotation,
        ..Transform::default()
    };
    light.color = [1.0; 3];
    light.intensity = intensity;
    if let LightKind::Area { range, .. } = &mut light.kind {
        *range = 10_000.0;
    }
    light
}

/// The picture's difference from the reference over a grid of floor pixels:
/// the sum of differences over the sum, and the largest over the brightest.
fn difference(image: &[Vec3], lights: &[Light], material: Floor, target: Vec3) -> [f64; 2] {
    let (mut total, mut off, mut largest, mut brightest) = (0.0_f64, 0.0, 0.0_f64, 0.0_f64);
    for y in (4..SIZE[1]).step_by(9) {
        for x in (4..SIZE[0]).step_by(11) {
            let Some(point) = floor_point(EYE, target, [x, y]).filter(|p| p.length() < 30.0) else {
                continue;
            };
            let wanted: f64 = lights
                .iter()
                .map(|light| reference(light, material, point, EYE, 120).element_sum())
                .sum();
            let drawn = f64::from(image[(y * SIZE[0] + x) as usize].element_sum());
            total += wanted;
            off += (drawn - wanted).abs();
            largest = largest.max((drawn - wanted).abs());
            brightest = brightest.max(wanted);
        }
    }
    [off / total, largest / brightest]
}

pub(crate) const TARGET: Vec3 = Vec3::new(0.0, 0.0, -1.5);

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn area_lights_match_many_points_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    eprintln!("adapter {:?}", harness.render.adapter.get_info().name);
    let tilt = 0.5;
    let mut failed = Vec::new();
    for shape in [RECTANGLE, DISC] {
        for (place, light) in [
            // Just over the floor, standing: its lower edge nearly touches.
            (
                "near",
                placed(
                    shape,
                    [0.0, 0.8, -3.0],
                    [0.0, std::f32::consts::PI, 0.0],
                    6.0,
                ),
            ),
            (
                "tilted",
                placed(
                    shape,
                    [1.0, 1.5, -3.0],
                    [tilt, std::f32::consts::PI, 0.3],
                    6.0,
                ),
            ),
            (
                "far",
                placed(
                    shape,
                    [0.0, 9.0, -12.0],
                    [-0.6, std::f32::consts::PI, 0.0],
                    16.0,
                ),
            ),
        ] {
            for material in [
                (MaterialResponse::LegacyDiffuse, 0.0),
                (MaterialResponse::Dielectric { roughness: 1.0 }, 0.0),
                (MaterialResponse::Dielectric { roughness: 0.5 }, 0.0),
                (MaterialResponse::Dielectric { roughness: 0.15 }, 0.0),
                (MaterialResponse::Dielectric { roughness: 0.6 }, 1.0),
                (MaterialResponse::Dielectric { roughness: 0.3 }, 1.0),
            ] {
                let image = shoot(&harness, &room(material, vec![light.clone()]), EYE, TARGET);
                let [mean, largest] =
                    difference(&image, std::slice::from_ref(&light), material, TARGET);
                eprintln!(
                    "GPU probe: {shape:?} {place} {material:?}: mean difference {:.2}%, largest {:.2}% of the brightest",
                    mean * 100.0,
                    largest * 100.0,
                );
                // Diffuse light is exact. A highlight is worst on a half-rough
                // metal the light stands on.
                let limit = match material {
                    (MaterialResponse::LegacyDiffuse, _) => 0.002,
                    (_, metallic) if metallic > 0.5 && place == "near" => 0.11,
                    _ => 0.06,
                };
                if mean >= limit {
                    failed.push(format!("{shape:?} {place} {material:?}: {mean}"));
                }
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Facing the camera from over the floor, tipped down.
fn window(shape: AreaShape) -> Light {
    let back = [-0.4, std::f32::consts::PI, 0.0];
    placed(shape, [0.0, 1.2, -3.0], back, 6.0)
}

pub(crate) const MATTE: Floor = (MaterialResponse::Dielectric { roughness: 0.8 }, 0.0);

fn floor_light(image: &[Vec3], rows: std::ops::Range<u32>) -> f32 {
    rows.map(|y| {
        let row = (y * SIZE[0]) as usize;
        let row = &image[row..row + SIZE[0] as usize];
        row.iter().map(|color| color.element_sum()).sum::<f32>()
    })
    .sum()
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn an_area_light_has_a_dark_back_unless_it_is_two_sided_gpu_probe() {
    let harness = Harness::new(SIZE, 4);
    for shape in [RECTANGLE, DISC] {
        let mut light = placed(shape, [0.0, 1.0, -3.0], [0.0; 3], 6.0);
        // It shines along -Z, away from the camera.
        let image = shoot(&harness, &room(MATTE, vec![light.clone()]), EYE, TARGET);
        let mut behind = 0;
        for y in 0..SIZE[1] {
            for x in 0..SIZE[0] {
                let Some(point) = floor_point(EYE, TARGET, [x, y]) else {
                    continue;
                };
                let lit = image[(y * SIZE[0] + x) as usize].element_sum();
                if point.z > -2.98 {
                    behind += 1;
                    assert_eq!(lit, 0.0, "{shape:?} lights {point} behind it");
                }
            }
        }
        assert!(behind > 5_000, "{behind}");
        if let LightKind::Area { two_sided, .. } = &mut light.kind {
            *two_sided = true;
        }
        let image = shoot(&harness, &room(MATTE, vec![light.clone()]), EYE, TARGET);
        let [mean, _] = difference(&image, &[light], MATTE, TARGET);
        eprintln!(
            "GPU probe: two-sided {shape:?}: mean difference {:.2}%",
            mean * 100.0
        );
        assert!(mean < 0.06, "{mean}");
    }
}

/// A small one far away is the Point Light of its intensity, one near is
/// not a hole, and a thin one stays right. The bake's own formula, which the
/// baked bounce starts from, gives what the picture shows.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn small_thin_and_baked_area_lights_agree_with_the_picture_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let place = [0.0, 14.0, -6.0];
    let small = placed(
        AreaShape::Disc { radius: 0.05 },
        place,
        [-1.2, std::f32::consts::PI, 0.0],
        16.0,
    );
    let mut point = Light::point(None);
    point.transform.translation = place;
    point.color = [1.0; 3];
    point.intensity = 16.0;
    if let LightKind::Point { range, .. } = &mut point.kind {
        *range = 10_000.0;
    }
    let area = shoot(&harness, &room(MATTE, vec![small]), EYE, TARGET);
    let round = shoot(&harness, &room(MATTE, vec![point]), EYE, TARGET);
    // Under the light, where the cosine of a one-sided light is near one.
    let ratio = floor_light(&area, 60..100) / floor_light(&round, 60..100);
    eprintln!("GPU probe: small disc over a point light: {ratio:.3}");
    assert!((0.95..=1.01).contains(&ratio), "{ratio}");

    let legacy = (MaterialResponse::LegacyDiffuse, 0.0);
    for shape in [
        RECTANGLE,
        DISC,
        AreaShape::Rectangle {
            width: 12.0,
            height: 0.02,
        },
    ] {
        let light = window(shape);
        for material in [
            legacy,
            (MaterialResponse::Dielectric { roughness: 0.3 }, 0.0),
        ] {
            let image = shoot(&harness, &room(material, vec![light.clone()]), EYE, TARGET);
            let [mean, largest] =
                difference(&image, std::slice::from_ref(&light), material, TARGET);
            eprintln!(
                "GPU probe: {shape:?} {material:?}: mean {:.2}%, largest {:.2}%",
                mean * 100.0,
                largest * 100.0
            );
            assert!(mean < 0.06, "{shape:?} {material:?}: {mean}");
        }
        let image = shoot(&harness, &room(legacy, vec![light.clone()]), EYE, TARGET);
        let [right, up, axis] = super::axes(light.transform.rotation);
        let baked = crate::bake_area_light::AreaLight {
            center: light.transform.translation.into(),
            right,
            up,
            axis,
            half_size: shape.half_size(),
            sides: super::sides(&shape),
            two_sided: false,
            radiance: Vec3::splat(light.intensity / shape.area()),
            inverse_range_sq: 1e-8,
        };
        for pixel in [[120, 60], [40, 90], [200, 130], [120, 150]] {
            let floor = floor_point(EYE, TARGET, pixel).unwrap();
            let drawn = image[(pixel[1] * SIZE[0] + pixel[0]) as usize].x / 0.6;
            let bake = baked.arriving(floor, Vec3::Y, [0.5; 2], |_| true).x;
            assert!(
                (drawn - bake).abs() < 0.01 * bake.max(0.01),
                "{shape:?} at {floor}: drawn {drawn}, baked {bake}"
            );
        }
    }
}

/// A blocker between the light and the floor takes light from under it, and
/// Legacy SDR and 4 samples draw the light too.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn an_area_light_casts_a_shadow_from_its_middle_gpu_probe() {
    let harness = Harness::new(SIZE, 4);
    for two_sided in [false, true] {
        let mut light = placed(
            AreaShape::Rectangle {
                width: 0.4,
                height: 0.4,
            },
            [0.0, 3.0, -2.0],
            [-std::f32::consts::FRAC_PI_2, 0.0, 0.0],
            8.0,
        );
        let blocked = |light: &Light| {
            let mut scene = room(MATTE, vec![light.clone()]);
            let mut slab = Object::cube("slab", None);
            slab.transform.translation = [0.0, 1.5, -2.0];
            slab.transform.scale = [1.0, 0.1, 1.0];
            slab.material = Some("floor".into());
            scene.objects.push(slab);
            shoot(&harness, &scene, EYE, TARGET)
        };
        // The floor under the slab's middle, seen below it.
        let right = Vec3::X;
        let forward = (TARGET - EYE).normalize();
        let up = right.cross(forward);
        let to = Vec3::new(0.0, 0.0, -2.0) - EYE;
        let half = (FOV * 0.5).to_radians().tan();
        let y = to.dot(up) / to.dot(forward) / half;
        let pixel = [120, ((1.0 - y) * 0.5 * SIZE[1] as f32) as u32];
        let at = |image: &[Vec3]| image[(pixel[1] * SIZE[0] + pixel[0]) as usize].element_sum();
        let beside = |image: &[Vec3]| image[(pixel[1] * SIZE[0] + 40) as usize].element_sum();
        let LightKind::Area {
            two_sided: both,
            shadow,
            ..
        } = &mut light.kind
        else {
            unreachable!()
        };
        *both = two_sided;
        shadow.enabled = false;
        let open = blocked(&light);
        if let LightKind::Area { shadow, .. } = &mut light.kind {
            shadow.enabled = true;
        }
        let shaded = blocked(&light);
        eprintln!(
            "GPU probe: two-sided {two_sided}: under the slab {} open, {} shaded; beside {} and {}",
            at(&open),
            at(&shaded),
            beside(&open),
            beside(&shaded)
        );
        assert!(at(&open) > 0.05, "{}", at(&open));
        assert_eq!(at(&shaded), 0.0);
        assert!((beside(&open) - beside(&shaded)).abs() < 0.02 * beside(&open));
    }
}

/// A light beside a floor does not shade the floor with itself: the picture
/// with its shadow on is the one with it off.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn an_area_light_leaves_open_ground_clean_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    for two_sided in [false, true] {
        for turn in [0.0, 0.4, 1.3] {
            let shape = AreaShape::Rectangle {
                width: 2.0,
                height: 1.3,
            };
            let turned = [0.0, std::f32::consts::PI + turn, 0.0];
            let draw = |enabled: bool, softness: f32| {
                let mut light = placed(shape, [0.5, 1.65, -4.0], turned, 8.0);
                if let LightKind::Area {
                    two_sided: both,
                    shadow,
                    ..
                } = &mut light.kind
                {
                    *both = two_sided;
                    shadow.enabled = enabled;
                    shadow.softness = softness;
                }
                shoot(&harness, &room(MATTE, vec![light]), EYE, TARGET)
            };
            let open = draw(false, 0.0);
            for softness in [0.0, 0.5] {
                let shaded = draw(true, softness);
                let (mut darker, mut lit, mut worst) = (0, 0, 0.0_f32);
                for (open, shaded) in open.iter().zip(&shaded) {
                    let (open, shaded) = (open.element_sum(), shaded.element_sum());
                    if open > 0.02 {
                        lit += 1;
                        worst = worst.max(1.0 - shaded / open);
                        darker += usize::from(shaded < 0.98 * open);
                    }
                }
                eprintln!(
                    "GPU probe: two-sided {two_sided}, turned {turn}, softness {softness}: \
                     {darker} of {lit} pixels darker, at most {worst:.3}"
                );
                assert!(lit > 5_000);
                assert!(darker * 200 < lit, "{darker} of {lit}");
            }
        }
    }
}
