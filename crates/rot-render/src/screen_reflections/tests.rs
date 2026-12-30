//! The shaders and the sums, without an adapter.
use super::reference::{march, mirrored_pixel, Lens, Room};
use super::surfaces::mirror_shader;
use super::*;
use crate::{scene_pipeline::with_depth_declaration, LocalVariant};
use glam::{Vec2, Vec3};

/// Parse and check a shader as wgpu does.
pub(super) fn valid(source: &str) -> wgpu::naga::Module {
    let module = wgpu::naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
    wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
    module
}

#[test]
fn the_shaders_are_valid_and_the_packet_fits() {
    for samples in [1, 4] {
        let module = valid(&source(samples));
        for entry in ["vs", "trace", "join"] {
            assert!(module.entry_points.iter().any(|it| it.name == entry));
        }
        let (_, packet) = (module.types.iter())
            .find(|(_, ty)| ty.name.as_deref() == Some("Mirror"))
            .expect("the uniform");
        let wgpu::naga::TypeInner::Struct { span, .. } = packet.inner else {
            panic!("a struct");
        };
        assert_eq!(span as usize, size_of::<Packet>());
    }
    valid(soften_source());
}

/// Material functions of every kind the composer splices in.
const SOURCES: [&str; 4] = [
    "",
    "fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base * fract(uv.x); }",
    "fn clear_coat(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base; }",
    "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }\n\
     fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base * fresnel(world, 2.0); }",
];

#[test]
fn every_kind_of_surface_can_say_what_it_mirrors() {
    let mut coats = 0;
    for (index, variant) in LocalVariant::ALL.into_iter().enumerate() {
        let surface = crate::surface_shader_variant(variant);
        // Each function in turn, with each count of samples: every pair of
        // the two in eight variants. Checking a shader takes a while.
        let source = SOURCES[index % SOURCES.len()];
        let samples = [1, 4][index / SOURCES.len() % 2];
        let composed = if source.is_empty() {
            surface.to_owned()
        } else {
            crate::material_shader::composed_with_surface(source, surface)
                .unwrap_or_else(|error| panic!("{source}: {error}"))
        };
        let shader = mirror_shader(&composed, samples);
        let shader = with_depth_declaration(&shader, samples);
        assert_eq!(
            shader.contains("scene_depth_texture: texture_depth_multisampled_2d;"),
            samples > 1
        );
        valid(&shader);
        assert_eq!(
            shader.contains("mirror_share"),
            composed.contains("fn rot_coat_reflection("),
            "a coat mirrors over what is under it"
        );
        coats += usize::from(shader.contains("mirror_share"));
    }
    assert!(coats > 0);
}

fn look() -> ScreenReflectionSettings {
    ScreenReflectionSettings {
        enabled: true,
        ..Default::default()
    }
}

/// What the march finds at a floor's pixels, and what a ray in the room
/// itself meets: the box and the pixel that shows that place.
struct Found {
    pixel: [u32; 2],
    truth: Option<(Vec3, Option<usize>)>,
    march: Option<Vec2>,
}

fn over_the_floor(
    room: &Room,
    lens: &Lens,
    look: ScreenReflectionSettings,
    quality: ReflectionQuality,
    step: usize,
) -> Vec<Found> {
    let packet = Packet::new(look, quality, lens.view, lens.projection, lens.size);
    let depth = room.depth(lens);
    let mut found = Vec::new();
    for y in (0..lens.size[1]).step_by(step) {
        for x in (0..lens.size[0]).step_by(step) {
            let (from, along) = lens.ray(Vec2::new(x as f32, y as f32) + 0.5);
            let Some((far, None)) = room.meets(from, along) else {
                continue;
            };
            let point = from + along * far;
            let mirrored = along * Vec3::new(1.0, -1.0, 1.0);
            let start = lens.view.transform_point3(point);
            let start = start + lens.view.transform_vector3(Vec3::Y) * (0.0005 - start.z * 0.0005);
            found.push(Found {
                pixel: [x, y],
                truth: (room.meets(point + Vec3::Y * 1e-3, mirrored))
                    .map(|(far, which)| (point + mirrored * far, which)),
                march: march(
                    &packet,
                    &depth,
                    start,
                    lens.view.transform_vector3(mirrored),
                )
                .map(|(at, _)| at),
            });
        }
    }
    assert!(!found.is_empty());
    found
}

/// A cube on the floor in front of a wall.
fn cube_room() -> (Room, Lens) {
    let room = Room(vec![
        [Vec3::new(-6.0, 0.0, -5.0), Vec3::new(6.0, 5.0, -4.5)],
        [Vec3::new(-0.5, 0.0, -1.5), Vec3::new(0.5, 1.0, -0.5)],
    ]);
    let lens = Lens::new(
        Vec3::new(0.6, 1.6, 4.5),
        Vec3::new(0.0, 0.7, -1.0),
        [320, 180],
    );
    (room, lens)
}

