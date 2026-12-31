//! Opt-in Vulkan readback of a Point Light's shadow around the seams of its
//! six maps: open ground and walls stay clean, and what stands on the ground
//! or is thin keeps its shadow.
use crate::light_shapes::probe::{floor_point, room, shoot_with, SIZE};
use crate::particle_probe::Harness;
use crate::*;
use rot_scene::{Light, LightKind, LocalShadow, MaterialResponse, Object, Scene};

const MATTE: (MaterialResponse, f32) = (MaterialResponse::LegacyDiffuse, 0.0);

fn point(at: Vec3, range: f32, shadow: LocalShadow) -> Light {
    let mut light = Light::point(None);
    light.transform.translation = at.to_array();
    light.color = [1.0; 3];
    light.intensity = 12.0;
    light.kind = LightKind::Point { range, shadow };
    light
}

fn block(scene: &mut Scene, id: &str, center: Vec3, size: Vec3) {
    let mut block = Object::cube(id, None);
    block.transform.translation = center.to_array();
    block.transform.scale = size.to_array();
    block.color = [1.0; 4];
    block.material = Some("floor".into());
    scene.objects.push(block);
}

fn on(softness: f32) -> LocalShadow {
    LocalShadow {
        enabled: true,
        softness,
        ..LocalShadow::default()
    }
}

/// The share of its light every pixel keeps under the shadow, or NaN where
/// there is hardly any light.
fn kept(
    harness: &Harness,
    build: &dyn Fn(LocalShadow) -> Scene,
    softness: f32,
    eye: Vec3,
    target: Vec3,
) -> Vec<f32> {
    let draw = |shadow| shoot_with(harness, &build(shadow), eye, target, &BTreeMap::new());
    let open = draw(LocalShadow::default());
    let shaded = draw(on(softness));
    open.iter()
        .zip(&shaded)
        .map(|(open, shaded)| {
            if open.element_sum() > 0.02 {
                shaded.element_sum() / open.element_sum()
            } else {
                f32::NAN
            }
        })
        .collect()
}

/// Whether a box stands between the light and a floor point.
fn blocked(from: Vec3, to: Vec3, center: Vec3, size: Vec3) -> bool {
    let way = to - from;
    let one = (center - size * 0.5 - from) / way;
    let two = (center + size * 0.5 - from) / way;
    let near = one.min(two).max_element();
    let far = one.max(two).min_element();
    near < far && far > 0.0 && near < 0.9999
}

