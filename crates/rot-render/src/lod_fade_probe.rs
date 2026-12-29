//! Cross-fades between levels of detail through the Game view: which level
//! each pixel shows, what is left when a fade ends, with and without
//! temporal anti-aliasing and motion vectors, and the shadow.
use super::{lod_fade::Share, particle_probe::Harness, *};
use rot_scene::{
    component_scene::{
        CameraClip, Geometry, MeshLodLevel, TransformCameraPose, TransformProjection,
    },
    AlphaMode, AntiAliasing, BackgroundColor, ColorGradingSettings, DisplayProfile,
    MaterialResponse, MeshLodRows, MeshLods, OpaqueMaterial, PostProcess, Tonemapper,
};

const SIZE: [u32; 2] = [192, 144];
const TICK: f32 = 1.0 / 60.0;
/// Camera distances on either side of the change, past its margin.
const NEAR: f32 = 5.0;
const FAR: f32 = 6.0;
const THRESHOLD: f32 = 0.33;

/// A 2 by 2 m square facing the camera, painted one colour.
fn square(color: [u16; 3], reach: f32) -> Arc<rot_assets::Mesh> {
    let mut mesh = rot_assets::parse_obj(
        format!(
            "v -{reach} -{reach} 0\nv {reach} -{reach} 0\nv {reach} {reach} 0\nv -{reach} {reach} 0\nf 1 2 3\nf 1 3 4\n"
        )
        .as_bytes(),
    )
    .unwrap();
    mesh.colors = Some(vec![
        [color[0], color[1], color[2], u16::MAX];
        mesh.vertices.len()
    ]);
    Arc::new(mesh)
}

struct Stage {
    scene: Scene,
    meshes: BTreeMap<String, Arc<rot_assets::Mesh>>,
    levels: MeshLodRows,
}

/// A red square whose lower level is green, unlit in front of blue.
fn stage(display: DisplayProfile, material: OpaqueMaterial, cross_fade: bool) -> Stage {
    let mut scene = Scene::empty("lod-fade");
    scene.background = Some(BackgroundColor::new([0.0, 0.0, 1.0]).unwrap());
    scene.display = display;
    scene.post_process = Some(PostProcess {
        grading: ColorGradingSettings {
            tonemapper: Tonemapper::None,
            ..Default::default()
        },
        ..Default::default()
    });
    scene.materials.insert(
        "paint".into(),
        OpaqueMaterial {
            tint: [1.0; 3],
            response: MaterialResponse::Unlit,
            ..material
        },
    );
    let mut object = Object::cube("square", None);
    object.mesh = Some("red".into());
    object.material = Some("paint".into());
    scene.objects.push(object);
    let levels = MeshLods {
        cross_fade,
        ..MeshLods::new(&[MeshLodLevel {
            screen_height: THRESHOLD,
            geometry: Geometry::Imported {
                asset: "green".into(),
            },
        }])
    };
    // Only one level has texture coordinates, so each has a pipeline of its
    // own, ready before the first fade.
    let mut green = square([0, u16::MAX, 0], 1.0);
    let mesh = Arc::make_mut(&mut green);
    mesh.texcoords = Some(vec![[0.5; 2]; mesh.vertices.len()]);
    Stage {
        scene,
        meshes: BTreeMap::from([
            ("red".into(), square([u16::MAX, 0, 0], 1.0)),
            ("green".into(), green),
        ]),
        levels: MeshLodRows::new(vec![Some(levels)]),
    }
}

const HDR: DisplayProfile = DisplayProfile::SurfaceHdr {
    exposure_stops: 0.0,
};

#[derive(Clone, Copy)]
struct Shot {
    time: f32,
    distance: f32,
    switching: LodSwitching,
    temporal_aa: bool,
}

fn play(tick: u32, distance: f32) -> Shot {
    Shot {
        time: 1.0 + tick as f32 * TICK,
        distance,
        switching: LodSwitching::Play,
        temporal_aa: false,
    }
}

/// One frame of the Game view, once its assets and pipelines are ready.
fn draw(harness: &Harness, stage: &Stage, shot: Shot) -> Vec<u8> {
    for _ in 0..200 {
        let (receipt, pixels) = paint(harness, stage, shot, true);
        let mut renderer = harness.render.renderer.write();
        let resources = renderer.callback_resources.get_mut::<Resources>().unwrap();
        resources.lod_fades.finish();
        let compiled = resources.surface_banks.finish_pending();
        if receipt.is_fresh_painted() && !compiled {
            return pixels;
        }
    }
    panic!("the view never painted a fresh image");
}

