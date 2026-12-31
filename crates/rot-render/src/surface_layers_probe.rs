//! Opt-in Vulkan readback of height maps and coats against values worked
//! out on the CPU: where a view ray meets the height map, and what a coated
//! floor gives back from a sun, a point, an area light and a reflection.
use crate::light_shapes::probe::{
    diffuse_share, floor_point, gathered, placed, room, EYE, RECTANGLE, SIZE, TARGET,
};
use crate::particle_probe::Harness;
use crate::*;
use glam::{DVec2, DVec3};
use half::f16;
use rot_assets::{Texture, TextureRole, TextureSourceFormat};
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    Ambient, DisplayProfile, Light, LightKind, Lighting, MaterialResponse, Object, OpaqueMaterial,
    Primitive, Scene, SceneDrawFrame, Sky,
};

type Textures = BTreeMap<String, Arc<Texture>>;

/// A picture of `size` texels a side, row 0 at the top.
pub(super) fn picture(
    role: TextureRole,
    size: u16,
    texel: impl Fn(u16, u16) -> [u8; 3],
) -> Arc<Texture> {
    let [low, high] = size.to_le_bytes();
    let mut tga = vec![
        0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, low, high, low, high, 32, 0x28,
    ];
    for y in 0..size {
        for x in 0..size {
            let [r, g, b] = texel(x, y);
            tga.extend([b, g, r, 255]);
        }
    }
    Arc::new(rot_assets::decode_texture_source(TextureSourceFormat::Tga, &tga, role).unwrap())
}

