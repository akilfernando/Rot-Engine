use super::*;
use crate::bake_cookie::{Cookie, Picture};
use crate::light_shapes::Shapes;
use crate::lighting_gpu::PackedLighting;
use glam::Vec3;
use rot_assets::{TextureFormat, TextureMip};
use rot_scene::{Ambient, LightCookie, Lighting, Transform};

/// A picture of flat quarters: red and green over blue and white.
pub(crate) fn quarters(size: u32) -> Arc<Texture> {
    let mut mips = Vec::new();
    let mut size = size;
    loop {
        let mut bytes = Vec::new();
        for y in 0..size {
            for x in 0..size {
                bytes.extend(match (y * 2 < size, x * 2 < size) {
                    (true, true) => [255, 0, 0, 255],
                    (true, false) => [0, 255, 0, 255],
                    (false, true) => [0, 0, 255, 255],
                    (false, false) => [255, 255, 255, 255],
                });
            }
        }
        mips.push(TextureMip {
            width: size,
            height: size,
            bytes,
        });
        if size == 1 {
            break;
        }
        size /= 2;
    }
    Arc::new(Texture {
        role: TextureRole::BaseColor,
        format: TextureFormat::Rgba8Srgb,
        width: mips[0].width,
        height: mips[0].height,
        mips,
        sampling: Default::default(),
    })
}

fn spot(cookie: &str) -> Light {
    let mut light = Light::spot(None);
    light.cookie = Some(LightCookie::new(cookie));
    light
}

fn lit(lights: Vec<Light>) -> PackedLighting {
    PackedLighting::try_pack(&Lighting::Authored {
        ambient: Ambient {
            color: [0.0; 3],
            intensity: 0.0,
        },
        lights: lights
            .into_iter()
            .enumerate()
            .map(|(index, light)| (format!("light-{index:03}"), light))
            .collect(),
    })
    .unwrap()
}

#[test]
fn cookies_take_a_row_after_the_lights_and_a_plain_scene_takes_none() {
    let mut sun = Light::directional(None);
    let plain = lit(vec![sun.clone(), Light::spot(None), Light::point(None)]);
    assert_eq!(plain.shapes, Shapes::default());
    assert_eq!(plain.uniform.sun_excluded_layers, [0; 4]);
    assert!(plain.local_lights.iter().all(|light| light.params[2] < 1.5));

    sun.cookie = Some(LightCookie {
        size: 4.0,
        ..LightCookie::new("leaves")
    });
    let mut packed = lit(vec![
        sun,
        Light::spot(None),
        spot("blinds"),
        Light::area(None),
    ]);
    assert!(packed.shapes.used);
    // Three local lights, then the rows of the sun, the spot and the shape.
    assert_eq!(packed.uniform.sun_excluded_layers[1], 3 + 1);
    assert!(packed.local_lights[0].params[2] < 1.5);
    assert_eq!(packed.local_lights[1].params[2], 2.0 + 4.0);
    assert_eq!(packed.local_lights[2].params[0], -(5.0 + 1.0));
    assert_eq!(packed.shapes.rows[0].color_inv_range_sq[3], 0.25);
    // A probe's capture keeps the sun's picture.
    packed.light_every_layer();
    assert_eq!(packed.uniform.sun_excluded_layers[1], 4);
    // Half the picture across the cone's outer angle, one metre ahead.
    let LightKind::Spot { outer_degrees, .. } = Light::spot(None).kind else {
        unreachable!()
    };
    let scale = packed.shapes.rows[1].color_inv_range_sq[3];
    assert!((scale * outer_degrees.to_radians().tan() - 1.0).abs() < 1e-5);
}