/// One pass over the Game view.
fn paint(
    harness: &Harness,
    stage: &Stage,
    shot: Shot,
    read_pixels: bool,
) -> (FrameReceipt, Vec<u8>) {
    maintain_assets(&harness.render, &harness.context).unwrap();
    let mut receipt = FrameReceipt::default();
    let pixels = harness.composite(read_pixels, |ui| {
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let mut navigation = NavigationOptions {
                view_key: ViewKey::Game,
                show_controls: false,
                player_view: true,
                temporal_aa: shot.temporal_aa,
                lod_switching: shot.switching,
                lens_effects: true,
                motion_blur: true,
                ..Default::default()
            };
            let mut surface = allocate_viewport(ui, &stage.scene, &[], &mut navigation);
            surface.set_transform_camera(Some(TransformCameraPose {
                eye: [0.0, 0.0, shot.distance],
                forward: [0.0, 0.0, -1.0],
                up: [0.0, 1.0, 0.0],
                projection: TransformProjection::Perspective {
                    vertical_fov_degrees: 60.0,
                },
                aspect_ratio: None,
                clip: Some(CameraClip {
                    near: 0.1,
                    far: Some(100.0),
                }),
            }));
            let draw = DrawScene {
                transform_camera: surface.transform_camera,
                shader_time: shot.time,
                lod_rows: Some(&stage.levels),
                ..(&stage.scene).into()
            };
            receipt = render_draw_scene(
                ui,
                draw,
                &[],
                &stage.meshes,
                &BTreeMap::new(),
                &mut navigation,
                surface,
            )
            .receipt;
        });
    });
    (receipt, pixels)
}

fn metrics(harness: &Harness) -> Metrics {
    view_metrics(&harness.render, ViewKey::Game)
        .unwrap()
        .lock()
        .unwrap()
        .clone()
}

/// Red, green and blue at a pixel, 0 to 255.
fn at(pixels: &[u8], x: u32, y: u32) -> [i32; 3] {
    let at = ((y * SIZE[0] + x) * 4) as usize;
    [0, 1, 2].map(|channel| i32::from(pixels[at + channel]))
}

/// The pixels well inside the square, from both camera distances.
fn inside() -> impl Iterator<Item = [u32; 2]> {
    (78..114).flat_map(|x| (54..90).map(move |y| [x, y]))
}

/// How many pixels show red and how many green; none may show anything
/// else, and each follows `arriving` when a fade is under way.
fn coverage(pixels: &[u8], arriving: Option<Share>, name: &str) -> [usize; 2] {
    let mut counts = [0; 2];
    for [x, y] in inside() {
        let [r, g, b] = at(pixels, x, y);
        let green = match (r > 200, g > 200) {
            (true, false) if g < 30 && b < 30 => false,
            (false, true) if r < 30 && b < 30 => true,
            _ => panic!("{name}: {x},{y} shows neither level alone: {r} {g} {b}"),
        };
        if let Some(arriving) = arriving {
            assert_eq!(green, arriving.draws([x, y], 0), "{name}: {x},{y}");
        }
        counts[usize::from(green)] += 1;
    }
    // Along the edges a pixel may blend with the background, never with
    // the other level.
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            let [r, g, _] = at(pixels, x, y);
            assert!(r.min(g) < 30, "{name}: {x},{y} mixes the levels: {r} {g}");
        }
    }
    counts
}

/// Write the image as a PPM when `ROT_LOD_FADE_DUMP` names a folder.
fn dump(name: &str, pixels: &[u8]) {
    let Some(folder) = std::env::var_os("ROT_LOD_FADE_DUMP") else {
        return;
    };
    let mut bytes = format!("P6\n{} {}\n255\n", SIZE[0], SIZE[1]).into_bytes();
    bytes.extend(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]),
    );
    std::fs::write(
        std::path::Path::new(&folder).join(format!("{name}.ppm")),
        bytes,
    )
    .unwrap();
}