/// The scene-linear picture once every shader it draws with is compiled.
fn shoot(
    harness: &Harness,
    scene: &Scene,
    textures: &Textures,
    pose: TransformCameraPose,
) -> Vec<Vec3> {
    for material in scene.materials.values() {
        material.validate().unwrap();
    }
    let frame = SceneDrawFrame::new(scene.clone(), None);
    let draw = || harness.draw_from(&frame, textures, false, ShadingMode::Lit, pose);
    draw();
    {
        let mut renderer = harness.render.renderer.write();
        let resources = renderer.callback_resources.get_mut::<Resources>().unwrap();
        resources.surface_banks.finish_pending();
        resources.shadow_masks.finish_pending();
    }
    draw();
    draw();
    let target = {
        let renderer = harness.render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        assert!(!resources.surface_banks.pending());
        let view = resources.views[ViewKey::Scene.index()].as_ref().unwrap();
        let target = view.target.as_ref().unwrap();
        assert_eq!(target.format, HDR_COLOR);
        target.color.texture().clone()
    };
    matched_sdr::read_texture(&harness.render.device, &harness.render.queue, &target)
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

fn harness() -> Harness {
    let harness = Harness::new(SIZE, 1);
    eprintln!("adapter {:?}", harness.render.adapter.get_info().name);
    harness
}

/// A camera `angle` degrees off straight above the origin, turned aside.
#[derive(Clone, Copy)]
struct Eye {
    angle: f32,
    distance: f32,
    /// Metres an orthographic view shows from top to bottom.
    orthographic: Option<f32>,
}

impl Eye {
    fn position(self) -> Vec3 {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        Vec3::new(sin * 0.6, cos, sin * 0.8) * self.distance
    }

    fn pose(self) -> TransformCameraPose {
        let eye = self.position();
        let forward = -eye.normalize();
        TransformCameraPose {
            eye: eye.to_array(),
            forward: forward.to_array(),
            up: forward.cross(Vec3::Y).cross(forward).normalize().to_array(),
            projection: match self.orthographic {
                Some(vertical_size) => TransformProjection::Orthographic { vertical_size },
                None => TransformProjection::Perspective {
                    vertical_fov_degrees: 50.0,
                },
            },
            aspect_ratio: None,
            clip: Some(CameraClip {
                near: 0.05,
                far: Some(200.0),
            }),
        }
    }

    /// From a point toward the camera.
    fn view(self, point: Vec3) -> DVec3 {
        match self.orthographic {
            Some(_) => self.position().as_dvec3().normalize(),
            None => (self.position() - point).as_dvec3().normalize(),
        }
    }
}

/// The built-in Plane, 10 metres a side in XZ, with one material.
fn panel(material: OpaqueMaterial, scale: [f32; 3]) -> Scene {
    let mut scene = Scene::empty("height");
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.sky = None;
    scene.lighting = Lighting::Authored {
        ambient: Ambient {
            color: [0.0; 3],
            intensity: 0.0,
        },
        lights: BTreeMap::new(),
    };
    scene.materials.insert("panel".into(), material);
    let mut plane = Object::procedural("panel", None, Some(Primitive::Plane));
    plane.transform.scale = scale;
    plane.material = Some("panel".into());
    plane.color = [1.0; 4];
    scene.objects.push(plane);
    scene
}

/// The texture coordinate the panel shows at a world point, from the
/// mesh's own vertices.
fn panel_uv(point: DVec3, scale: [f32; 3], tiling: [f32; 2]) -> DVec2 {
    let mesh = builtin_mesh(Primitive::Plane);
    let uvs = mesh.texcoords.as_ref().unwrap();
    let corner = |x: f32, z: f32| {
        let index = mesh
            .vertices
            .iter()
            .position(|vertex| {
                (vertex.position[0] - x).abs() < 1e-3 && (vertex.position[2] - z).abs() < 1e-3
            })
            .unwrap();
        DVec2::new(f64::from(uvs[index][0]), 1.0 - f64::from(uvs[index][1]))
    };
    let origin = corner(-5.0, -5.0);
    let local = point / Vec3::from(scale).as_dvec3();
    let uv = origin
        + (corner(5.0, -5.0) - origin) * ((local.x + 5.0) / 10.0)
        + (corner(-5.0, 5.0) - origin) * ((local.z + 5.0) / 10.0);
    uv * DVec2::new(f64::from(tiling[0]), f64::from(tiling[1]))
}

const TEXELS: u16 = 64;

/// Rounded bumps, no two the same height along either axis.
pub(super) fn bumps(x: u16, y: u16) -> [u8; 3] {
    let turn = |value: u16, times: f64| {
        (f64::from(value) / f64::from(TEXELS) * std::f64::consts::TAU * times).sin()
    };
    let height = 0.5 + 0.3 * turn(x, 3.0) * turn(y, 2.0) + 0.2 * turn(x + y, 1.0);
    [(height * 255.0).round() as u8, 0, 90]
}

/// The bumps as the sampler reads them: four texels blended, repeating.
fn height_at(uv: DVec2) -> f64 {
    let at = uv * f64::from(TEXELS) - 0.5;
    let low = at.floor();
    let part = at - low;
    let texel = |x: f64, y: f64| {
        let wrap = |value: f64| value.rem_euclid(f64::from(TEXELS)) as u16;
        f64::from(bumps(wrap(low.x + x), wrap(low.y + y))[0]) / 255.0
    };
    let top = texel(0.0, 0.0) * (1.0 - part.x) + texel(1.0, 0.0) * part.x;
    let bottom = texel(0.0, 1.0) * (1.0 - part.x) + texel(1.0, 1.0) * part.x;
    top * (1.0 - part.y) + bottom * part.y
}

/// Where the view ray through `point` meets the height map, as the point of
/// the flat surface above it.
fn met(point: DVec3, view: DVec3, height: f64, uv: impl Fn(DVec3) -> DVec2) -> DVec3 {
    let slide = (DVec3::Y * view.y - view) * (height / view.y);
    const STEPS: u32 = 4000;
    (0..=STEPS)
        .map(|step| f64::from(step) / f64::from(STEPS))
        .find(|along| 1.0 - height_at(uv(point + slide * *along)) <= *along)
        .map(|along| point + slide * along)
        .unwrap()
}

/// Shows each pixel's own texture coordinate.
fn showing_uv(height: f32, tiling: [f32; 2]) -> OpaqueMaterial {
    OpaqueMaterial {
        response: MaterialResponse::Unlit,
        double_sided: true,
        surface_shader: Some(
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return vec3<f32>(fract(uv), 0.0); }"
                .into(),
        ),
        height_texture: (height > 0.0).then(|| "bumps".into()),
        height,
        uv_tiling: tiling,
        ..Default::default()
    }
}

