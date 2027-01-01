use super::*;
use crate::terrain_chunks::CHUNK;
use glam::{Quat, Vec2};
use rot_assets::{Terrain, TerrainNoise, TerrainPaintRules, TerrainShape};

const PIXELS: [f32; 2] = [1920.0, 1080.0];

/// Hills 40 units high, a sample each unit, with a little roughness.
fn hills(samples: usize) -> Terrain {
    let side = (samples - 1) as f32;
    let mut terrain = Terrain::flat([side, side], 100.0, samples, samples).unwrap();
    let mix = |a: f32, b: f32| (a.sin() + b.cos()) * 0.25 + 0.5;
    for row in 0..samples {
        for column in 0..samples {
            let (x, z) = (column as f32, row as f32);
            let height = mix(x * 0.05, z * 0.04) * 0.4 + mix(x * 1.3 + z, z * 0.9 - x) * 0.002;
            terrain.heights[row * samples + column] = (height * 65_535.0) as u16;
        }
    }
    terrain
}

fn detail(terrain: &Terrain) -> (Arc<Mesh>, Arc<TerrainDetail>) {
    let mesh = Arc::new(terrain.to_mesh().unwrap());
    let detail = terrain_detail(&mesh).expect("a terrain");
    (mesh, detail)
}

fn camera(eye: Vec3, target: Vec3, bias: f32) -> DetailView {
    let clip = Mat4::perspective_rh(1.0, PIXELS[0] / PIXELS[1], 0.1, 5000.0)
        * Mat4::look_at_rh(eye, target, Vec3::Y);
    DetailView::new(clip, eye.extend(1.0).to_array(), PIXELS, bias)
}

/// Every place on one chunk's triangles where samples lie, and halfway
/// between them: column and row, and the three corners with their shares.
fn places(
    detail: &TerrainDetail,
    columns: usize,
    chunk: usize,
    steps: &[usize],
    mut visit: impl FnMut([f32; 2], [(usize, f32); 3]),
) {
    let mut indices = Vec::new();
    detail.chunks.triangles(chunk, steps, &mut indices);
    for triangle in indices.as_chunks::<3>().0 {
        let corners = triangle.map(|index| {
            let index = index as usize;
            [2 * (index % columns) as i32, 2 * (index / columns) as i32]
        });
        let [a, b, c] = corners;
        let turn = |p: [i32; 2], q: [i32; 2], r: [i32; 2]| {
            (r[0] - p[0]) * (q[1] - p[1]) - (q[0] - p[0]) * (r[1] - p[1])
        };
        let whole = turn(a, b, c) as f32;
        let range = |axis: usize| {
            let along = corners.map(|corner| corner[axis]);
            *along.iter().min().unwrap()..=*along.iter().max().unwrap()
        };
        for y in range(1) {
            for x in range(0) {
                let shares = [turn([x, y], b, c), turn(a, [x, y], c), turn(a, b, [x, y])];
                if shares.iter().all(|&share| share >= 0) {
                    visit(
                        [x as f32 * 0.5, y as f32 * 0.5],
                        [0, 1, 2].map(|corner| {
                            (triangle[corner] as usize, shares[corner] as f32 / whole)
                        }),
                    );
                }
            }
        }
    }
}

/// The full and the drawn ground at every place, in the terrain's own space.
fn both_grounds(
    terrain: &Terrain,
    mesh: &Mesh,
    detail: &TerrainDetail,
    chunk: usize,
    steps: &[usize],
    mut visit: impl FnMut(Vec3, Vec3),
) {
    let apart = [
        terrain.size[0] / (terrain.columns - 1) as f32,
        terrain.size[1] / (terrain.rows - 1) as f32,
    ];
    places(
        detail,
        terrain.columns,
        chunk,
        steps,
        |[column, row], corners| {
            let x = column * apart[0] - terrain.size[0] * 0.5;
            let z = row * apart[1] - terrain.size[1] * 0.5;
            let drawn: f32 = corners
                .iter()
                .map(|&(index, share)| mesh.vertices[index].position[1] * share)
                .sum();
            let full = terrain.mesh_height_at_point(x, z).unwrap();
            visit(Vec3::new(x, full, z), Vec3::new(x, drawn, z));
        },
    );
}

