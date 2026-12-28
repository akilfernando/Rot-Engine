//! Shadow Distance: cascades fitted to the authored reach, and the fade;
//! Softness: the filter inputs the shaders read.
use super::*;
use crate::shadow_gpu::fade_start;

fn corners() -> Vec<Vec3> {
    let (min, max) = (Vec3::new(-40.0, -2.0, -80.0), Vec3::new(40.0, 12.0, 20.0));
    (0..8)
        .map(|i| {
            Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            )
        })
        .collect()
}

fn fit(reach: Option<f32>, far: f32) -> (Vec<CascadeFit>, f32) {
    let view = Mat4::look_at_rh(Vec3::new(0.0, 4.0, 15.0), Vec3::ZERO, Vec3::Y);
    let proj = Mat4::perspective_rh(60.0_f32.to_radians(), 16.0 / 9.0, 0.1, far);
    fit_cascaded_directional_shadows_within(
        &corners(),
        Vec3::new(0.4, 0.8, 0.2),
        view,
        proj,
        2048,
        reach,
        0.0,
    )
    .unwrap()
}

#[test]
fn cascades_fit_the_shadow_distance_with_the_same_splits_and_snapping() {
    // Unset keeps the automatic reach exactly.
    let automatic = fit(None, 200.0);
    assert_eq!(
        automatic,
        fit_cascaded_directional_shadows(
            &corners(),
            Vec3::new(0.4, 0.8, 0.2),
            Mat4::look_at_rh(Vec3::new(0.0, 4.0, 15.0), Vec3::ZERO, Vec3::Y),
            Mat4::perspective_rh(60.0_f32.to_radians(), 16.0 / 9.0, 0.1, 200.0),
            2048,
        )
        .unwrap()
    );
    let mut previous_texel = 0.0;
    for distance in [5.0_f32, 10.0, 40.0, 150.0] {
        let (cascades, reach) = fit(Some(distance), 200.0);
        assert!((reach - distance).abs() < 1e-3, "{distance}: {reach}");
        assert_eq!(cascades.len(), MAX_CSM_CASCADES);
        assert!((cascades[3].split_far - distance).abs() < 1e-3);
        // The split scheme is the automatic one, scaled to the new reach:
        // the first split's share of the reach follows the same formula.
        let near = 0.1_f64;
        let expected_first = 0.7 * near * (f64::from(distance) / near).powf(0.25)
            + 0.3 * (near + (f64::from(distance) - near) * 0.25);
        assert!((f64::from(cascades[0].split_far) - expected_first).abs() < 1e-3);
        for pair in cascades.windows(2) {
            assert!(pair[0].split_far < pair[1].split_far);
        }
        // A longer reach spreads each texel wider.
        let texel = cascades[3].world_units_per_texel;
        assert!(texel > previous_texel, "{distance}: {texel}");
        previous_texel = texel;
        // Texel snapping: the light-space origin sits on a whole texel.
        for cascade in &cascades {
            let half_width = cascade.world_units_per_texel * 1024.0;
            let origin = f64::from(cascade.view_projection.w_axis.x) * half_width
                / cascade.world_units_per_texel;
            assert!((origin - origin.round()).abs() < 1e-2, "{origin}");
        }
    }
    // The camera's far plane still bounds the reach.
    assert!((fit(Some(500.0), 120.0).1 - 120.0).abs() < 1e-2);
}

#[test]
fn shadows_fade_over_the_last_tenth_of_an_authored_distance_only() {
    assert_eq!(fade_start(None, 87.0), 0.0, "automatic keeps its cut");
    assert!((fade_start(Some(10.0), 10.0) - 9.0).abs() < 1e-6);
    assert!((fade_start(Some(500.0), 120.0) - 108.0).abs() < 1e-4);
}

#[test]
fn softness_reaches_the_shader_inputs_and_zero_keeps_them_off() {
    use crate::lighting_gpu::LocalShadowCaster;
    use crate::shadow_gpu::local_soft;
    let caster = |softness: f32| LocalShadowCaster {
        light_index: 0,
        is_spot: true,
        position: Vec3::ZERO,
        incoming_axis: Vec3::NEG_Y,
        range: 10.0,
        outer_degrees: 45.0,
        depth_bias_texels: 1.0,
        normal_bias_texels: 0.0,
        softness,
        excluded_layers: 0,
    };
    // Zero is today's 3x3 filter: the shader's branch reads a zero radius.
    assert_eq!(
        local_soft(&caster(0.0), std::f32::consts::FRAC_PI_2),
        [0.0; 4]
    );
    let [radius, per_metre, ..] = local_soft(&caster(1.0), std::f32::consts::FRAC_PI_2);
    assert_eq!(radius, rot_scene::MAX_SOFTNESS_TEXELS);
    // A 90 degree tile 512 texels wide: 2 / 512 metres per texel per metre.
    assert!((per_metre - 2.0 / 512.0).abs() < 1e-6);
    assert_eq!(local_soft(&caster(0.5), 1.0)[0], 2.0);
    // A wider filter keeps a wider border inside each cascade; zero keeps
    // the fit unchanged.
    let view = Mat4::look_at_rh(Vec3::new(0.0, 4.0, 15.0), Vec3::ZERO, Vec3::Y);
    let proj = Mat4::perspective_rh(1.0, 16.0 / 9.0, 0.1, 200.0);
    let wide = |filter| {
        fit_cascaded_directional_shadows_within(
            &corners(),
            Vec3::new(0.4, 0.8, 0.2),
            view,
            proj,
            2048,
            None,
            filter,
        )
        .unwrap()
        .0[0]
            .world_units_per_texel
    };
    assert!(wide(4.0) > wide(0.0));
}