/// The height map moves the texture where the view ray meets it: at two
/// angles, with mirrored UVs and on an unevenly scaled object.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn height_map_shift_matches_the_cpu_gpu_probe() {
    let harness = harness();
    let textures = Textures::from([("bumps".into(), picture(TextureRole::Data, TEXELS, bumps))]);
    const HEIGHT: f32 = 0.15;
    for (name, angle, scale, tiling) in [
        ("30 degrees", 30.0, [0.2, 1.0, 0.2], [1.0, 1.0]),
        ("60 degrees", 60.0, [0.2, 1.0, 0.2], [1.0, 1.0]),
        ("mirrored UV", 60.0, [0.2, 1.0, 0.2], [-1.0, 1.0]),
        ("uneven scale", 60.0, [0.2, 3.0, 0.35], [1.0, 1.0]),
    ] {
        let eye = Eye {
            angle,
            distance: 1.3,
            orthographic: None,
        };
        let flat = shoot(
            &harness,
            &panel(showing_uv(0.0, tiling), scale),
            &textures,
            eye.pose(),
        );
        let drawn = shoot(
            &harness,
            &panel(showing_uv(HEIGHT, tiling), scale),
            &textures,
            eye.pose(),
        );
        // The shorter way between two coordinates that repeat.
        let apart = |a: Vec3, b: DVec2| {
            let away = (DVec2::new(f64::from(a.x), f64::from(a.y)) - b).rem_euclid(DVec2::ONE);
            away.min(DVec2::ONE - away).length()
        };
        let (mut off, mut moved, mut plain) = (Vec::new(), Vec::new(), 0.0_f64);
        for y in (3..SIZE[1]).step_by(5) {
            for x in (3..SIZE[0]).step_by(5) {
                let Some(point) = floor_point(eye.position(), Vec3::ZERO, [x, y]) else {
                    continue;
                };
                let half = Vec3::from(scale).abs() * 5.0;
                if point.x.abs() > half.x - 0.05 || point.z.abs() > half.z - 0.05 {
                    continue;
                }
                let index = (y * SIZE[0] + x) as usize;
                let point = point.as_dvec3();
                let uv = |point: DVec3| panel_uv(point, scale, tiling);
                plain = plain.max(apart(flat[index], uv(point)));
                let hit = met(point, eye.view(point.as_vec3()), f64::from(HEIGHT), uv);
                off.push(apart(drawn[index], uv(hit)));
                moved.push(uv(hit).distance(uv(point)));
            }
        }
        off.sort_by(f64::total_cmp);
        let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
        let (mean_off, mean_moved) = (mean(&off), mean(&moved));
        let ninetieth = off[off.len() * 9 / 10];
        eprintln!(
            "GPU probe: {name}: {} pixels move {mean_moved:.4} of the texture; {mean_off:.5} off on average, 90% under {ninetieth:.5}; flat {plain:.5}",
            off.len()
        );
        assert!(off.len() > 500, "{name}: {}", off.len());
        assert!(plain < 0.003, "{name}: the flat mapping is {plain} off");
        assert!(mean_moved > 0.02, "{name}: {mean_moved}");
        assert!(mean_off < mean_moved * 0.06, "{name}: {mean_off}");
        assert!(ninetieth < mean_moved * 0.12, "{name}: {ninetieth}");
    }
}

