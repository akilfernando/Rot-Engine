use super::*;
use std::f32::consts::PI;

const LIT: Response = Response::Lit { diffuse: 0.96 / PI };

fn sky() -> Sky {
    let sky = rot_scene::Sky {
        zenith: [0.11, 0.28, 0.63],
        horizon: [0.45, 0.69, 0.9],
        ground: [0.08, 0.12, 0.18],
        intensity: 0.95,
        show_backdrop: true,
    };
    Sky(crate::ibl_gpu::sky_radiance_sh(
        sky,
        &crate::lighting_gpu::LightingPacket::authored_dark(),
        None,
    ))
}

/// The real-time diffuse sky for a normal: what an unbaked surface gets.
fn sky_irradiance(sky: &Sky, normal: Vec3) -> Vec3 {
    let sh = crate::ibl_gpu::convolve_sh(sky.0);
    crate::ibl_gpu::eval_sh_irradiance(&sh, normal)
}

/// A square of `cells` by `cells` quads, `size` wide, at `centre`, facing
/// `normal` (+Y, -Y, or a horizontal axis).
fn panel(centre: Vec3, size: f32, cells: u32, normal: Vec3, color: Vec3) -> Surface {
    let (u, v) = if normal.y.abs() > 0.5 {
        (Vec3::X, Vec3::Z * -normal.y.signum())
    } else {
        let u = Vec3::Y.cross(normal);
        (u, Vec3::Y)
    };
    let mut positions = Vec::new();
    for row in 0..=cells {
        for column in 0..=cells {
            let s = column as f32 / cells as f32 - 0.5;
            let t = row as f32 / cells as f32 - 0.5;
            positions.push(centre + (u * s + v * t) * size);
        }
    }
    let mut indices = Vec::new();
    let width = cells + 1;
    for row in 0..cells {
        for column in 0..cells {
            let a = row * width + column;
            let (b, c, d) = (a + 1, a + width + 1, a + width);
            indices.extend([a, b, c, a, c, d]);
        }
    }
    // Counter-clockwise about `normal`.
    let geometric = (positions[1] - positions[0]).cross(positions[width as usize] - positions[0]);
    if geometric.dot(normal) < 0.0 {
        for triangle in indices.as_chunks_mut::<3>().0 {
            triangle.swap(1, 2);
        }
    }
    Surface {
        normals: vec![normal; positions.len()],
        positions,
        indices,
        albedo: Vec::new(),
        color,
        emission: Vec3::ZERO,
        response: LIT,
        double_sided: false,
        casts_shadows: true,
        receives: true,
    }
}

/// A closed box from `min` to `max` with outward faces.
fn block(min: Vec3, max: Vec3, color: Vec3) -> Surface {
    let centre = (min + max) * 0.5;
    let half = (max - min) * 0.5;
    let mut surface = Surface {
        positions: Vec::new(),
        normals: Vec::new(),
        indices: Vec::new(),
        albedo: Vec::new(),
        color,
        emission: Vec3::ZERO,
        response: LIT,
        double_sided: false,
        casts_shadows: true,
        receives: false,
    };
    for (normal, u, v) in [
        (Vec3::X, -Vec3::Z, Vec3::Y),
        (-Vec3::X, Vec3::Z, Vec3::Y),
        (Vec3::Y, Vec3::X, -Vec3::Z),
        (-Vec3::Y, Vec3::X, Vec3::Z),
        (Vec3::Z, Vec3::X, Vec3::Y),
        (-Vec3::Z, -Vec3::X, Vec3::Y),
    ] {
        let base = surface.positions.len() as u32;
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            surface
                .positions
                .push(centre + (normal + u * x + v * y) * half);
            surface.normals.push(normal);
        }
        surface
            .indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    surface
}

fn bake(input: &Input, threads: usize) -> Traced {
    trace(
        input,
        NonZeroUsize::new(threads).unwrap(),
        &AtomicBool::new(false),
        &AtomicUsize::new(0),
    )
    .unwrap()
}