#[test]
fn a_mirrored_point_shows_where_the_ray_through_it_leads() {
    let (room, lens) = cube_room();
    // A corner of the cube's front face, through the floor.
    let corner = Vec3::new(0.45, 0.9, -0.5);
    let at = mirrored_pixel(&lens, Vec3::ZERO, Vec3::Y, corner);
    let (from, along) = lens.ray(at);
    let (far, which) = room.meets(from, along).unwrap();
    assert_eq!(which, None, "the floor shows it");
    let point = from + along * far;
    let mirrored = along * Vec3::new(1.0, -1.0, 1.0);
    let (far, which) = room.meets(point + Vec3::Y * 1e-4, mirrored).unwrap();
    assert_eq!(which, Some(1));
    assert!((point + mirrored * far).distance(corner) < 2e-3);
}

#[test]
fn the_march_finds_what_the_ray_meets_where_the_picture_shows_it() {
    let (room, lens) = cube_room();
    for quality in ReflectionQuality::ALL {
        let (mut shown, mut right) = (0, 0);
        for found in over_the_floor(&room, &lens, look(), quality, 3) {
            let Some((place, Some(_))) = found.truth else {
                continue;
            };
            // Only places the camera sees can be found.
            let toward = place - lens.eye();
            let clear = room
                .meets(lens.eye(), toward.normalize())
                .is_some_and(|(far, _)| far > toward.length() - 0.02);
            let at = lens.pixel(place);
            let inside =
                at.cmpge(Vec2::splat(3.0)).all() && at.cmple(Vec2::new(317.0, 177.0)).all();
            if !clear || !inside {
                continue;
            }
            shown += 1;
            if found.march.is_some_and(|seen| seen.distance(at) < 2.5) {
                right += 1;
            }
        }
        assert!(shown > 500, "{shown} floor pixels mirror something");
        assert!(
            right * 100 >= shown * 97,
            "{quality:?}: {right} of {shown} rays end within 2.5 pixels"
        );
    }
}

#[test]
fn a_ray_passes_behind_a_thin_rail_and_past_the_pictures_edge() {
    // A rail in front of a wall. A ray off a level floor stays in the upright
    // plane through the camera, so an upright post never crosses it.
    let room = Room(vec![
        [Vec3::new(-6.0, 0.0, -6.0), Vec3::new(6.0, 6.0, -5.5)],
        [Vec3::new(-6.0, 1.0, -0.05), Vec3::new(6.0, 1.1, 0.05)],
    ]);
    let lens = Lens::new(
        Vec3::new(0.0, 1.4, 4.0),
        Vec3::new(0.0, 0.6, 0.0),
        [320, 180],
    );
    // Rays that leave the floor beyond the rail rise behind it.
    let thin = ScreenReflectionSettings {
        thickness: 0.1,
        ..look()
    };
    let wrong = |look| {
        over_the_floor(&room, &lens, look, ReflectionQuality::High, 1)
            .iter()
            .filter(|found| {
                let behind = matches!(found.truth, Some((_, Some(0))));
                let rail = found.march.is_some_and(|at| {
                    let (from, along) = lens.ray(at.floor() + 0.5);
                    matches!(room.meets(from, along), Some((_, Some(1))))
                });
                behind && rail
            })
            .count()
    };
    let (kept, thick) = (
        wrong(thin),
        wrong(ScreenReflectionSettings {
            thickness: 10.0,
            ..look()
        }),
    );
    assert!(thick > 100, "a deep rail would catch them: {thick}");
    assert!(kept * 10 < thick, "{kept} of {thick} rays stop at the rail");
    // Nothing is found where a ray leaves the picture or meets the open sky.
    let open = Room(Vec::new());
    for found in over_the_floor(&open, &lens, look(), ReflectionQuality::High, 7) {
        assert_eq!(found.march, None, "{:?}", found.pixel);
    }
}

#[test]
fn a_flat_wet_floor_never_meets_itself() {
    // Low over a floor that reaches the horizon, near and far.
    for height in [0.2, 1.7, 30.0] {
        let lens = Lens::new(
            Vec3::new(0.0, height, 0.0),
            Vec3::new(0.0, height * 0.9, -4.0),
            [320, 180],
        );
        for quality in ReflectionQuality::ALL {
            for found in over_the_floor(&Room(Vec::new()), &lens, look(), quality, 5) {
                assert_eq!(found.march, None, "{height} m, {:?}", found.pixel);
            }
        }
    }
}