/// Every map and its mips move together: a black height map in a view with
/// one direction is the plain material with its UV Offset moved.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn height_map_moves_every_map_together_gpu_probe() {
    let harness = harness();
    let wave = |x: u16, y: u16, times: f64, phase: f64| {
        let at = (f64::from(x) * times + f64::from(y)) / 64.0 * std::f64::consts::TAU + phase;
        (127.5 + 120.0 * at.sin()).round() as u8
    };
    let gray = |times: f64, phase: f64| move |x: u16, y: u16| [wave(x, y, times, phase); 3];
    let textures = Textures::from([
        (
            "base".into(),
            picture(TextureRole::BaseColor, 64, |x, y| {
                [wave(x, y, 2.0, 0.0), wave(x, y, 1.0, 2.0), 90]
            }),
        ),
        (
            "rough".into(),
            picture(TextureRole::Roughness, 64, gray(3.0, 1.0)),
        ),
        (
            "metal".into(),
            picture(TextureRole::Metallic, 64, gray(1.0, 0.5)),
        ),
        (
            "normal".into(),
            picture(TextureRole::Normal, 64, |x, y| {
                [wave(x, y, 2.0, 0.3) / 4 + 96, 128, 250]
            }),
        ),
        (
            "glow".into(),
            picture(TextureRole::Emissive, 64, gray(2.0, 4.0)),
        ),
        (
            "ao".into(),
            picture(TextureRole::Occlusion, 64, gray(1.0, 3.0)),
        ),
        (
            "black".into(),
            picture(TextureRole::Data, 4, |_, _| [0, 255, 255]),
        ),
    ]);
    const HEIGHT: f32 = 0.1;
    for (angle, tiling) in [(35.0, [2.0, 2.0]), (60.0, [2.0, 2.0]), (35.0, [9.0, 9.0])] {
        let eye = Eye {
            angle,
            distance: 4.0,
            orthographic: Some(1.2),
        };
        let mut scene = panel(
            OpaqueMaterial {
                base_color_texture: Some("base".into()),
                roughness_texture: Some("rough".into()),
                metallic_texture: Some("metal".into()),
                normal_texture: Some("normal".into()),
                emissive_texture: Some("glow".into()),
                occlusion_texture: Some("ao".into()),
                emission_color: [0.2, 0.1, 0.3],
                metallic: 1.0,
                response: MaterialResponse::dielectric(),
                uv_tiling: tiling,
                ..Default::default()
            },
            [0.4, 1.0, 0.4],
        );
        scene.sky = Some(Sky::daylight());
        let Lighting::Authored { lights, .. } = &mut scene.lighting else {
            unreachable!()
        };
        lights.insert("sun".into(), Light::directional(None));
        let plain = shoot(&harness, &scene, &textures, eye.pose());
        let material = scene.materials.get_mut("panel").unwrap();
        let view = eye.view(Vec3::ZERO);
        let slide = (DVec3::Y * view.y - view) * (f64::from(HEIGHT) / view.y);
        let uv = |point| panel_uv(point, [0.4, 1.0, 0.4], tiling);
        let offset = uv(slide) - uv(DVec3::ZERO);
        material.uv_offset = offset.as_vec2().to_array();
        let expected = shoot(&harness, &scene, &textures, eye.pose());
        let material = scene.materials.get_mut("panel").unwrap();
        material.uv_offset = [0.0; 2];
        material.height_texture = Some("black".into());
        material.height = HEIGHT;
        let drawn = shoot(&harness, &scene, &textures, eye.pose());
        let difference = |other: &[Vec3]| {
            drawn
                .iter()
                .zip(other)
                .map(|(a, b)| f64::from((*a - *b).abs().element_sum()))
                .sum::<f64>()
                / drawn
                    .iter()
                    .map(|a| f64::from(a.element_sum()))
                    .sum::<f64>()
        };
        let (moved, off) = (difference(&plain), difference(&expected));
        eprintln!(
            "GPU probe: {angle} degrees, tiling {tiling:?}: moved {:.2}%, {:.3}% from the same offset",
            moved * 100.0,
            off * 100.0
        );
        assert!(off < 0.01, "{off}");
        assert!(off < moved * 0.1, "{off} against {moved}");
    }
}

/// Far away the slide is under half a pixel and the picture is the flat one.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn height_map_is_flat_from_far_away_gpu_probe() {
    let harness = harness();
    let textures = Textures::from([("bumps".into(), picture(TextureRole::Data, TEXELS, bumps))]);
    let eye = Eye {
        angle: 40.0,
        distance: 60.0,
        orthographic: None,
    };
    let [flat, drawn] = [0.0, 0.15].map(|height| {
        shoot(
            &harness,
            &panel(showing_uv(height, [1.0; 2]), [4.0; 3]),
            &textures,
            eye.pose(),
        )
    });
    assert!(flat.iter().any(|texel| texel.x > 0.5));
    let largest = flat
        .iter()
        .zip(&drawn)
        .map(|(a, b)| (*a - *b).abs().max_element())
        .fold(0.0, f32::max);
    eprintln!("GPU probe: 60 m away the coordinate moves {largest}");
    assert_eq!(largest, 0.0);
}