#[test]
fn the_drawn_ground_is_within_a_pixel() {
    let terrain = hills(161);
    let (mesh, detail) = detail(&terrain);
    let mut seen = [0_usize; STEPS.len()];
    let mut worst = 0.0_f32;
    let tilted = Mat4::from_scale_rotation_translation(
        Vec3::new(3.0, 1.5, 2.0),
        Quat::from_euler(glam::EulerRot::XYZ, 0.2, 0.7, -0.1),
        Vec3::new(5.0, -20.0, 9.0),
    );
    for world in [Mat4::IDENTITY, tilted] {
        for (eye, target) in [
            (Vec3::new(0.0, 45.0, 0.0), Vec3::new(60.0, 25.0, 40.0)),
            (Vec3::new(-250.0, 60.0, 20.0), Vec3::ZERO),
            (Vec3::new(700.0, 90.0, 900.0), Vec3::new(20.0, 0.0, 0.0)),
            (Vec3::new(1.0, 1500.0, 0.0), Vec3::ZERO),
        ] {
            for bias in [0.5, 1.0, 2.0] {
                let view = camera(eye, target, bias);
                let steps = detail.steps(world, &view);
                let clip = view.clip_from_world * world;
                let on_screen = |point: Vec3| {
                    let at = clip * point.extend(1.0);
                    let at = (at.w > 0.1).then(|| at.truncate().truncate() / at.w)?;
                    (at.abs().max_element() <= 1.0).then(|| at * Vec2::from(PIXELS) * 0.5)
                };
                for (chunk, &step) in steps.iter().enumerate() {
                    seen[STEPS.iter().position(|&known| known == step).unwrap()] += 1;
                    if step == 1 {
                        continue;
                    }
                    both_grounds(&terrain, &mesh, &detail, chunk, &steps, |full, drawn| {
                        if let (Some(full), Some(drawn)) = (on_screen(full), on_screen(drawn)) {
                            let off = full.distance(drawn) * bias;
                            assert!(off < 1.02, "{off} pixels at step {step}");
                            worst = worst.max(off);
                        }
                    });
                }
            }
        }
    }
    assert!(seen.iter().all(|&count| count > 0), "{seen:?}");
    // The choice is not far more careful than it needs to be.
    assert!(worst > 0.3, "{worst}");
}

#[test]
fn no_neighbors_take_a_chunk_past_what_its_step_is_said_to_miss() {
    // Smooth ground, and ground where every sample has a height of its own:
    // only there do more points on a side make a chunk worse.
    let smooth = hills(3 * CHUNK + 1);
    let mut rough = smooth.clone();
    for (index, height) in rough.heights.iter_mut().enumerate() {
        *height = (index * index % 6_553 * 10) as u16;
    }
    for terrain in [smooth, rough] {
        let (mesh, detail) = detail(&terrain);
        for (at, own) in STEPS.into_iter().enumerate().skip(1) {
            for finer in 0..(at + 1).pow(4) {
                let beside = |side: u32| STEPS[finer / (at + 1).pow(side) % (at + 1)];
                let mut steps = [own; 9];
                [steps[3], steps[7], steps[5], steps[1]] = [0, 1, 2, 3].map(beside);
                let said = detail.departures[4][at].0.y;
                let mut most = 0.0_f32;
                both_grounds(&terrain, &mesh, &detail, 4, &steps, |full, drawn| {
                    most = most.max((full.y - drawn.y).abs());
                });
                assert!(most <= said + 1e-3, "{most} of {said} at {steps:?}");
            }
        }
    }
}