/// The value of the receiving surface's vertex nearest `point`.
fn value_near(input: &Input, traced: &Traced, surface: usize, point: Vec3) -> Vec3 {
    let (_, first) = traced
        .spans
        .iter()
        .find(|(index, _)| *index == surface)
        .copied()
        .unwrap();
    let positions = &input.surfaces[surface].positions;
    let nearest = (0..positions.len())
        .min_by(|&a, &b| {
            positions[a]
                .distance_squared(point)
                .total_cmp(&positions[b].distance_squared(point))
        })
        .unwrap();
    Vec3::from_array(traced.values[first + nearest])
}

/// A floor with a slab over one end, a red wall lit by a sun beside the
/// other, and the sky.
fn yard() -> Input {
    let floor = panel(Vec3::ZERO, 8.0, 16, Vec3::Y, Vec3::splat(0.7));
    let slab = block(
        Vec3::new(-4.5, 0.5, -4.5),
        Vec3::new(-1.0, 0.7, 4.5),
        Vec3::splat(0.5),
    );
    let mut wall = block(
        Vec3::new(3.0, 0.0, -4.0),
        Vec3::new(3.3, 3.0, 4.0),
        Vec3::new(0.9, 0.05, 0.05),
    );
    wall.receives = true;
    Input {
        cookies: Default::default(),
        surfaces: vec![floor, slab, wall],
        lights: vec![Light::Directional {
            // Low from -X: it lights the wall's west face.
            to_light: Vec3::new(-1.0, 0.35, 0.0).normalize(),
            color: Vec3::splat(4.0),
        }],
        sky: Some(sky()),
    }
}

/// The wall's bounce on the floor comes from the sun alone: a black picture
/// takes it away, a white one changes nothing and a red one colours it.
#[test]
fn a_suns_cookie_colours_the_bounce_it_bakes() {
    let mut input = yard();
    input.sky = None;
    let sum = |input: &Input| {
        bake(input, 1)
            .values
            .iter()
            .fold(Vec3::ZERO, |sum, value| sum + Vec3::from_array(*value))
    };
    let whole = sum(&input);
    assert!(whole.x > 0.0);
    let mut through = |color: [f32; 3]| {
        let picture = crate::bake_cookie::Picture {
            width: 1,
            height: 1,
            texels: vec![color.into()],
        };
        input.cookies = std::iter::once((
            0,
            crate::bake_cookie::Cookie {
                right: Vec3::X,
                up: Vec3::Y,
                origin: Vec3::ZERO,
                scale: 1.0,
                spot: false,
                picture: std::sync::Arc::new(picture),
            },
        ))
        .collect();
        sum(&input)
    };
    assert_eq!(through([1.0; 3]), whole);
    assert_eq!(through([0.0; 3]), Vec3::ZERO);
    let red = through([1.0, 0.0, 0.0]);
    assert!((red.x - whole.x).abs() < 1e-4 * whole.x && red.y == 0.0);
}

#[test]
fn baked_lighting_is_byte_identical_for_repeats_and_any_thread_count() {
    let input = yard();
    let one = bake(&input, 1);
    let again = bake(&input, 1);
    let many = bake(&input, 7);
    let three = bake(&input, 3);
    let bits = |traced: &Traced| -> Vec<u32> {
        traced
            .values
            .iter()
            .flatten()
            .map(|value| value.to_bits())
            .collect()
    };
    assert_eq!(receiving_vertices(&input), one.values.len());
    assert!(one.values.len() > CHUNK, "several chunks");
    assert_eq!(bits(&one), bits(&again));
    assert_eq!(bits(&one), bits(&many));
    assert_eq!(bits(&one), bits(&three));
    assert_eq!(one, many);
}