/// A floor's own response and the coat over it.
#[derive(Clone, Copy, Debug)]
struct Coated {
    albedo: DVec3,
    roughness: f64,
    metallic: f64,
    coat: f64,
    coat_roughness: f64,
}

/// The surface shader's `direct_response` in f64, facing up.
fn lobe(albedo: DVec3, roughness: f64, metallic: f64, view: DVec3, light: DVec3) -> DVec3 {
    let (nl, nv) = (light.y, view.y);
    if nl <= 0.0 || nv <= 0.0 {
        return DVec3::ZERO;
    }
    let half = (view + light).normalize();
    let (nh, vh) = (half.y, view.dot(half));
    let a2 = roughness.clamp(0.08, 1.0).powi(4);
    let d = a2 / (std::f64::consts::PI * (1.0 - nh * nh + a2 * nh * nh).powi(2));
    let lambda = nl * (nv * nv * (1.0 - a2) + a2).sqrt() + nv * (nl * nl * (1.0 - a2) + a2).sqrt();
    let f0 = DVec3::splat(0.04).lerp(albedo, metallic);
    let fresnel = f0 + (DVec3::ONE - f0) * (1.0 - vh).powi(5);
    let diffuse = albedo * (1.0 - metallic) * (DVec3::ONE - fresnel) / std::f64::consts::PI
        * diffuse_share(nv, roughness);
    (diffuse + fresnel * (d * 0.5 / lambda)) * nl
}

fn schlick(cosine: f64) -> f64 {
    0.04 + 0.96 * (1.0 - cosine.clamp(0.0, 1.0)).powi(5)
}

impl Coated {
    fn respond(self, view: DVec3, light: DVec3) -> DVec3 {
        let through = |direction: DVec3| 1.0 - self.coat * schlick(direction.y);
        lobe(self.albedo, self.roughness, self.metallic, view, light)
            * (through(view) * through(light))
            + lobe(DVec3::ZERO, self.coat_roughness, 0.0, view, light) * self.coat
    }

    fn material(self) -> OpaqueMaterial {
        OpaqueMaterial {
            tint: self.albedo.as_vec3().to_array(),
            metallic: self.metallic as f32,
            response: MaterialResponse::Dielectric {
                roughness: self.roughness as f32,
            },
            coat: self.coat as f32,
            coat_roughness: self.coat_roughness as f32,
            ..Default::default()
        }
    }
}

const PAINT: Coated = Coated {
    albedo: DVec3::new(0.6, 0.1, 0.05),
    roughness: 0.6,
    metallic: 0.0,
    coat: 1.0,
    coat_roughness: 0.12,
};

fn floor_pose() -> TransformCameraPose {
    let forward = (TARGET - EYE).normalize();
    TransformCameraPose {
        eye: EYE.to_array(),
        forward: forward.to_array(),
        up: forward.cross(Vec3::Y).cross(forward).normalize().to_array(),
        ..Eye {
            angle: 0.0,
            distance: 1.0,
            orthographic: None,
        }
        .pose()
    }
}

fn coated_room(floor: Coated, lights: Vec<Light>) -> Scene {
    let mut scene = room((MaterialResponse::dielectric(), 0.0), lights);
    scene.materials.insert("floor".into(), floor.material());
    scene
}