/// A flat terrain with the share `share` gives each sample painted layer 1.
fn painted(samples: usize, share: impl Fn(usize, usize) -> u8) -> Terrain {
    let side = (samples - 1) as f32;
    let mut terrain = Terrain::flat([side, side], 10.0, samples, samples).unwrap();
    terrain.weights = Some(
        (0..samples * samples)
            .map(|index| [share(index % samples, index / samples), 0, 0])
            .collect(),
    );
    terrain
}

/// The least paint the drawn triangles show at a sample of `path`: 1 is all
/// of it.
fn path_shown(
    mesh: &Mesh,
    detail: &TerrainDetail,
    samples: usize,
    steps: &[usize],
    path: fn(usize, usize) -> bool,
) -> f32 {
    let colors = mesh.colors.as_ref().unwrap();
    let mut least = f32::INFINITY;
    for chunk in 0..steps.len() {
        places(detail, samples, chunk, steps, |[column, row], corners| {
            if column.fract() == 0.0 && row.fract() == 0.0 && path(column as usize, row as usize) {
                let shown = corners
                    .iter()
                    .map(|&(index, share)| f32::from(colors[index][0]) / 65_535.0 * share)
                    .sum();
                least = least.min(shown);
            }
        });
    }
    least
}

#[test]
fn a_thin_painted_path_stays() {
    let samples = 129;
    // Down a column, across a row and along both diagonals; none of them on
    // the samples a coarser chunk keeps.
    let paths: [fn(usize, usize) -> bool; 4] = [
        |column, _| column == 45,
        |_, row| row == 77,
        |column, row| column == row + 3,
        |column, row| column + row == 101,
    ];
    for (at, path) in paths.into_iter().enumerate() {
        let terrain = painted(samples, |column, row| 255 * u8::from(path(column, row)));
        let (mesh, detail) = detail(&terrain);
        for height in [30.0, 200.0, 800.0, 3000.0] {
            let steps = detail.steps(
                Mat4::IDENTITY,
                &camera(Vec3::new(0.1, height, 0.0), Vec3::ZERO, 1.0),
            );
            assert!(steps.iter().any(|&step| step > 1), "bare ground is coarse");
            // One sample in pixels, seen from straight above.
            let wide = PIXELS[1] * 0.5 / 0.5_f32.tan() / height;
            let shown = path_shown(&mesh, &detail, samples, &steps, path);
            assert!(
                wide < 1.0 || shown > 0.99,
                "{shown} of path {at}, {wide} pixels wide"
            );
        }
        // Far away, where a sample is a twentieth of a pixel, it may go, and
        // the ground is as coarse as it gets.
        let view = camera(Vec3::new(0.1, 20_000.0, 0.0), Vec3::ZERO, 1.0);
        let steps = detail.steps(Mat4::IDENTITY, &view);
        assert!(path_shown(&mesh, &detail, samples, &steps, path) < 0.5);
        assert!(steps.iter().all(|&step| step >= 8), "{steps:?}");

        // 512 by 32 units in a picture of 512 by 32 pixels: a sample is four
        // pixels along X and a quarter of one along Z. A square reaches less
        // far down the picture than the path in it, so that it is small one
        // way says nothing of the other.
        for (size, pixels) in [
            ([512.0, 32.0], [512.0, 32.0]),
            ([32.0, 512.0], [32.0, 512.0]),
        ] {
            let stretched = Terrain {
                size,
                ..terrain.clone()
            };
            let (mesh, detail) = self::detail(&stretched);
            let [x, z] = size.map(|side| side * 0.5);
            let clip = Mat4::orthographic_rh(-x, x, -z, z, 0.1, 500.0)
                * Mat4::look_at_rh(Vec3::Y * 200.0, Vec3::ZERO, Vec3::NEG_Z);
            let view = DetailView::new(clip, [0.0, -1.0, 0.0, 0.0], pixels, 1.0);
            let steps = detail.steps(Mat4::IDENTITY, &view);
            let shown = path_shown(&mesh, &detail, samples, &steps, path);
            assert!(shown > 0.99, "{shown} of path {at} at {size:?}: {steps:?}");
            assert!(steps.iter().any(|&step| step > 1), "bare ground is coarse");
        }
    }
}