#[test]
#[ignore = "offscreen Vulkan cross-fades between levels of detail through the Game view"]
fn lod_fade_gpu_probe() {
    let material = OpaqueMaterial::default;
    let mask = || OpaqueMaterial {
        alpha_mode: AlphaMode::Mask,
        double_sided: true,
        ..Default::default()
    };
    let shader = || {
        OpaqueMaterial {
        surface_shader: Some(
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base * step(-9.0, world.x); }"
                .into(),
        ),
        ..Default::default()
    }
    };
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        if samples == 1 {
            eprintln!("adapter: {}", harness.render.adapter.get_info().name);
        }
        for (name, display, material) in [
            ("legacy", DisplayProfile::LegacySdr, material()),
            ("legacy mask", DisplayProfile::LegacySdr, mask()),
            ("surface", HDR, material()),
            ("surface mask", HDR, mask()),
            ("material shader", HDR, shader()),
        ] {
            let name = format!("{name} at {samples}x");
            let stage = |cross_fade| self::stage(display, material.clone(), cross_fade);
            let (on, off) = (stage(true), stage(false));
            // A frame far from the last in time starts the memory again.
            let restart = |distance| Shot {
                time: 90.0,
                ..play(0, distance)
            };

            // The setting alone changes neither the image nor the draws.
            for distance in [NEAR, FAR] {
                draw(&harness, &off, restart(distance));
                let plain = draw(&harness, &off, play(0, distance));
                let plain_draws = metrics(&harness);
                draw(&harness, &on, restart(distance));
                let quiet = draw(&harness, &on, play(0, distance));
                let quiet_draws = metrics(&harness);
                assert_eq!(quiet_draws.color_submitted_instances, 1, "{name}");
                assert!(plain == quiet, "{name}: the setting changed the image");
                for (off, on) in [
                    (plain_draws.draw_calls, quiet_draws.draw_calls),
                    (
                        plain_draws.color_submitted_instances,
                        quiet_draws.color_submitted_instances,
                    ),
                ] {
                    assert_eq!(off, on, "{name}");
                }
            }

            // An unchanged frame uploads no rows.
            draw(&harness, &on, restart(NEAR));
            let near = draw(&harness, &on, play(0, NEAR));
            assert_eq!(coverage(&near, None, &name)[1], 0, "{name}: before");
            draw(&harness, &on, play(0, NEAR));
            assert_eq!(metrics(&harness).last_frame_instance_upload_bytes, 0);

            let mut green = 0;
            for tick in 1..18 {
                let image = draw(&harness, &on, play(tick, FAR));
                let arriving = Share::arriving(tick as f32 / 18.0, false);
                let counts = coverage(&image, Some(arriving), &name);
                assert!(counts[0] > 0 && counts[1] > green, "{name}: {counts:?}");
                green = counts[1];
                if tick == 9 {
                    dump(&name.replace(' ', "-"), &image);
                    let held = draw(&harness, &on, play(tick, FAR));
                    assert!(held == image, "{name}: a paused game holds the fade");
                    assert_eq!(metrics(&harness).last_frame_instance_upload_bytes, 0);
                }
            }
            let after = draw(&harness, &on, play(18, FAR));
            assert_eq!(coverage(&after, None, &name)[0], 0, "{name}: after");
            let after_draws = metrics(&harness);
            draw(&harness, &off, restart(FAR));
            assert!(
                after == draw(&harness, &off, play(18, FAR)),
                "{name}: the fade left something behind"
            );
            assert_eq!(after_draws.draw_calls, metrics(&harness).draw_calls);
        }

        // Shading views show the level arrived at alone; so do captures.
        let on = stage(HDR, material(), true);
        draw(&harness, &on, play(0, NEAR));
        let capture = draw(
            &harness,
            &on,
            Shot {
                switching: LodSwitching::Plain,
                ..play(1, FAR)
            },
        );
        assert_eq!(coverage(&capture, None, "capture")[0], 0);
    }
}

/// The mean difference between neighbouring pixels inside the square: how
/// much of the pattern shows.
fn grain(pixels: &[u8]) -> f32 {
    let (mut total, mut count) = (0, 0);
    for [x, y] in inside() {
        total += (at(pixels, x, y)[1] - at(pixels, x + 1, y)[1]).abs();
        count += 1;
    }
    total as f32 / count as f32
}