#[test]
fn baked_lighting_of_an_open_upward_vertex_matches_the_sky() {
    let sky = sky();
    let input = Input {
        cookies: Default::default(),
        surfaces: vec![panel(Vec3::ZERO, 2.0, 1, Vec3::Y, Vec3::ONE)],
        lights: Vec::new(),
        sky: Some(sky),
    };
    let traced = bake(&input, 2);
    let expected = sky_irradiance(&sky, Vec3::Y);
    for value in &traced.values {
        let value = Vec3::from_array(*value);
        let error = ((value - expected) / expected).abs().max_element();
        assert!(
            error < 0.02,
            "baked {value} against the sky's {expected}: {error}"
        );
    }
}

#[test]
fn baked_lighting_darkens_a_vertex_under_a_slab() {
    let input = yard();
    let traced = bake(&input, 2);
    let open = value_near(&input, &traced, 0, Vec3::new(1.0, 0.0, 0.0));
    let covered = value_near(&input, &traced, 0, Vec3::new(-3.0, 0.0, 0.0));
    assert!(
        covered.max_element() < open.max_element() * 0.5,
        "under the slab {covered}, in the open {open}"
    );
}

#[test]
fn baked_lighting_turns_a_vertex_beside_a_lit_red_wall_red() {
    let mut input = yard();
    // Without the sky the floor's light is the wall's bounce alone.
    input.sky = None;
    let traced = bake(&input, 2);
    let beside = value_near(&input, &traced, 0, Vec3::new(2.5, 0.0, 0.0));
    assert!(
        beside.x > 0.01 && beside.x > 4.0 * beside.y && beside.x > 4.0 * beside.z,
        "beside the red wall {beside}"
    );
    // The same floor with the sky: red still leads beside the wall, not in
    // the open middle.
    let traced = bake(&yard(), 2);
    let beside = value_near(&input, &traced, 0, Vec3::new(2.5, 0.0, 0.0));
    let middle = value_near(&input, &traced, 0, Vec3::new(0.5, 0.0, 0.0));
    let redness = |value: Vec3| value.x / value.z;
    assert!(
        redness(beside) > redness(middle) * 1.2,
        "beside {beside}, middle {middle}"
    );
}

#[test]
fn baked_lighting_moves_a_vertex_buried_in_a_wall_out() {
    // A floor whose west edge runs into a thick wall, as cube rooms do.
    let floor = panel(Vec3::ZERO, 4.0, 1, Vec3::Y, Vec3::splat(0.7));
    let wall = block(
        Vec3::new(-2.3, -0.5, -3.0),
        Vec3::new(-1.7, 2.0, 3.0),
        Vec3::splat(0.6),
    );
    let input = Input {
        cookies: Default::default(),
        surfaces: vec![floor, wall],
        lights: Vec::new(),
        sky: Some(sky()),
    };
    let traced = bake(&input, 2);
    assert_eq!(traced.nudged, 2, "both west corners sit inside the wall");
    assert_eq!(traced.rejected, 0);
    let buried = value_near(&input, &traced, 0, Vec3::new(-2.0, 0.0, 0.0));
    let open = value_near(&input, &traced, 0, Vec3::new(2.0, 0.0, 0.0));
    assert!(
        buried.max_element() > 0.1 * open.max_element(),
        "{buried} {open}"
    );
    assert!(buried.max_element() < open.max_element(), "{buried} {open}");
}

#[test]
fn baked_lighting_stops_when_cancelled() {
    let cancel = AtomicBool::new(true);
    let progress = AtomicUsize::new(0);
    assert_eq!(
        trace(&yard(), NonZeroUsize::new(2).unwrap(), &cancel, &progress),
        Err(Cancelled)
    );
    assert_eq!(progress.load(Ordering::Relaxed), 0);
}

