//! What a view shows in its fog, without a GPU, and the shaders it is drawn
//! with.
use super::*;
use rot_scene::{Fog, Light, LightKind, Lighting};
use std::collections::BTreeMap;

fn lamp(at: [f32; 3], intensity: f32, range: f32) -> Light {
    let mut light = Light::point(None);
    light.transform.translation = at;
    light.intensity = intensity;
    light.color = [1.0; 3];
    light.kind = LightKind::Point {
        range,
        shadow: Default::default(),
    };
    light.light_shafts = true;
    light
}

fn packed(lights: impl IntoIterator<Item = Light>) -> PackedLighting {
    let lights: BTreeMap<_, _> = lights
        .into_iter()
        .enumerate()
        .map(|(id, light)| (format!("lamp-{id:02}"), light))
        .collect();
    PackedLighting::try_pack(&Lighting::Authored {
        ambient: Default::default(),
        lights,
    })
    .unwrap()
}

/// A camera at the origin that looks along -Z.
fn camera() -> (Mat4, Mat4) {
    (Mat4::IDENTITY, Mat4::perspective_rh(1.0, 1.6, 0.1, 1000.0))
}

fn misty() -> Fog {
    let mut fog = Fog::mist();
    fog.light_shafts.enabled = true;
    fog
}

fn shown(lights: impl IntoIterator<Item = Light>) -> Vec<u32> {
    ViewShafts::new(Some(misty()), None, &packed(lights), camera())
        .map(|shafts| shafts.0.lights[..shafts.0.counts[3] as usize].to_vec())
        .unwrap_or_default()
}

#[test]
fn a_view_takes_the_sixteen_lights_that_show_most() {
    let ahead = [0.0, 0.0, -10.0];
    // Behind the camera, dark, without the switch, and of kinds without one.
    let mut plain = lamp(ahead, 4.0, 5.0);
    plain.light_shafts = false;
    let mut area = Light::area(None);
    area.transform.translation = ahead;
    area.light_shafts = true;
    let mut sun = Light::directional(None);
    (sun.light_shafts, sun.intensity) = (true, 0.0);
    let hidden = [
        lamp([0.0, 0.0, 20.0], 4.0, 5.0),
        lamp(ahead, 0.0, 5.0),
        plain,
        area,
        sun,
    ];
    assert!(shown(hidden.clone()).is_empty());
    // The strongest first: brighter, then larger in the picture.
    let near = lamp([0.0, 0.0, -6.0], 2.0, 5.0);
    let far = lamp([0.0, 0.0, -60.0], 2.0, 5.0);
    let bright = lamp(ahead, 8.0, 5.0);
    let around = lamp([0.0, 0.0, 1.0], 3.0, 5.0);
    let mut lights = hidden.to_vec();
    lights.extend([far, near, bright, around]);
    // The sun is not among the local lights.
    assert_eq!(
        shown(lights),
        [7, 6, 5, 4].map(|index| index as u32).to_vec()
    );
    // Sixteen and no more: the dimmest go.
    let row = (0..20).map(|index| lamp(ahead, 1.0 + index as f32 / 10.0, 5.0));
    let kept = shown(row);
    assert_eq!(kept.len(), MAX_LIGHTS);
    assert_eq!(kept, (4..20).rev().collect::<Vec<u32>>());
}

#[test]
fn a_view_without_light_in_its_fog_draws_nothing() {
    let sun = packed([Light::directional(None)]);
    let view = |fog: Option<Fog>, limit| ViewShafts::new(fog, limit, &sun, camera());
    assert!(view(Some(misty()), None).is_some());
    assert!(view(None, None).is_none());
    assert!(view(Some(Fog::mist()), None).is_none());
    assert!(view(Some(misty()), Some(ShaftLimit::Off)).is_none());
    let with = |change: fn(&mut Fog)| {
        let mut fog = misty();
        change(&mut fog);
        view(Some(fog), None)
    };
    assert!(with(|fog| fog.light_shafts.strength = 0.0).is_none());
    assert!(with(|fog| fog.max_opacity = 0.0).is_none());
    assert!(with(|fog| fog.density = 0.0).is_none());
    assert!(with(|fog| (fog.density, fog.mode) = (0.0, FogMode::Linear)).is_some());
    assert!(ViewShafts::new(Some(misty()), None, &packed([]), camera()).is_none());
}

#[test]
fn only_light_in_the_fog_changes_what_a_view_hashes() {
    let lit = packed([lamp([0.0; 3], 1.0, 5.0)]);
    let of = |fog: Option<Fog>, lighting: &PackedLighting| {
        let mut hasher = std::hash::DefaultHasher::new();
        hash(fog.as_ref(), None, lighting, &mut hasher);
        hasher.finish()
    };
    let nothing = std::hash::DefaultHasher::new().finish();
    assert_eq!(of(None, &lit), nothing);
    assert_eq!(of(Some(Fog::mist()), &lit), nothing);
    let on = of(Some(misty()), &lit);
    assert_ne!(on, nothing);
    assert_ne!(on, of(Some(misty()), &packed([])));
    let mut stronger = misty();
    stronger.light_shafts.strength = 2.0;
    assert_ne!(on, of(Some(stronger), &lit));
}

/// The shadow and cookie parts come from the surface shader's own text.
#[test]
fn the_shaders_are_made_of_the_surface_shaders_parts() {
    let march = march_source();
    for part in [
        "fn csm_cascade_index(",
        "fn point_face_index(",
        "struct LocalShadowEntry {",
        "fn rot_cookie(",
        "var sun_compare:",
    ] {
        assert_eq!(march.matches(part).count(), 1, "{part}");
    }
    assert!(!march.contains("@group(2)") && !march.contains("@group(3)"));
    // A checkout with Windows line ends holds the same parts.
    let file = "struct A {\n    a: f32,\n};\nfn b() {\n}\n";
    let windows = file.replace('\n', "\r\n");
    let part = "struct A {\n    a: f32,\n};\n";
    for text in [file, &windows] {
        assert_eq!(piece(text, "struct A {", "\n};\n"), part);
    }
    for wet in [false, true] {
        let join = join_source(wet);
        assert_eq!(join.contains("fn lens_at("), wet);
        assert_eq!(join.matches("fn vs(").count(), 1);
    }
}