#[test]
fn the_first_sixteen_pictures_draw_and_a_missing_or_wrong_one_does_not() {
    let picture = quarters(4);
    let mut normal = (*picture).clone();
    normal.role = TextureRole::Normal;
    let mut textures: BTreeMap<String, Arc<Texture>> = (0..20)
        .map(|index| (format!("p{index:02}"), Arc::new((*picture).clone())))
        .collect();
    textures.insert("normal".into(), Arc::new(normal));
    let mut lights: Vec<_> = (0..18).map(|index| spot(&format!("p{index:02}"))).collect();
    lights.push(spot("p03"));
    let mut packed = lit(lights);
    packed.shapes.cookies.resolve(&textures);
    assert_eq!(packed.shapes.cookies.pictures().len(), MAX_COOKIES);
    let mut rows = packed.shapes.rows.clone();
    let pages: Vec<u32> = (1..=16).collect();
    packed.shapes.cookies.place(&mut rows, &pages);
    let drawn: Vec<f32> = rows.iter().map(|row| row.position_range[3]).collect();
    assert_eq!(
        drawn[..16],
        (1..=16).map(|page| page as f32).collect::<Vec<_>>()
    );
    // The seventeenth and eighteenth shine plainly; the last shares a page.
    assert_eq!(drawn[16..], [0.0, 0.0, 4.0]);

    let mut packed = lit(vec![spot("gone"), spot("normal"), spot("p01")]);
    packed.shapes.cookies.resolve(&textures);
    let mut rows = packed.shapes.rows.clone();
    packed.shapes.cookies.place(&mut rows, &[7]);
    assert_eq!(
        rows.iter()
            .map(|row| row.position_range[3])
            .collect::<Vec<_>>(),
        [0.0, 0.0, 7.0]
    );
}

#[test]
fn a_picture_keeps_its_page_until_a_new_one_needs_the_oldest() {
    let [a, b, c]: [Arc<Texture>; 3] = std::array::from_fn(|_| Arc::new((*quarters(2)).clone()));
    let mut shelf = Shelf::default();
    assert_eq!(shelf.grow(0), None);
    assert_eq!(shelf.grow(2), Some(2));
    assert_eq!(shelf.grow(2), None);
    assert_eq!(
        shelf.place(&[a.clone(), b.clone()]),
        (vec![1, 2], vec![0, 1])
    );
    assert_eq!(shelf.place(std::slice::from_ref(&b)), (vec![2], vec![]));
    // `a` was drawn longest ago, so `c` takes its page.
    assert_eq!(shelf.place(&[b.clone(), c.clone()]), (vec![2, 1], vec![1]));
    assert_eq!(shelf.place(&[a, b]), (vec![1, 2], vec![0]));
    // A reloaded texture is a new one.
    assert_eq!(shelf.grow(3), Some(4));
    assert_eq!(shelf.held.len(), 4);
    assert_eq!(shelf.place(&[c]).1, vec![0]);
}

#[test]
fn a_bakes_cookie_lands_upright_and_a_suns_repeats() {
    let picture = Arc::new(Picture::new(&quarters(128)).unwrap());
    assert_eq!((picture.width, picture.height), (64, 64));
    let mut light = spot("quarters");
    // Straight down: the picture's top is away from the viewer, toward -Z.
    light.transform = Transform {
        translation: [0.0, 2.0, 0.0],
        rotation: [-std::f32::consts::FRAC_PI_2, 0.0, 0.0],
        ..Transform::default()
    };
    let cookie = Cookie::new(&light, Arc::clone(&picture)).unwrap();
    let near = |color: Vec3, wanted: [f32; 3]| {
        assert!(
            color.abs_diff_eq(wanted.into(), 1e-3),
            "{color} not {wanted:?}"
        );
    };
    near(cookie.at(Vec3::new(-0.3, 0.0, -0.3)), [1.0, 0.0, 0.0]);
    near(cookie.at(Vec3::new(0.3, 0.0, -0.3)), [0.0, 1.0, 0.0]);
    near(cookie.at(Vec3::new(-0.3, 0.0, 0.3)), [0.0, 0.0, 1.0]);
    near(cookie.at(Vec3::new(0.3, 0.0, 0.3)), [1.0, 1.0, 1.0]);

    let mut sun = Light::directional(None);
    sun.transform = light.transform;
    sun.cookie = Some(LightCookie {
        size: 2.0,
        ..LightCookie::new("quarters")
    });
    let cookie = Cookie::new(&sun, picture).unwrap();
    for repeat in [0.0, 2.0, -6.0] {
        near(
            cookie.at(Vec3::new(-0.5 + repeat, 0.0, -0.5)),
            [1.0, 0.0, 0.0],
        );
        near(
            cookie.at(Vec3::new(0.5, 9.0, 0.5 + repeat)),
            [1.0, 1.0, 1.0],
        );
    }
}