/// The picture against the CPU's over a grid of floor pixels: the sum of
/// differences over the sum, and the brightest.
fn against(image: &[Vec3], wanted: impl Fn(Vec3) -> DVec3) -> (f64, f64) {
    let (mut off, mut total, mut brightest) = (0.0, 0.0, 0.0_f64);
    for y in (3..SIZE[1]).step_by(6) {
        for x in (3..SIZE[0]).step_by(6) {
            let Some(point) =
                floor_point(EYE, TARGET, [x, y]).filter(|point| point.length() < 25.0)
            else {
                continue;
            };
            let wanted = wanted(point);
            let drawn = image[(y * SIZE[0] + x) as usize].as_dvec3();
            off += (drawn - wanted).abs().element_sum();
            total += wanted.element_sum();
            brightest = brightest.max(wanted.max_element());
        }
    }
    (off / total, brightest)
}

/// A coated floor under a sun, a point and an area light, against the same
/// formula in f64 (the area light as many points).
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn coat_matches_the_cpu_under_each_light_gpu_probe() {
    let harness = harness();
    let mut sun = Light::directional(None);
    sun.transform.rotation = [-0.5, std::f32::consts::PI, 0.0];
    sun.color = [1.0; 3];
    sun.intensity = 2.0;
    // A light shines along its own -Z.
    let to_sun = light_shapes::axes(sun.transform.rotation)[2].as_dvec3();
    let mut point = Light::directional(None);
    point.color = [1.0; 3];
    point.intensity = 6.0;
    point.transform.translation = [0.4, 1.4, -2.5];
    point.kind = LightKind::Point {
        range: 10_000.0,
        shadow: Default::default(),
    };
    let area = placed(
        RECTANGLE,
        [0.0, 1.2, -3.0],
        [-0.4, std::f32::consts::PI, 0.0],
        6.0,
    );
    let floors = [
        PAINT,
        Coated { coat: 0.0, ..PAINT },
        Coated {
            coat: 0.5,
            coat_roughness: 0.4,
            ..PAINT
        },
        Coated {
            metallic: 1.0,
            roughness: 0.35,
            ..PAINT
        },
    ];
    for floor in floors {
        let view = |at: Vec3| (EYE - at).as_dvec3().normalize();
        let drawn = |light: &Light| {
            shoot(
                &harness,
                &coated_room(floor, vec![light.clone()]),
                &Textures::new(),
                floor_pose(),
            )
        };
        let (off, brightest) = against(&drawn(&sun), |at| {
            floor.respond(view(at), to_sun) * f64::from(sun.intensity)
        });
        eprintln!(
            "GPU probe: sun {floor:?}: {:.3}% off, brightest {brightest:.2}",
            off * 100.0
        );
        assert!(off < 0.01, "sun {floor:?}: {off}");
        let (off, brightest) = against(&drawn(&point), |at| {
            let to = (Vec3::from(point.transform.translation) - at).as_dvec3();
            floor.respond(view(at), to.normalize())
                * (f64::from(point.intensity) / (1.0 + to.length_squared()))
        });
        eprintln!(
            "GPU probe: point {floor:?}: {:.3}% off, brightest {brightest:.2}",
            off * 100.0
        );
        assert!(off < 0.01, "point {floor:?}: {off}");
        let (off, brightest) = against(&drawn(&area), |at| {
            gathered(&area, at, EYE, 60, |view, light| floor.respond(view, light))
        });
        eprintln!(
            "GPU probe: area {floor:?}: {:.3}% off, brightest {brightest:.2}",
            off * 100.0
        );
        // The area light's own response is within 6% (light_shapes_probe).
        assert!(off < 0.08, "area {floor:?}: {off}");
    }
}

