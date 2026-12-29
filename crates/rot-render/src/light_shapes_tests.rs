use super::*;
use crate::lighting_gpu::{pack_local_light, PackedLighting};
use crate::{surface_shader, surface_shader_variant, LocalVariant};
use rot_scene::{Ambient, Light, LightKind, Lighting, LocalShadow, SceneError};
use std::collections::BTreeMap;

fn lit(lights: impl IntoIterator<Item = Light>) -> Result<PackedLighting, SceneError> {
    PackedLighting::try_pack(&Lighting::Authored {
        ambient: Ambient {
            color: [0.0; 3],
            intensity: 0.0,
        },
        lights: lights
            .into_iter()
            .enumerate()
            .map(|(index, light)| (format!("light-{index}"), light))
            .collect::<BTreeMap<_, _>>(),
    })
}

pub(super) fn area(shape: AreaShape, two_sided: bool, shadows: bool) -> Light {
    let mut light = Light::area(None);
    light.kind = LightKind::Area {
        shape,
        range: 6.0,
        two_sided,
        shadow: LocalShadow {
            enabled: shadows,
            ..LocalShadow::default()
        },
    };
    light
}

const WINDOW: AreaShape = AreaShape::Rectangle {
    width: 3.0,
    height: 1.0,
};

#[test]
fn every_variant_with_area_lights_validates_and_the_plain_shader_has_none() {
    assert!(!surface_shader().contains("rot_area_light"));
    for variant in LocalVariant::ALL {
        let source = surface_shader_variant(variant);
        assert_eq!(source.contains("rot_area_light"), variant.light_shapes);
        let module = wgpu::naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{variant:?}: {error:?}"));
    }
}

#[test]
fn a_scene_without_area_lights_packs_no_shape() {
    let packed = lit([Light::point(None), Light::spot(None)]).unwrap();
    assert_eq!(packed.shapes, Shapes::default());
    assert!(packed
        .local_lights
        .iter()
        .all(|light| light.params[0] >= 0.0));
    // The outer edge's cosine, below what marks an Area Light's one tile.
    assert!(packed
        .local_lights
        .iter()
        .all(|light| light.params[2] <= 1.0));
}

#[test]
fn area_lights_point_at_their_shapes_after_the_local_lights() {
    let disc = AreaShape::Disc { radius: 2.0 };
    let mut off = area(WINDOW, false, false);
    off.enabled = false;
    let packed = lit([
        area(WINDOW, false, true),
        Light::point(None),
        off.clone(),
        area(disc, true, true),
    ])
    .unwrap();
    assert_eq!(packed.local_lights.len(), 3);
    assert_eq!(packed.uniform.mode_counts[1], 3);
    let row = |light: usize| (-packed.local_lights[light].params[0]) as usize - 1;
    assert_eq!(row(0), 3);
    assert_eq!(row(2), 4);
    let [window, round] = &packed.shapes.rows[..] else {
        panic!("two shapes");
    };
    assert_eq!(window.position_range[3], 1.5);
    assert_eq!(window.color_inv_range_sq[3], 0.5);
    assert_eq!(window.spot_axis_outer[..2], [4.0, 0.0]);
    assert!((window.spot_axis_outer[2] - 1.0 / 3.0).abs() < 1e-6);
    assert_eq!(round.spot_axis_outer[..2], [16.0, 1.0]);
    // Culled by a sphere around the whole shape's reach.
    assert!((packed.local_lights[0].position_range[3] - (6.0 + 2.5_f32.sqrt())).abs() < 1e-5);
    assert_eq!(packed.local_lights[2].position_range[3], 8.0);
    // One shadow tile for one side, a point's six for both.
    assert!(packed.local_shadow_casters[0].is_spot);
    assert_eq!(packed.local_lights[0].params[2], 2.0);
    assert!(!packed.local_shadow_casters[1].is_spot);
    assert_eq!(packed.local_lights[2].params[2], 0.0);
    // One that is off draws with the same shader, so turning it on is ready.
    let waiting = lit([off]).unwrap();
    assert!(waiting.shapes.used && waiting.shapes.rows.is_empty());
}

#[test]
fn the_legacy_shader_draws_an_area_light_as_a_wide_spot_or_a_point() {
    let one = pack_local_light(&area(WINDOW, false, false));
    assert_eq!(one.spot_cone.unwrap()[3], 2.0);
    let both = pack_local_light(&area(WINDOW, true, false));
    assert!(both.spot_cone.is_none());
    assert_eq!(both.inv_width, 0.0);
}

#[test]
fn the_lobe_table_holds_sensible_fits_everywhere() {
    let texels = (TABLE * TABLE) as usize;
    assert_eq!(LOBE_TABLES.len(), texels * 16);
    let read = |image: usize, texel: usize, lane: usize| {
        let at = (image * texels + texel) * 8 + lane * 2;
        half::f16::from_le_bytes([LOBE_TABLES[at], LOBE_TABLES[at + 1]]).to_f32()
    };
    for texel in 0..texels {
        for lane in 0..4 {
            assert!(read(0, texel, lane).is_finite());
        }
        let [a, b, c, d] = [0, 1, 2, 3].map(|lane| read(0, texel, lane));
        let [e, whole, schlick] = [0, 1, 2].map(|lane| read(1, texel, lane));
        assert!(c * (a * e - b * d) > 0.0, "texel {texel} keeps its side");
        assert!((0.25..=1.2).contains(&whole), "texel {texel}: {whole}");
        assert!((0.0..=whole).contains(&schlick), "texel {texel}: {schlick}");
    }
}
