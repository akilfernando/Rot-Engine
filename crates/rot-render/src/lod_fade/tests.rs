use super::*;

const PIXELS: u32 = 16;

/// The pixels of a 16 by 16 square a share draws.
fn drawn(share: Share, phase: u32) -> Vec<bool> {
    (0..PIXELS * PIXELS)
        .map(|at| share.draws([at % PIXELS, at / PIXELS], phase))
        .collect()
}

/// At every step of a fade, and for every offset of the pattern, each pixel
/// belongs to one of the two levels.
#[test]
fn every_pixel_has_exactly_one_level() {
    for swapped in [false, true] {
        let mut before = 0;
        for step in 0..=100 {
            let arriving = Share::arriving(step as f32 / 100.0, swapped);
            for draw in 0..8 {
                let phase = phase(draw) as u32;
                let (new, old) = (drawn(arriving, phase), drawn(arriving.other(), phase));
                assert!(
                    new.iter().zip(&old).all(|(new, old)| new != old),
                    "{arriving:?} at {phase}"
                );
                // The arriving level's pixels grow evenly from draw to draw.
                let count = new.iter().filter(|drawn| **drawn).count();
                assert_eq!(count % 4, 0, "each 8 by 8 tile alike");
                if draw == 0 {
                    assert!(count >= before, "the arriving level only grows");
                    before = count;
                }
            }
        }
        let ends = [0.0, 1.0].map(|progress| Share::arriving(progress, swapped));
        let counts = ends.map(|share| drawn(share, 0).iter().filter(|drawn| **drawn).count());
        assert_eq!(counts, [4, 252], "both levels draw through the whole fade");
    }
    // Nonsense stays a pattern.
    for progress in [f32::NAN, -3.0, 7.0, f32::INFINITY] {
        let share = Share::arriving(progress, false);
        assert!(drawn(share, 0).iter().any(|drawn| *drawn));
        assert!(drawn(share, 0).iter().any(|drawn| !drawn));
    }
}

/// A fade that turns back starts from the pixels it had.
#[test]
fn turning_back_changes_no_pixel_at_that_moment() {
    for ranks in 1..RANKS {
        let progress = ranks as f32 / RANKS as f32;
        let there = Share::arriving(progress, false);
        let back = Share::arriving(1.0 - progress, true);
        assert_eq!(back, there.other(), "at {progress}");
        assert_eq!(Share::arriving(progress, false), back.other());
    }
}

/// The ranks are a Bayer matrix, and the eight offsets of a still frame give
/// each pixel each level by its share.
#[test]
fn the_pattern_is_even_over_the_tile_and_over_eight_draws() {
    let mut ranks: Vec<u32> = (0..64).map(|at| rank([at % 8, at / 8])).collect();
    assert_eq!(ranks[..4], [0, 32, 8, 40]);
    assert_eq!(ranks[8..12], [48, 16, 56, 24]);
    ranks.sort_unstable();
    assert!(ranks.into_iter().eq(0..64));

    let mut phases: Vec<u32> = (0..8).map(|draw| phase(draw) as u32).collect();
    assert_eq!(phases[0], 0, "the first draw has the pattern without TAA");
    phases.sort_unstable();
    assert_eq!(phases, [0, 8, 16, 24, 32, 40, 48, 56]);
    for eighth in 1..8 {
        let share = Share::arriving(eighth as f32 / 8.0, false);
        for at in 0..64 {
            let shown = (0..8)
                .filter(|draw| share.draws([at % 8, at / 8], phase(*draw) as u32))
                .count();
            assert_eq!(shown, eighth, "pixel {at}");
        }
    }
}

/// The lane reads as a small whole number, never as a value a shader could
/// change on the way, and marks its row.
#[test]
fn a_share_fits_the_spare_lane() {
    for ranks in 1..RANKS {
        for swapped in [false, true] {
            let share = Share::arriving(ranks as f32 / RANKS as f32, swapped);
            let bits = share.lane().to_bits();
            assert_eq!(bits & 127, share.cut);
            assert_eq!(bits & UPPER != 0, share.upper);
            assert!(bits & FADES != 0 && bits < 1 << 9);
        }
    }
}

fn valid(shader: &str) -> wgpu::naga::Module {
    let module = wgpu::naga::front::wgsl::parse_str(shader)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(shader)));
    wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{error:?}"));
    module
}

/// Every surface variant, one with a material's functions and the legacy
/// shader take the test and add no binding.
#[test]
fn fading_shaders_validate_and_bind_what_the_scene_shaders_do() {
    let material = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {\n    return base * fract(uv.x);\n}\n";
    let bindings = |module: &wgpu::naga::Module| {
        let mut bindings: Vec<_> = module
            .global_variables
            .iter()
            .filter_map(|(_, variable)| variable.binding)
            .map(|binding| (binding.group, binding.binding))
            .collect();
        bindings.sort_unstable();
        bindings
    };
    for variant in LocalVariant::ALL {
        let surface = crate::surface_shader_variant(variant);
        let composed = crate::material_shader::composed_with_surface(material, surface).unwrap();
        for source in [surface.to_owned(), composed] {
            let ordinary = valid(&source);
            let fading = valid(&surface_fade(source));
            assert_eq!(bindings(&fading), bindings(&ordinary));
        }
    }
    let ordinary = valid(crate::default_shader());
    assert_eq!(bindings(&valid(&legacy_fade())), bindings(&ordinary));
}