/// Under a sky of one brightness a coat reflects what Schlick's curve says,
/// the floor under it loses it, and nothing gives back more than came in.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn coat_reflects_the_sky_and_adds_no_light_gpu_probe() {
    let harness = harness();
    let sky = |floor: Coated| {
        let mut scene = coated_room(floor, Vec::new());
        scene.sky = Some(Sky {
            zenith: [1.0; 3],
            horizon: [1.0; 3],
            ground: [1.0; 3],
            intensity: 1.0,
            show_backdrop: false,
        });
        shoot(&harness, &scene, &Textures::new(), floor_pose())
    };
    let black = Coated {
        albedo: DVec3::ZERO,
        roughness: 1.0,
        coat_roughness: 0.08,
        ..PAINT
    };
    let bare = sky(Coated { coat: 0.0, ..black });
    let coated = sky(black);
    let (mut least, mut most) = (f64::INFINITY, 0.0_f64);
    for y in (3..SIZE[1]).step_by(6) {
        let Some(point) =
            floor_point(EYE, TARGET, [SIZE[0] / 2, y]).filter(|point| point.length() < 25.0)
        else {
            continue;
        };
        let index = (y * SIZE[0] + SIZE[0] / 2) as usize;
        let fresnel = schlick((EYE - point).normalize().y.into());
        let wanted = f64::from(bare[index].x) * (1.0 - fresnel).powi(2) + fresnel;
        let drawn = f64::from(coated[index].x);
        least = least.min(drawn / wanted);
        most = most.max(drawn / wanted);
    }
    eprintln!(
        "GPU probe: a coat reflects {least:.4} to {most:.4} of what a mirror by Schlick would"
    );
    // The smoothest coat still has roughness 0.08, whose reflection table
    // falls a few percent short of a mirror at a slant.
    assert!(least > 0.9 && most < 1.005, "{least} {most}");
    for (roughness, metallic) in [(0.3, 0.0), (1.0, 0.0), (0.3, 1.0), (1.0, 1.0)] {
        for (coat, coat_roughness) in [(0.0, 0.1), (0.5, 0.1), (1.0, 0.08), (1.0, 0.6), (1.0, 1.0)]
        {
            let image = sky(Coated {
                albedo: DVec3::ONE,
                roughness,
                metallic,
                coat,
                coat_roughness,
            });
            let brightest = image
                .iter()
                .map(|texel| texel.max_element())
                .fold(0.0, f32::max);
            eprintln!("GPU probe: white floor {roughness} {metallic}, coat {coat} {coat_roughness}: gives back at most {brightest:.4} of the sky");
            assert!(brightest <= 1.005, "{brightest}");
        }
    }
}

/// The coat keeps the mesh's normal: a normal map moves the highlight of
/// the material and leaves the coat's.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn coat_ignores_the_normal_map_gpu_probe() {
    let harness = harness();
    let mut sun = Light::directional(None);
    sun.transform.rotation = [-0.5, std::f32::consts::PI, 0.0];
    let textures = Textures::from([(
        "tilt".into(),
        picture(TextureRole::Normal, 4, |_, _| [150, 160, 235]),
    )]);
    let peak = |coat: f64, roughness: f64, tilted: bool| {
        let mut scene = coated_room(
            Coated {
                albedo: DVec3::ZERO,
                roughness,
                coat,
                coat_roughness: 0.15,
                ..PAINT
            },
            vec![sun.clone()],
        );
        let material = scene.materials.get_mut("floor").unwrap();
        material.normal_texture = tilted.then(|| "tilt".into());
        let image = shoot(&harness, &scene, &textures, floor_pose());
        let (index, _) = image
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.element_sum().total_cmp(&b.element_sum()))
            .unwrap();
        [index as u32 % SIZE[0], index as u32 / SIZE[0]].map(|value| value as i32)
    };
    let level = peak(1.0, 1.0, false);
    let coat = peak(1.0, 1.0, true);
    let bare = peak(0.0, 0.15, true);
    eprintln!(
        "GPU probe: highlight {level:?}, coat over a tilted map {coat:?}, the map's own {bare:?}"
    );
    let apart = |a: [i32; 2], b: [i32; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs();
    assert!(apart(level, coat) <= 2);
    assert!(apart(level, bare) > 12);
}