/// A Point Light does not shade open ground or a wall with their own depth:
/// the picture with its shadow on is the one with it off, across all six
/// maps and the seams between them.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_point_light_leaves_open_ground_clean_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let mut failed = Vec::new();
    for (height, range) in [
        (0.4, 8.0),
        (1.65, 8.0),
        (1.65, 30.0),
        (3.0, 14.0),
        (4.0, 60.0),
    ] {
        for softness in [0.0, 0.5, 1.0] {
            let build = |shadow| {
                let light = point(Vec3::new(0.0, height, 0.0), range, shadow);
                let mut scene = room(MATTE, vec![light]);
                let wall = Vec3::new(0.0, 5.0, -2.5 * height - 0.5);
                block(&mut scene, "wall", wall, Vec3::new(80.0, 10.0, 1.0));
                scene
            };
            // The floor's seams run across and into the picture.
            let kept = kept(
                &harness,
                &build,
                softness,
                Vec3::new(0.0, 4.0 * height, 2.5 * height),
                Vec3::new(0.0, 0.0, -0.6 * height),
            );
            let lit = kept.iter().filter(|kept| !kept.is_nan()).count();
            let darker = kept.iter().filter(|kept| **kept < 0.98).count();
            let least = kept.iter().copied().fold(1.0, f32::min);
            eprintln!(
                "GPU probe: Point Light {height} m up, range {range}, softness {softness}: \
                 {darker} of {lit} pixels darker, the least keeps {least:.3}"
            );
            if lit < 5_000 || darker * 100 >= lit {
                failed.push((height, range, softness, darker, lit));
            }
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}

/// Seen from the light itself no shadow is in view, so a ball, a slanted
/// slab and the ground between them look the same with it on and off but for
/// the soft edges around them.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_point_light_leaves_round_and_slanted_faces_clean_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let light_at = Vec3::new(0.0, 2.0, 0.0);
    let mut failed = Vec::new();
    for (range, softness) in [(8.0, 0.0), (8.0, 1.0), (30.0, 0.0), (30.0, 1.0)] {
        let build = |shadow| {
            let mut scene = room(MATTE, vec![point(light_at, range, shadow)]);
            block(
                &mut scene,
                "ball",
                Vec3::new(-0.6, 0.7, -2.0),
                Vec3::splat(1.2),
            );
            scene.objects.last_mut().unwrap().primitive = Some(rot_scene::Primitive::Sphere);
            let size = Vec3::new(1.0, 1.6, 0.4);
            block(&mut scene, "slab", Vec3::new(1.0, 0.9, -2.0), size);
            scene.objects.last_mut().unwrap().transform.rotation = [0.5, 0.9, 0.3];
            scene
        };
        let target = Vec3::new(0.2, 0.7, -2.0);
        let kept = kept(&harness, &build, softness, light_at, target);
        let lit = kept.iter().filter(|kept| !kept.is_nan()).count();
        let darker = kept.iter().filter(|kept| **kept < 0.98).count();
        let least = kept.iter().copied().fold(1.0, f32::min);
        eprintln!(
            "GPU probe: from the light, range {range}, softness {softness}: \
             {darker} of {lit} pixels darker, the least keeps {least:.3}"
        );
        let edges = if softness > 0.0 { 0.06 } else { 0.02 };
        if lit < 5_000 || darker as f32 > edges * lit as f32 {
            failed.push((range, softness, darker, lit));
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}

/// What stands on the ground, lies on it or is thin keeps its shadow, next
/// to it and across a seam: the picture against the straight line from the
/// light to each floor point.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_point_light_keeps_contact_and_thin_shadows_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let light_at = Vec3::new(0.0, 2.0, 0.0);
    let mut failed = Vec::new();
    for (name, most, center, size) in [
        (
            "crate",
            [3.0, 6.0],
            Vec3::new(2.5, 0.25, 0.0),
            Vec3::splat(0.5),
        ),
        (
            "crate on a seam",
            [2.0, 5.0],
            Vec3::new(1.9, 0.25, 1.9),
            Vec3::splat(0.5),
        ),
        (
            "post 3 cm wide",
            [15.0, 65.0],
            Vec3::new(2.5, 0.5, 0.0),
            Vec3::new(0.03, 1.0, 0.03),
        ),
        (
            "board 2 cm thick",
            [3.0, 3.0],
            Vec3::new(2.5, 0.3, 0.0),
            Vec3::new(0.02, 0.6, 1.5),
        ),
        (
            "plank 5 cm high",
            [10.0, 24.0],
            Vec3::new(2.5, 0.025, 0.0),
            Vec3::new(0.2, 0.05, 1.5),
        ),
        (
            "plank 10 cm high",
            [5.0, 15.0],
            Vec3::new(2.5, 0.05, 0.0),
            Vec3::new(0.2, 0.1, 1.5),
        ),
    ] {
        for (range, softness) in [(8.0, 0.0), (8.0, 1.0), (30.0, 0.0), (30.0, 1.0)] {
            let build = |shadow| {
                let mut scene = room(MATTE, vec![point(light_at, range, shadow)]);
                block(&mut scene, name, center, size);
                scene
            };
            // From behind the caster, where its shadow falls.
            let away = Vec3::new(center.x, 0.0, center.z).normalize();
            let target = Vec3::new(center.x, 0.0, center.z) + away * 0.35;
            let eye = target + away * 0.8 + Vec3::Y * 1.0;
            let kept = kept(&harness, &build, softness, eye, target);
            let (mut shadow, mut lost, mut open, mut spread) = (0, 0.0, 0, 0.0);
            for (index, kept) in kept.iter().enumerate() {
                let pixel = [index as u32 % SIZE[0], index as u32 / SIZE[0]];
                let Some(at) = floor_point(eye, target, pixel) else {
                    continue;
                };
                if kept.is_nan() || blocked(eye, at, center, size) {
                    continue;
                }
                if blocked(light_at, at, center, size) {
                    shadow += 1;
                    lost += kept;
                } else {
                    open += 1;
                    spread += 1.0 - kept;
                }
            }
            let (leaks, dims) = (100.0 * lost / shadow as f32, 100.0 * spread / open as f32);
            eprintln!(
                "GPU probe: {name}, range {range}, softness {softness}: {leaks:.1}% of the light \
                 leaks into {shadow} shadow pixels, {dims:.1}% is lost on {open} open ones"
            );
            let most = most[usize::from(softness > 0.0)];
            if shadow < 500 || open < 3_000 || leaks > most || dims > 4.0 {
                failed.push((name, range, softness, leaks, dims));
            }
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}
