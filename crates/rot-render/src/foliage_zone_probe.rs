//! Wind Zones on the GPU: the shaders' sum against the one that bodies and
//! particles read, plants that lean by it, and what it costs.
use super::*;
use rot_scene::wind::Wind;
use rot_scene::wind_zone::{plant_lean, WindField, WindShape, WindZone, ZoneAt};

const SHADERS: [(&str, &str); 6] = [
    ("scene", include_str!("scene.wgsl")),
    ("surface", include_str!("surface.wgsl")),
    ("selection_mask", include_str!("selection_mask.wgsl")),
    ("shadow_depth", include_str!("shadow_depth.wgsl")),
    ("shadow_depth_mask", include_str!("shadow_depth_mask.wgsl")),
    (
        "shadow_material_mask",
        include_str!("shadow_material_mask.wgsl"),
    ),
];

/// What the wind's functions say in one shader: `zone_wind`, `zone_lean` and
/// `foliage_sway`.
fn wind_of(shader: &str) -> &str {
    let start = shader.find("fn zone_wind(").unwrap();
    let sway = start + shader[start..].find("fn foliage_sway(").unwrap();
    let end = sway + shader[sway..].find("\n}\n").unwrap() + 3;
    &shader[start..end]
}

/// A plant and its shadow, in every pass, lean by the same words, so testing
/// one shader against the CPU tests them all.
#[test]
fn every_shader_reads_the_wind_the_same_way() {
    let first = wind_of(SHADERS[0].1);
    assert!(first.contains("fn zone_lean("));
    for (name, shader) in SHADERS {
        assert_eq!(wind_of(shader), first, "{name}.wgsl");
    }
    let gust = format!("along / {:.1}", rot_scene::wind_zone::GUST_LENGTH);
    assert!(first.contains(&gust), "{gust}");
    let most = format!(", {:.1});", rot_scene::wind_zone::MAX_LEAN);
    assert!(first.contains(&most), "{most}");
}

/// Zones of every kind that lie over each other near the origin.
fn zones(count: usize) -> Vec<ZoneAt> {
    (0..count)
        .map(|index| {
            let turn = index as f64 * 0.9;
            ZoneAt {
                zone: WindZone {
                    shape: [WindShape::Box, WindShape::Sphere, WindShape::Scene][index % 3],
                    size: [6.0 + index as f32, 5.0, 9.0],
                    radius: 4.0 + index as f32 * 0.5,
                    outward: index % 4 == 1,
                    strength: 0.3 + index as f32 * 0.2,
                    gusts: (index % 5) as f32 * 0.25,
                    speed: 0.4 + index as f32 * 0.3,
                    falloff: (index % 3) as f32 * 0.5,
                },
                world: glam::DMat4::from_scale_rotation_translation(
                    glam::DVec3::new(1.0 + index as f64 * 0.2, 1.0, 1.5),
                    glam::DQuat::from_euler(glam::EulerRot::YXZ, turn, 0.3, 0.1),
                    glam::DVec3::new(turn.sin() * 3.0, 0.5, turn.cos() * 3.0),
                ),
            }
        })
        .collect()
}

/// `zone_wind` and `zone_lean` of the scene shader at each of `points`.
fn on_gpu(render: &egui_wgpu::RenderState, rows: &[Mat4], points: &[Vec3]) -> Vec<[Vec3; 2]> {
    let (device, queue) = (&render.device, &render.queue);
    let words = wind_of(SHADERS[0].1);
    let words = &words[..words.find("fn foliage_sway(").unwrap()];
    let source = format!(
        "@group(0) @binding(0) var<storage, read> skin_matrices: array<mat4x4<f32>>;
@group(0) @binding(1) var<storage, read_write> points: array<vec4<f32>>;
{words}
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
    if id.x * 2u >= arrayLength(&points) {{ return; }}
    let point = points[id.x * 2u].xyz;
    points[id.x * 2u] = vec4<f32>(zone_wind(0u, point), 0.0);
    points[id.x * 2u + 1u] = vec4<f32>(zone_lean(0u, point), 0.0);
}}"
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("wind zones"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let raw: Vec<[f32; 16]> = rows.iter().map(Mat4::to_cols_array).collect();
    let asked: Vec<[f32; 4]> = (points.iter())
        .flat_map(|point| [point.extend(0.0).to_array(), [0.0; 4]])
        .collect();
    let bytes = asked.len() as u64 * 16;
    let buffer = |contents: &[u8], usage| {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: contents.len() as u64,
            mapped_at_creation: false,
            usage: usage | wgpu::BufferUsages::COPY_DST,
        });
        queue.write_buffer(&buffer, 0, contents);
        buffer
    };
    let storage = wgpu::BufferUsages::STORAGE;
    let matrices = buffer(bytemuck::cast_slice(&raw), storage);
    let answers = buffer(
        bytemuck::cast_slice(&asked),
        storage | wgpu::BufferUsages::COPY_SRC,
    );
    let read = buffer(&vec![0; bytes as usize], wgpu::BufferUsages::MAP_READ);
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: matrices.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: answers.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups((points.len() as u32).div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&answers, 0, &read, 0, bytes);
    queue.submit([encoder.finish()]);
    let (send, recv) = std::sync::mpsc::channel();
    read.slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    recv.recv().unwrap().unwrap();
    let mapped = read.slice(..).get_mapped_range().unwrap();
    let found: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
    (found.as_chunks::<2>().0.iter())
        .map(|pair| [0, 1].map(|at| glam::Vec4::from_array(pair[at]).truncate()))
        .collect()
}

