//! Opt-in Vulkan readback of cookies: where a turned Spot's and the sun's
//! picture falls on a floor, and what a light without one draws.
use super::tests::quarters;
use super::*;
use crate::bake_cookie::{Cookie, Picture};
use crate::light_shapes::probe::{floor_point, room, shoot_with, EYE, MATTE, SIZE, TARGET};
use crate::particle_probe::Harness;
use glam::Vec3;
use rot_scene::{LightCookie, Transform};

fn turned(light: Light, translation: [f32; 3], turn: glam::Quat) -> Light {
    let (z, y, x) = turn.to_euler(glam::EulerRot::ZYX);
    Light {
        transform: Transform {
            translation,
            rotation: [x, y, z],
            ..Transform::default()
        },
        color: [1.0; 3],
        intensity: 8.0,
        ..light
    }
}

fn wide_spot() -> Light {
    let mut light = Light::spot(None);
    light.kind = LightKind::Spot {
        range: 200.0,
        inner_degrees: 40.0,
        outer_degrees: 55.0,
        shadow: Default::default(),
    };
    light
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_cookie_falls_where_its_light_points_gpu_probe() {
    let textures = BTreeMap::from([("quarters".to_owned(), quarters(1024))]);
    let picture = Arc::new(Picture::new(&textures["quarters"]).unwrap());
    let down = glam::Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let tipped = glam::Quat::from_rotation_y(0.7) * glam::Quat::from_rotation_x(-1.1);
    let roll = glam::Quat::from_rotation_z(0.6);
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        for (name, light, size) in [
            (
                "spot down",
                turned(wide_spot(), [0.0, 3.0, -2.0], down),
                10.0,
            ),
            (
                "spot tipped and rolled",
                turned(wide_spot(), [1.0, 3.0, 0.0], tipped * roll),
                10.0,
            ),
            (
                "sun down",
                turned(Light::directional(None), [0.3, 5.0, -0.2], down),
                3.0,
            ),
            (
                "sun tipped and rolled",
                turned(Light::directional(None), [0.0, 5.0, 0.0], tipped * roll),
                2.5,
            ),
        ] {
            let mut lit = light.clone();
            lit.cookie = Some(LightCookie {
                size,
                ..LightCookie::new("quarters")
            });
            let plain = shoot_with(&harness, &room(MATTE, vec![light]), EYE, TARGET, &textures);
            let image = shoot_with(
                &harness,
                &room(MATTE, vec![lit.clone()]),
                EYE,
                TARGET,
                &textures,
            );
            let cookie = Cookie::new(&lit, Arc::clone(&picture)).unwrap();
            let (mut checked, mut seen) = (0, [false; 4]);
            for y in (2..SIZE[1]).step_by(5) {
                for x in (2..SIZE[0]).step_by(5) {
                    let Some(point) = floor_point(EYE, TARGET, [x, y]).filter(|p| p.length() < 4.0)
                    else {
                        continue;
                    };
                    let whole = plain[(y * SIZE[0] + x) as usize];
                    let wanted = cookie.at(point);
                    // Not on the line between two quarters.
                    let flat = [Vec3::X, Vec3::Z, Vec3::NEG_X, Vec3::NEG_Z]
                        .iter()
                        .all(|step| cookie.at(point + *step * 0.2).abs_diff_eq(wanted, 1e-3));
                    if whole.element_sum() < 0.05 || !flat {
                        continue;
                    }
                    let through = image[(y * SIZE[0] + x) as usize] / whole;
                    assert!(
                        through.abs_diff_eq(wanted, 0.02),
                        "{name} at {point}: {through} not {wanted}"
                    );
                    checked += 1;
                    seen[(wanted.x > 0.5) as usize + 2 * (wanted.y > 0.5) as usize] = true;
                }
            }
            eprintln!("GPU probe: {name}, {samples} samples: {checked} floor points match, quarters {seen:?}");
            assert!(
                checked > 150 && seen == [true; 4],
                "{name}: {checked} {seen:?}"
            );
        }
    }
}

/// A light past the limit, with a missing texture or with a normal map
/// draws the very pixels it draws without a cookie.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_light_without_its_picture_shines_plainly_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let mut black = (*quarters(4)).clone();
    for mip in &mut black.mips {
        for texel in mip.bytes.as_chunks_mut::<4>().0 {
            *texel = [0, 0, 0, 255];
        }
    }
    let textures: BTreeMap<_, _> = (0..18)
        .map(|index| (format!("p{index:02}"), Arc::new(black.clone())))
        .collect();
    let down = glam::Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let with = |cookie: Option<&str>| {
        let mut light = turned(wide_spot(), [0.0, 3.0, -2.0], down);
        light.cookie = cookie.map(LightCookie::new);
        light
    };
    let draw = |lights| {
        let image = shoot_with(&harness, &room(MATTE, lights), EYE, TARGET, &textures);
        let floor = image.into_iter().enumerate().filter(|(at, _)| {
            let at = *at as u32;
            floor_point(EYE, TARGET, [at % SIZE[0], at / SIZE[0]])
                .is_some_and(|p| p.length() < 30.0)
        });
        floor.map(|(_, color)| color).collect::<Vec<_>>()
    };
    let plain = draw(vec![with(None)]);
    assert!(plain.iter().any(|color| color.element_sum() > 0.1));
    assert!(draw(vec![with(Some("p00"))])
        .iter()
        .all(|color| *color == Vec3::ZERO));
    assert!(draw(vec![with(Some("gone"))]) == plain, "a missing texture");
    // Sixteen black pictures take every page, so the next light is plain.
    let mut many: Vec<_> = (0..16)
        .map(|index| with(Some(&format!("p{index:02}"))))
        .collect();
    assert!(draw(many.clone()).iter().all(|color| *color == Vec3::ZERO));
    // The probe names lights in order, so this one is the last.
    many.push(with(Some("p17")));
    assert!(draw(many) == plain, "the seventeenth picture");
}