fn largest_difference(a: &[u8], b: &[u8]) -> i32 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
        .max()
        .unwrap()
}

#[test]
#[ignore = "offscreen Vulkan cross-fades under temporal anti-aliasing"]
fn lod_fade_temporal_gpu_probe() {
    use std::sync::atomic::Ordering;
    let harness = Harness::new(SIZE, 1);
    let taa = |cross_fade| {
        let mut stage = stage(HDR, OpaqueMaterial::default(), cross_fade);
        stage.scene.post_process.as_mut().unwrap().anti_aliasing = AntiAliasing::Taa;
        stage
    };
    let (on, off) = (taa(true), taa(false));
    let shot = |tick, distance| Shot {
        temporal_aa: true,
        ..play(tick, distance)
    };
    let mut grains = Vec::new();
    for still in [true, false] {
        lod_fade::STILL_PATTERN.store(still, Ordering::Relaxed);
        draw(
            &harness,
            &on,
            Shot {
                time: 90.0,
                ..shot(0, NEAR)
            },
        );
        for tick in 0..20 {
            draw(&harness, &on, shot(tick, NEAR));
        }
        for tick in 20..29 {
            draw(&harness, &on, shot(tick, FAR));
        }
        let middle = draw(&harness, &on, shot(29, FAR));
        dump(if still { "taa-still-pattern" } else { "taa" }, &middle);
        // No pixel shows the background through both levels.
        for [x, y] in inside() {
            let [r, g, b] = at(&middle, x, y);
            assert!(b < 40 && r + g > 150, "{x},{y}: {r} {g} {b}");
        }
        let moving = grain(&middle);
        // Paused half way, the view settles on an even mix and holds it.
        let mut settled = Vec::new();
        for _ in 0..12 {
            settled = draw(&harness, &on, shot(29, FAR));
        }
        assert!(
            settled == draw(&harness, &on, shot(29, FAR)),
            "a settled frame holds"
        );
        dump(
            if still {
                "taa-still-pattern-paused"
            } else {
                "taa-paused"
            },
            &settled,
        );
        eprintln!(
            "pattern {}: neighbours differ by {moving:.1} of 255 while it runs, {:.1} paused",
            if still { "at rest" } else { "stepping" },
            grain(&settled)
        );
        grains.push([moving, grain(&settled)]);
    }
    assert!(
        grains[1][0] < 0.5 * grains[0][0] && grains[1][1] < 0.5 * grains[0][1],
        "stepping hides the pattern: {grains:?}"
    );

    // Two runs, one fading and one changing at once. Inside the square the
    // fade is gone with its last frame. Its outline, which history blends
    // with the background, loses the old level's colour at history's rate.
    let run = |stage: &Stage, last: u32| {
        draw(
            &harness,
            stage,
            Shot {
                time: 90.0,
                ..shot(0, NEAR)
            },
        );
        let mut image = Vec::new();
        for tick in 0..=last {
            image = draw(
                &harness,
                stage,
                shot(tick, if tick < 5 { NEAR } else { FAR }),
            );
        }
        image
    };
    for (ticks, most) in [(0, 80), (40, 12), (120, 2)] {
        let last = 5 + 18 + ticks;
        let (faded, plain) = (run(&on, last), run(&off, last));
        let again = run(&off, last);
        let inside = |a: &[u8], b: &[u8]| {
            inside()
                .flat_map(|[x, y]| {
                    let (a, b) = (at(a, x, y), at(b, x, y));
                    [0, 1, 2].map(|channel| (a[channel] - b[channel]).abs())
                })
                .max()
                .unwrap()
        };
        let left = largest_difference(&faded, &plain);
        eprintln!(
            "{ticks} ticks after the end the images differ by {left} of 255 at most, {} inside; two plain runs by {}",
            inside(&faded, &plain),
            largest_difference(&plain, &again),
        );
        assert_eq!(inside(&faded, &plain), 0, "{ticks} ticks after");
        assert!(left <= most, "{left} left {ticks} ticks after the fade");
    }
    let settled = run(&on, 63);
    assert_eq!(coverage(&settled, None, "settled")[0], 0);
}