#[test]
fn baked_lighting_takes_emission_and_lights_from_hits() {
    // A floor in a closed dark box whose ceiling glows amber.
    let floor = panel(Vec3::ZERO, 2.0, 2, Vec3::Y, Vec3::splat(0.5));
    let mut ceiling = panel(Vec3::new(0.0, 1.0, 0.0), 2.0, 1, -Vec3::Y, Vec3::ZERO);
    ceiling.emission = Vec3::new(1.0, 0.45, 0.08);
    ceiling.receives = false;
    let input = Input {
        cookies: Default::default(),
        surfaces: vec![floor, ceiling],
        lights: Vec::new(),
        sky: None,
    };
    let traced = bake(&input, 1);
    let middle = value_near(&input, &traced, 0, Vec3::ZERO);
    assert!(
        middle.x > 0.3 && middle.x > middle.y && middle.y > middle.z,
        "{middle}"
    );
}

#[test]
fn a_point_inside_a_closed_block_is_buried_and_one_beside_it_is_not() {
    let input = Input {
        cookies: Default::default(),
        surfaces: vec![block(Vec3::splat(-1.0), Vec3::splat(1.0), Vec3::ONE)],
        lights: Vec::new(),
        sky: None,
    };
    let points = [
        Vec3::ZERO,
        Vec3::new(0.5, -0.9, 0.2),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(0.0, 5.0, 0.0),
    ];
    assert_eq!(buried(&input, &points), [true, true, false, false]);
    let mut open = input.clone();
    open.surfaces[0].double_sided = true;
    assert_eq!(
        buried(&open, &points[..1]),
        [false],
        "two-sided walls are seen"
    );
}

fn mesh_of(surface: &Surface) -> rot_assets::Mesh {
    rot_assets::Mesh {
        vertices: surface
            .positions
            .iter()
            .zip(&surface.normals)
            .map(|(position, normal)| rot_assets::Vertex {
                position: position.to_array(),
                normal: normal.to_array(),
            })
            .collect(),
        indices: surface.indices.clone(),
        texcoords: None,
        tangents: None,
        skin_joints: None,
        skin_weights: None,
        colors: None,
        shapes: Vec::new(),
        terrain: false,
    }
}

/// An 8 metre floor of one quad under the sky, with a thin slab 2 cm over
/// its west half, laid out at 8 texels a metre.
fn ledge() -> (Input, Vec<Option<Layout>>) {
    let floor = panel(Vec3::ZERO, 8.0, 1, Vec3::Y, Vec3::splat(0.7));
    let slab = block(
        Vec3::new(-4.5, 0.02, -4.5),
        Vec3::new(0.0, 0.04, 4.5),
        Vec3::splat(0.5),
    );
    let layout = crate::lightmap_layout::layout(&mesh_of(&floor), [8.0; 3]).unwrap();
    let input = Input {
        cookies: Default::default(),
        surfaces: vec![floor, slab],
        lights: Vec::new(),
        sky: Some(sky()),
    };
    (input, vec![Some(layout), None])
}

/// The floor's lightmap at world `x`, `z`, blended as the fragment stage
/// blends it.
fn lightmap_at(input: &Input, layout: &Layout, traced: &Traced, x: f32, z: f32) -> Vec3 {
    let corner = |at: Vec3| {
        let index = input.surfaces[0]
            .positions
            .iter()
            .position(|p| p.distance(at) < 1e-4)
            .unwrap();
        glam::Vec2::from_array(layout.coords[index].unwrap())
    };
    let (origin, east, south) = (
        corner(Vec3::new(-4.0, 0.0, -4.0)),
        corner(Vec3::new(4.0, 0.0, -4.0)),
        corner(Vec3::new(-4.0, 0.0, 4.0)),
    );
    let at = origin + (east - origin) * ((x + 4.0) / 8.0) + (south - origin) * ((z + 4.0) / 8.0);
    let first = traced.maps[0].1;
    let texel = |tx: i64, ty: i64| {
        let tx = tx.clamp(0, i64::from(layout.width) - 1) as usize;
        let ty = ty.clamp(0, i64::from(layout.height) - 1) as usize;
        Vec3::from_array(traced.values[first + ty * layout.width as usize + tx])
    };
    let t = at - glam::Vec2::splat(0.5);
    let (low, f) = (t.floor(), t - t.floor());
    let (lx, ly) = (low.x as i64, low.y as i64);
    let top = texel(lx, ly).lerp(texel(lx + 1, ly), f.x);
    let bottom = texel(lx, ly + 1).lerp(texel(lx + 1, ly + 1), f.x);
    top.lerp(bottom, f.y)
}