#[test]
fn soft_paint_gets_coarser_long_before_a_path_does() {
    let steps = |share: fn(usize, usize) -> u8| {
        let (_, detail) = detail(&painted(129, share));
        let view = camera(Vec3::new(0.1, 200.0, 0.0), Vec3::ZERO, 1.0);
        detail.steps(Mat4::IDENTITY, &view)
    };
    let soft = |column: usize, _: usize| (127.0 + 127.0 * (column as f32 * 0.05).sin()) as u8;
    assert!(steps(soft).iter().all(|&step| step >= 4));
    assert_eq!(steps(|column, _| 255 * (column % 2) as u8), [1; 16]);
}

#[test]
fn rough_light_keeps_its_detail_where_the_height_alone_would_not() {
    // Ripples a hand high: far off they move no pixel, but they shade.
    let mut terrain = Terrain::flat([128.0, 128.0], 10.0, 129, 129).unwrap();
    for (index, height) in terrain.heights.iter_mut().enumerate() {
        *height += 500 * (index % 129 / 2 % 2) as u16;
    }
    let (_, detail) = detail(&terrain);
    let view = camera(Vec3::new(0.0, 5.0, 300.0), Vec3::ZERO, 1.0);
    let Departure(lengths) = detail.departures[5][STEPS.len() - 1];
    let across = view.clip_from_world.y_axis * lengths.y;
    assert!(view.pixels(across, view.depth(detail.boxes[5])) < 1.0);
    let step = detail.steps(Mat4::IDENTITY, &view)[5];
    assert!(step <= 2, "{step}");
}

#[test]
fn lod_bias_distance_and_flat_ground_choose_as_expected() {
    let (_, detail) = detail(&hills(161));
    let eye = Vec3::new(0.0, 60.0, 500.0);
    let sum = |bias: f32, eye: Vec3| -> usize {
        let view = camera(eye, Vec3::ZERO, bias);
        detail.steps(Mat4::IDENTITY, &view).iter().sum()
    };
    assert!(sum(4.0, eye) < sum(1.0, eye) && sum(1.0, eye) < sum(0.25, eye));
    assert!(sum(1.0, eye * 0.2) < sum(1.0, eye) && sum(1.0, eye) < sum(1.0, eye * 8.0));
    // Behind the camera ground is as coarse as its distance allows, and at
    // most as coarse as it is in view, where more is known.
    let ahead = detail.steps(Mat4::IDENTITY, &camera(eye, Vec3::ZERO, 1.0));
    let behind = detail.steps(Mat4::IDENTITY, &camera(eye, eye * 2.0, 1.0));
    assert!(behind
        .iter()
        .zip(&ahead)
        .all(|(behind, ahead)| behind <= ahead));
    assert!(behind.iter().any(|&step| step > 1));
    // Level ground is coarse even underfoot.
    let flat = Terrain::flat([64.0, 64.0], 10.0, 65, 65).unwrap();
    let flat = terrain_detail(&Arc::new(flat.to_mesh().unwrap())).unwrap();
    let near = camera(Vec3::new(0.0, 4.0, 0.0), Vec3::new(9.0, 0.0, 9.0), 1.0);
    assert_eq!(flat.steps(Mat4::IDENTITY, &near), [16; 4]);
    // No sensible camera: draw everything.
    let broken = DetailView::new(Mat4::NAN, [0.0; 4], PIXELS, 1.0);
    assert_eq!(detail.steps(Mat4::IDENTITY, &broken), [1; 25]);
}