/// The Game view's motion vectors, x and y in NDC for each pixel.
fn vectors(harness: &Harness) -> Vec<[f32; 2]> {
    let egui_wgpu::RenderState { device, queue, .. } = &harness.render;
    let row = (SIZE[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("motion vectors"),
        size: u64::from(row * SIZE[1]),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let renderer = harness.render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        let view = resources.views[ViewKey::Game.index()].as_ref().unwrap();
        encoder.copy_texture_to_buffer(
            view.velocity.texture().unwrap().as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(SIZE[1]),
                },
            },
            wgpu::Extent3d {
                width: SIZE[0],
                height: SIZE[1],
                depth_or_array_layers: 1,
            },
        );
    }
    let submission = queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |result| {
        result.unwrap();
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(std::time::Duration::from_secs(15)),
        })
        .unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap();
    (0..SIZE[1])
        .flat_map(|y| (0..SIZE[0]).map(move |x| (y * row + x * 4) as usize))
        .map(|at| {
            [0, 2].map(|part| {
                half::f16::from_le_bytes([bytes[at + part], bytes[at + part + 1]]).to_f32()
            })
        })
        .collect()
}

/// Both levels of a moving object write motion vectors, each where its own
/// pixels are, although one lies behind the other.
#[test]
#[ignore = "offscreen Vulkan motion vectors of a cross-fade"]
fn lod_fade_motion_gpu_probe() {
    const STEP: f32 = 0.02;
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let mut stage = stage(HDR, OpaqueMaterial::default(), true);
        // Motion blur needs the vectors with multisampling too.
        let post = stage.scene.post_process.as_mut().unwrap();
        post.motion_blur.strength = 1.0;
        let green = Arc::make_mut(stage.meshes.get_mut("green").unwrap());
        for vertex in &mut green.vertices {
            vertex.position[2] -= 0.3;
        }
        for tick in 0..12 {
            stage.scene.objects[0].transform.translation[0] = tick as f32 * STEP - 0.2;
            draw(
                &harness,
                &stage,
                play(tick, if tick < 4 { NEAR } else { FAR }),
            );
            // The camera's own move sets every vector at tick 4.
            if tick < 6 {
                continue;
            }
            let vectors = vectors(&harness);
            // From here back to where it was: left, by the square's own
            // step at each level's depth.
            let expected = [0.0, 0.3].map(|back| {
                let half_width =
                    (FAR + back) * 30_f32.to_radians().tan() * SIZE[0] as f32 / SIZE[1] as f32;
                -STEP / half_width
            });
            let arriving = Share::arriving((tick - 3) as f32 / 18.0, false);
            for [x, y] in inside() {
                let got = vectors[(y * SIZE[0] + x) as usize];
                let expected = expected[usize::from(arriving.draws([x, y], 0))];
                assert!(
                    (got[0] - expected).abs() < 2e-5 && got[1].abs() < 2e-5,
                    "{samples}x, tick {tick}, {x},{y}: {got:?}, not {expected}"
                );
            }
        }
    }
}

/// Frames measured in a row, all inside one fade.
const FRAMES: usize = 50;