#[test]
fn baked_lightmap_shows_a_shadow_edge_the_vertices_miss() {
    let (input, layouts) = ledge();
    let progress = AtomicUsize::new(0);
    let traced = trace_with_lightmaps(
        &input,
        &layouts,
        NonZeroUsize::new(3).unwrap(),
        &AtomicBool::new(false),
        &progress,
    )
    .unwrap();
    let layout = layouts[0].as_ref().unwrap();
    assert_eq!(progress.load(Ordering::Relaxed), work(&input, &layouts));
    assert_eq!(traced.maps, [(0, 4)]);
    assert_eq!(traced.values.len(), 4 + layout.texels() as usize);
    let open = lightmap_at(&input, layout, &traced, 3.0, 0.0).y;
    let under = lightmap_at(&input, layout, &traced, -3.0, 0.0).y;
    assert!(under < open * 0.2, "under the slab {under}, open {open}");
    // From 20% to 80% of the step within two texels, a quarter metre.
    let level = |x: f32| (lightmap_at(&input, layout, &traced, x, 0.0).y - under) / (open - under);
    let steps: Vec<f32> = (-16..=16).map(|step| step as f32 / 32.0).collect();
    let rise = steps.iter().find(|&&x| level(x) > 0.2).copied().unwrap();
    let top = steps.iter().find(|&&x| level(x) > 0.8).copied().unwrap();
    eprintln!("lightmap edge: 20% at {rise} m, 80% at {top} m");
    assert!(top - rise <= 0.25, "{rise}..{top}");
    assert!(rise > -0.25 && top < 0.25, "{rise}..{top}");

    // The four vertices blend one gradient across the whole floor.
    let vertex = |x: f32| {
        let west = value_near(&input, &traced, 0, Vec3::new(-4.0, 0.0, 0.0)).y;
        let east = value_near(&input, &traced, 0, Vec3::new(4.0, 0.0, 0.0)).y;
        west + (east - west) * (x + 4.0) / 8.0
    };
    assert!(
        (vertex(0.5) - vertex(-0.5)) < (open - under) * 0.2,
        "the per-vertex bake has no edge"
    );

    // Byte-identical for any thread count.
    let one = trace_with_lightmaps(
        &input,
        &layouts,
        NonZeroUsize::new(1).unwrap(),
        &AtomicBool::new(false),
        &AtomicUsize::new(0),
    )
    .unwrap();
    assert_eq!(one, traced);
}

#[test]
fn baked_lightmap_fills_every_texel_of_its_charts() {
    // The open floor alone: every texel of its chart, border included,
    // holds about the sky's light, none of them the black of an untraced
    // texel.
    let (mut input, layouts) = ledge();
    input.surfaces.truncate(1);
    let traced = trace_with_lightmaps(
        &input,
        &layouts[..1],
        NonZeroUsize::new(2).unwrap(),
        &AtomicBool::new(false),
        &AtomicUsize::new(0),
    )
    .unwrap();
    let layout = layouts[0].as_ref().unwrap();
    let first = traced.maps[0].1;
    let sky = sky_irradiance(&sky(), Vec3::Y);
    for (texel, owner) in layout.owners().iter().enumerate() {
        assert_ne!(*owner, u32::MAX, "one chart fills the floor's lightmap");
        let value = Vec3::from_array(traced.values[first + texel]);
        assert!(
            (value - sky).abs().max_element() < sky.max_element() * 0.1,
            "texel {texel}: {value}, sky {sky}"
        );
    }
}