/// A white surface without a coat gives back about what came in, from every
/// side and at every roughness. Its diffuse part once kept what its
/// reflection takes at a slant, and gave back up to 1.35 at 80 degrees.
#[test]
fn a_white_surface_gives_back_about_what_came_in() {
    // Adds up over half vectors, with steps as fine as the highlight around
    // the normal and even ones for the rest.
    let given = |roughness: f64, degrees: f64| {
        let (sine, facing) = degrees.to_radians().sin_cos();
        let view = DVec3::new(sine, facing, 0.0);
        let a2 = roughness.powi(4);
        const STEPS: u32 = 300;
        const AROUND: u32 = 180;
        let mut heights: Vec<f64> = (0..=STEPS)
            .flat_map(|step| {
                let part = f64::from(step) / f64::from(STEPS);
                [part, ((1.0 - part) / (1.0 - part + a2 * part)).sqrt()]
            })
            .collect();
        heights.sort_by(f64::total_cmp);
        let mut sum = 0.0;
        for pair in heights.windows(2) {
            let (y, width) = ((pair[0] + pair[1]) * 0.5, pair[1] - pair[0]);
            let flat = (1.0 - y * y).sqrt();
            for around in 0..AROUND {
                let turn = (f64::from(around) + 0.5) / f64::from(AROUND) * std::f64::consts::TAU;
                let half = DVec3::new(flat * turn.cos(), y, flat * turn.sin());
                let vh = view.dot(half);
                if vh > 0.0 {
                    let light = half * (2.0 * vh) - view;
                    sum += lobe(DVec3::ONE, roughness, 0.0, view, light).x * 4.0 * vh * width;
                }
            }
        }
        sum * std::f64::consts::TAU / f64::from(AROUND)
    };
    let mut wrong = Vec::new();
    for roughness in [0.08, 0.2, 0.35, 0.5, 0.8, 1.0] {
        let row = [0.0, 45.0, 60.0, 70.0, 80.0, 85.0].map(|degrees| given(roughness, degrees));
        eprintln!("roughness {roughness}: {row:.3?} at 0, 45, 60, 70, 80 and 85 degrees");
        if row.iter().any(|light| !(0.85..=1.02).contains(light)) {
            wrong.push((roughness, row));
        }
    }
    assert!(wrong.is_empty(), "{wrong:.3?}");
}

/// All the light a coated white surface gives back from one direction, by
/// the formula the probes above hold the shader to. A full coat gives back
/// no more than came in, whatever is under it, and a thinner coat never adds
/// to what the surface gives back alone.
#[test]
fn coat_gives_back_no_more_light_than_came_in() {
    let given = |floor: Coated, facing: f64| {
        let view = DVec3::new((1.0 - facing * facing).sqrt(), facing, 0.0);
        const AROUND: u32 = 128;
        const UP: u32 = 256;
        let mut sum = 0.0;
        for up in 0..UP {
            // Finer near the horizon, where grazing highlights are.
            let part = (f64::from(up) + 0.5) / f64::from(UP);
            let y = part * part;
            let width = 2.0 * part / f64::from(UP);
            for around in 0..AROUND {
                let turn = (f64::from(around) + 0.5) / f64::from(AROUND) * std::f64::consts::TAU;
                let flat = (1.0 - y * y).sqrt();
                let light = DVec3::new(flat * turn.cos(), y, flat * turn.sin());
                sum += floor.respond(view, light).x * width;
            }
        }
        sum * std::f64::consts::TAU / f64::from(AROUND)
    };
    let (mut most, mut bare_most) = (0.0_f64, 0.0_f64);
    for (roughness, metallic) in [(0.3, 0.0), (1.0, 0.0), (0.3, 1.0), (1.0, 1.0)] {
        for (coat, coat_roughness) in [(0.5, 0.2), (1.0, 0.2), (1.0, 0.6), (1.0, 1.0)] {
            for facing in [0.1, 0.2, 0.4, 0.7, 1.0] {
                let floor = Coated {
                    albedo: DVec3::ONE,
                    roughness,
                    metallic,
                    coat,
                    coat_roughness,
                };
                let light = given(floor, facing);
                let bare = given(Coated { coat: 0.0, ..floor }, facing);
                bare_most = bare_most.max(bare);
                let limit = if coat < 1.0 { bare.max(1.0) } else { 1.0 };
                assert!(
                    light <= limit,
                    "{floor:?} seen at {facing} gives {light}, bare {bare}"
                );
                if coat == 1.0 {
                    most = most.max(light);
                }
            }
        }
    }
    eprintln!(
        "a white surface gives back at most {most:.4} under a full coat, {bare_most:.4} bare"
    );
    assert!(most > 0.8);
}