/// Eight zones over each other at 4,096 points and three moments, the last a
/// day into a game: the shader's wind is the one bodies and particles read.
#[test]
#[ignore = "offscreen Vulkan wind readback"]
fn wind_zones_blow_the_same_on_both_sides_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let zones = zones(8);
    let points: Vec<Vec3> = (0..4096)
        .map(|index| {
            let at = [index % 16, index / 16 % 16, index / 256];
            Vec3::from(at.map(|axis| axis as f32 * 1.01 - 7.63))
        })
        .collect();
    let (mut most, mut windy, mut held) = (0.0_f32, 0, 0);
    for time in [0.0, 1.37, 86_400.7] {
        let field = WindField::over(Wind::default(), &zones, time);
        assert_eq!(field.zones().len(), 8);
        let rows = crate::foliage_wind::Zones::new(&zones, time, 0).rows;
        for (point, [wind, lean]) in points.iter().zip(on_gpu(&harness.render, &rows, &points)) {
            let expected = field.at(point.to_array());
            let [x, z] = plant_lean(expected);
            most = most
                .max(wind.distance(Vec3::from_array(expected)))
                .max(lean.distance(Vec3::new(x, 0.0, z)));
            windy += usize::from(wind.length() > 0.5);
            held += usize::from(Vec3::new(wind.x, 0.0, wind.z).length() > 1.0);
        }
    }
    println!("the most the two sides differ: {most:e}; {windy} windy, {held} past the most lean");
    assert!(windy > 1000 && held > 100, "{windy} {held}");
    assert!(most < 2e-5, "{most}");
}

const FAN: &str = r#",{"id":"fan","name":"fan","enabled":true,"parent":null,
  "transform":{"translation":[0,0,-6],"rotation":[0,-1.5707964,0],"scale":[1,1,1]},
  "components":[{"id":"fan-zone","enabled":true,"type":"wind_zone",
  "size":[4,4,2],"strength":0.4,"gusts":0,"falloff":0}]}"#;

/// The scene of [`frame`] with `objects` after the plants.
fn blown(
    placements: &[[f32; 2]],
    extra: &str,
    objects: &str,
    wind: &str,
    at: f32,
) -> SceneDrawFrame {
    let scene_extra = format!("{wind}{ADDED}{objects}");
    frame(placements, extra, &scene_extra, at)
}