#[test]
#[ignore = "measures 0, 100 and 1,000 objects of 10,000 in transition on a Vulkan GPU"]
fn bench_cross_fades() {
    const OBJECTS: usize = 10_000;
    const NEAR_WALL: f32 = 43.0;
    let harness = Harness::new([1920, 1080], 1);
    let load = || std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    println!(
        "{} at 1920x1080, {} build, {FRAMES} frames a run, load {}",
        harness.render.adapter.get_info().name,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        load().trim()
    );
    // A 100 by 100 wall of spheres that become cubes, with a shadow-casting
    // Sun. The first `count` change when the camera steps back.
    let wall = |count: usize, cross_fade: bool| {
        let mut stage = stage(HDR, OpaqueMaterial::default(), cross_fade);
        let paint = stage.scene.materials.get_mut("paint").unwrap();
        paint.response = MaterialResponse::dielectric();
        let mut lighting = rot_scene::Lighting::authored_default("sun");
        if let rot_scene::Lighting::Authored { lights, .. } = &mut lighting {
            if let rot_scene::LightKind::Directional { shadow } =
                &mut lights.get_mut("sun").unwrap().kind
            {
                shadow.enabled = true;
            }
        }
        stage.scene.lighting = lighting;
        stage.scene.objects = (0..OBJECTS)
            .map(|index| {
                // Spread the changing ones over the wall.
                let place = index * 7919 % OBJECTS;
                let mut object = Object::cube(format!("object {index}"), None);
                object.primitive = Some(rot_scene::Primitive::Sphere);
                object.material = Some("paint".into());
                object.transform.translation = [
                    (place % 100) as f32 * 0.85 - 42.0,
                    (place / 100) as f32 * 0.475 - 23.5,
                    0.0,
                ];
                object.transform.scale = [0.4; 3];
                object
            })
            .collect();
        // An object off the axis covers more of the view, for its depth.
        let threshold = |object: &Object| {
            let y = object.transform.translation[1].abs();
            let covers = (y + 0.2) / (NEAR_WALL - 0.2) - (y - 0.2) / (NEAR_WALL + 0.2);
            0.97 * covers / (2.0 * 30_f32.to_radians().tan())
        };
        stage.levels = MeshLodRows::new(
            stage
                .scene
                .objects
                .iter()
                .enumerate()
                .map(|(index, object)| {
                    Some(MeshLods {
                        cross_fade,
                        ..MeshLods::new(&[MeshLodLevel {
                            screen_height: if index < count {
                                threshold(object)
                            } else {
                                1e-4
                            },
                            geometry: Geometry::Cube,
                        }])
                    })
                })
                .collect(),
        );
        stage
    };
    let cases = [
        ("0 in transition", 0, true),
        ("100 changing at once", 100, false),
        ("100 in transition", 100, true),
        ("1,000 changing at once", 1_000, false),
        ("1,000 in transition", 1_000, true),
    ];
    let stages = cases.map(|(_, count, cross_fade)| wall(count, cross_fade));
    let far = 50.5;
    let mut runs: [Vec<[f64; 4]>; 5] = Default::default();
    let mut drawn = [(0, 0, 0); 5];
    for round in 0..5 {
        for step in 0..5 {
            // The cases that fade first, so a wrong count shows at once.
            let case = (round + 9 - step) % 5;
            let stage = &stages[case];
            for _ in 0..3 {
                draw(&harness, stage, play(0, NEAR_WALL));
            }
            let start = metrics(&harness);
            let mut wall = Vec::new();
            for frame in 1..=FRAMES {
                // Every frame moves the pattern on by about one rank.
                let shot = Shot {
                    time: 1.0 + frame as f32 * 0.3 / (FRAMES + 2) as f32,
                    ..play(0, far)
                };
                let begun = Instant::now();
                paint(&harness, stage, shot, false);
                wall.push(begun.elapsed().as_secs_f64() * 1e6);
            }
            let end = metrics(&harness);
            drawn[case] = (
                end.draw_calls,
                end.color_submitted_instances,
                end.last_frame_instance_upload_bytes,
            );
            assert_eq!(
                drawn[case].1,
                OBJECTS + if cases[case].2 { cases[case].1 } else { 0 }
            );
            let median = |samples: &[f64]| {
                let mut sorted = samples.to_vec();
                sorted.sort_by(f64::total_cmp);
                sorted[sorted.len() / 2]
            };
            let shadow: Vec<f64> = end.gpu_shadow_us[start.gpu_shadow_us.len()..]
                .iter()
                .filter_map(|sample| *sample)
                .collect();
            println!(
                "  {}: {:.1} ms a frame",
                cases[case].0,
                median(&wall) / 1000.0
            );
            runs[case].push([
                median(&wall),
                median(&end.cpu_prepare_us[start.cpu_prepare_us.len()..]),
                median(&end.gpu_scene_us[start.gpu_scene_us.len()..]),
                median(&shadow),
            ]);
        }
    }
    for (((name, ..), runs), drawn) in cases.iter().zip(&runs).zip(&drawn) {
        let show = |lane: usize| {
            let mut lane: Vec<_> = runs.iter().map(|run| run[lane] / 1000.0).collect();
            lane.sort_by(f64::total_cmp);
            format!("{:.2} ({:.2} to {:.2})", lane[2], lane[0], lane[4])
        };
        println!(
            "{name}: ms a frame {}, CPU prepare {}, GPU scene {}, GPU shadow {}; {} draws, {} instances, {} bytes uploaded",
            show(0),
            show(1),
            show(2),
            show(3),
            drawn.0,
            drawn.1,
            drawn.2,
        );
    }
    println!("load {}", load().trim());
}