#[test]
fn an_orthographic_camera_chooses_by_its_size_alone() {
    let (_, detail) = detail(&hills(161));
    let steps = |size: f32, height: f32| {
        let eye = Vec3::new(0.0, height, 0.1);
        let clip = Mat4::orthographic_rh(-size, size, -size, size, 0.1, 5000.0)
            * Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::NEG_Z);
        let view = DetailView::new(clip, [0.0, -1.0, 0.0, 0.0], [1000.0; 2], 1.0);
        detail.steps(Mat4::IDENTITY, &view)
    };
    assert_eq!(steps(100.0, 200.0), steps(100.0, 2000.0));
    let sum = |size: f32| steps(size, 200.0).iter().sum::<usize>();
    assert!(sum(20.0) < sum(4000.0));
}

#[test]
fn only_a_terrain_has_detail() {
    let terrain = hills(65);
    let mesh = terrain.to_mesh().unwrap();
    assert!(terrain_detail(&Arc::new(mesh.clone())).is_some());
    // An imported model with the same layout, and colors of its own whose
    // alpha cuts holes.
    let mut masked = mesh.clone();
    masked.terrain = false;
    let colors = (0..masked.vertices.len()).map(|at| [u16::MAX, 0, 0, (at % 2) as u16 * 65_535]);
    masked.colors = Some(colors.collect());
    assert!(terrain_detail(&Arc::new(masked)).is_none());
    let sphere = rot_scene::builtin_mesh(rot_scene::Primitive::Sphere);
    assert!(terrain_detail(sphere).is_none());
}

/// The largest terrain with the hills and the paint Shape Terrain makes.
fn shaped() -> Terrain {
    let terrain = Terrain::flat([512.0, 512.0], 100.0, 513, 513).unwrap();
    let rules = TerrainPaintRules {
        ground: 0,
        steep: 1,
        steep_from: 30.0,
        high: 2,
        high_from: 45.0,
    };
    let noise = TerrainShape::Noise {
        noise: TerrainNoise {
            size: 128.0,
            detail: 3,
            ..TerrainNoise::DEFAULT
        },
        height: 40.0,
    };
    terrain
        .shaped(Some(&noise), Some(&rules), &mut |_| true)
        .unwrap()
        .unwrap()
        .terrain
}

/// What someone standing in the middle sees.
fn from_the_middle(terrain: &Terrain) -> DetailView {
    let eye = Vec3::new(0.0, terrain.height_at(256, 256) + 2.0, 0.0);
    camera(eye, eye + Vec3::new(1.0, 0.0, 1.0), 1.0)
}

/// Hills from Shape Terrain on the largest grid, painted by slope and height,
/// seen by someone standing in the middle.
#[test]
fn ground_made_by_shape_terrain_is_drawn_with_a_share_of_its_triangles() {
    let shaped = shaped();
    let share = |terrain: &Terrain| {
        let (mesh, detail) = detail(terrain);
        let view = from_the_middle(terrain);
        let steps = detail.steps(Mat4::IDENTITY, &view);
        let mut indices = Vec::new();
        for chunk in 0..steps.len() {
            detail.chunks.triangles(chunk, &steps, &mut indices);
        }
        indices.len() as f32 / mesh.indices.len() as f32
    };
    let painted = share(&shaped);
    let bare = share(&Terrain {
        weights: None,
        ..shaped.clone()
    });
    println!("painted {painted}, bare {bare}");
    assert!(painted < 1.0 / 3.0 && bare <= painted, "{painted} {bare}");
}