/// A plant in a zone that blows toward +X leans by the zone's strength times
/// its height, beside the scene's sway, and one outside stands. With no zone,
/// or no Wind Response, every pixel is as it was.
#[test]
#[ignore = "offscreen Vulkan foliage readback"]
fn foliage_in_a_wind_zone_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let draw = |frame: &SceneDrawFrame| {
        harness.draw_from(frame, &BTreeMap::new(), true, ShadingMode::Lit, camera())
    };
    let responds = r#","wind_response":1"#;
    let breeze = r#","wind":{"direction":0,"strength":0.3,"speed":0.25}"#;
    // To compare with the images of a build before zones existed.
    let row = [[-1.5, -4.0], [-0.5, -6.0], [0.5, -9.0], [1.5, -14.0]];
    for at in [0.0, 0.7, 2.9] {
        let image = draw(&blown(&row, responds, "", breeze, at));
        println!("no zone, {at} s: hash {:016x}", image_hash(&image));
    }
    let height = 0.85_f32;
    let (_, row) = on_screen(0.0, height, -6.0);
    let column = |image: &[u8]| lit_column(image, row) / SIZE[0] as f32;
    // The plants' group is half as wide, so 12 is 6 metres away.
    let plant = [[0.0, -12.0]];
    let still = draw(&blown(&plant, responds, "", "", 0.0));
    let leaning = draw(&blown(&plant, responds, FAN, "", 0.0));
    // The plant's foot is 1 m down.
    let expected = on_screen(0.4 * (height + 1.0), height, -6.0).0 - 0.5;
    let moved = column(&leaning) - column(&still);
    println!("leans {moved} of the view, expected {expected}");
    assert!((moved - expected).abs() * (SIZE[0] as f32) < 1.5);
    let sway = column(&draw(&blown(&plant, responds, "", breeze, 1.0))) - column(&still);
    let both = column(&draw(&blown(&plant, responds, FAN, breeze, 1.0))) - column(&still);
    assert!(
        (both - moved - sway).abs() * (SIZE[0] as f32) < 1.5,
        "{both} is {moved} and {sway}"
    );
    // Without a response, or past the zone's edge, a plant stands as before.
    assert!(draw(&blown(&plant, "", FAN, "", 0.0)) == draw(&blown(&plant, "", "", "", 0.0)));
    let away = [[0.0, -30.0]];
    assert!(
        draw(&blown(&away, responds, FAN, breeze, 1.0))
            == draw(&blown(&away, responds, "", breeze, 1.0))
    );
}

/// 20,000 plants with no zone, one and eight, all over the whole field.
#[test]
#[ignore = "benchmark: foliage in wind zones at 1920x1080 on a GPU"]
fn foliage_zone_cost_timing() {
    let harness = Harness::new([1920, 1080], 1);
    let info = harness.render.adapter.get_info();
    let load = || std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    eprintln!(
        "{:?} {} ({}), 1920x1080, 1x, {} build; load {}",
        info.backend,
        info.name,
        info.driver_info,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        load().trim()
    );
    let plants: Vec<[f32; 2]> = (0..20_000)
        .map(|index| {
            let (x, z) = (index % 200, index / 200);
            [x as f32 * 0.5 - 50.0, z as f32 * -0.8 - 8.0]
        })
        .collect();
    let zone = |index: usize| {
        FAN.replace("fan", &format!("fan{index}"))
            .replace("[4,4,2]", "[200,50,200]")
    };
    let breeze = r#","wind":{"direction":0,"strength":0.3,"speed":0.25}"#;
    let cases = [0, 1, 8].map(|count| {
        let objects: String = (0..count).map(zone).collect();
        blown(&plants, r#","wind_response":1"#, &objects, breeze, 0.0)
    });
    let mut times = [(); 3].map(|()| (Vec::new(), Vec::new()));
    for round in 0..40 {
        for step in 0..3 {
            let case = if round % 2 == 0 { step } else { 2 - step };
            let mut frame = cases[case].clone();
            frame.set_shader_time(round as f32 / 60.0);
            let receipt = profiler::Receipt::default();
            let start = Instant::now();
            harness.composite(false, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    let mut navigation = NavigationOptions {
                        show_controls: false,
                        player_view: true,
                        profiler: Some(receipt.clone()),
                        ..Default::default()
                    };
                    let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                    surface.allow_solid_sdr();
                    surface.set_transform_camera(Some(camera()));
                    render_viewport_draw_frame(
                        ui,
                        &frame,
                        &[],
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        &mut navigation,
                        surface,
                    );
                });
            });
            (harness.render.device)
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            if round >= 8 {
                times[case].0.push(start.elapsed().as_secs_f64() * 1e3);
                let passes = receipt.sample().passes;
                times[case].1.extend(passes.span_us.map(|us| us / 1e3));
            }
        }
    }
    for (count, (mut whole, mut passes)) in [0, 1, 8].into_iter().zip(times) {
        let middle = |values: &mut Vec<f64>| {
            values.sort_by(f64::total_cmp);
            values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
        };
        eprintln!(
            "20000 plants, {count} zones: frame to idle {:.2} ms, every GPU pass {:.2} ms",
            middle(&mut whole),
            middle(&mut passes)
        );
    }
    eprintln!("load {}", load().trim());
}