/// The Long Valley sample as its own camera first shows it.
#[test]
fn the_long_valley_sample_draws_a_share_of_its_triangles() {
    let sample =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/long-valley");
    let scene =
        rot_scene::component_scene::ComponentScene::open(sample.join("long-valley.scene.json"))
            .unwrap();
    let worlds = scene.world_matrices().unwrap();
    let world = |id: &str| {
        let index = scene.objects.iter().position(|one| one.id == id).unwrap();
        worlds[index].as_mat4()
    };
    let eye = world("camera");
    let clip = Mat4::perspective_rh(55_f32.to_radians(), PIXELS[0] / PIXELS[1], 0.1, 1500.0)
        * eye.inverse();
    let place = eye.w_axis.truncate().extend(1.0).to_array();
    let view = DetailView::new(clip, place, PIXELS, 1.0);
    let (mut shown, mut whole) = (0, 0);
    for (id, file) in [("west", "West.terrain"), ("east", "East.terrain")] {
        let bytes = std::fs::read(sample.join("Assets").join(file)).unwrap();
        let (mesh, detail) = detail(&Terrain::parse(&bytes).unwrap());
        let steps = detail.steps(world(id), &view);
        let mut indices = Vec::new();
        for chunk in 0..steps.len() {
            detail.chunks.triangles(chunk, &steps, &mut indices);
        }
        shown += indices.len() / 3;
        whole += mesh.indices.len() / 3;
    }
    assert_eq!(whole, 524_288);
    println!("{shown} of {whole}");
    assert!(shown < whole / 3, "{shown} of {whole}");
}

#[test]
#[ignore = "release timing: the detail and the choice of step on the largest terrain"]
fn bench_largest_terrain_detail() {
    let ground = shaped();
    let mesh = Arc::new(ground.to_mesh().unwrap());
    let start = std::time::Instant::now();
    let detail = terrain_detail(&mesh).unwrap();
    let made = start.elapsed().as_secs_f64() * 1_000.0;
    let view = from_the_middle(&ground);
    let (mut choices, mut writes) = (Vec::new(), Vec::new());
    let mut indices = Vec::new();
    for _ in 0..101 {
        let start = std::time::Instant::now();
        let steps = detail.steps(Mat4::IDENTITY, &view);
        choices.push(start.elapsed().as_secs_f64() * 1_000.0);
        indices.clear();
        let start = std::time::Instant::now();
        for chunk in 0..steps.len() {
            detail.chunks.triangles(chunk, &steps, &mut indices);
        }
        writes.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    choices.sort_by(f64::total_cmp);
    writes.sort_by(f64::total_cmp);
    println!(
        "painted terrain 513 by 513 from its middle: detail {made:.1} ms once; a view chooses in {:.3} ms (worst {:.3}) and writes {} of {} triangles ({:.1}%) in {:.3} ms",
        choices[50],
        choices[100],
        indices.len() / 3,
        mesh.indices.len() / 3,
        100.0 * indices.len() as f64 / mesh.indices.len() as f64,
        writes[50]
    );
}

#[test]
fn the_worker_answers_for_a_mesh_and_passes_over_one_that_is_gone() {
    // A lost answer fails here by name; `OnceLock::wait` would hang for good.
    let wait = |answer: &Answer, what: &str| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while answer.get().is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "the worker never answered for {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };
    let ask = |mesh: Weak<Mesh>| {
        let answer = Answer::default();
        worker().send((mesh, Arc::clone(&answer))).unwrap();
        answer
    };
    // Gone before it is asked about, however quick the worker is.
    let mesh = Arc::new(hills(65).to_mesh().unwrap());
    let weak = Arc::downgrade(&mesh);
    drop(mesh);
    let gone = ask(weak);
    let mesh = Arc::new(hills(65).to_mesh().unwrap());
    let known = ask(Arc::downgrade(&mesh));
    let sphere = ask(Arc::downgrade(rot_scene::builtin_mesh(
        rot_scene::Primitive::Sphere,
    )));
    // In the order they were asked for.
    wait(&known, "the terrain");
    wait(&sphere, "the sphere");
    assert!(sphere.get().unwrap().is_none());
    assert_eq!(known.get().unwrap().as_ref().unwrap().boxes.len(), 4);
    assert!(gone.get().is_none());
}
