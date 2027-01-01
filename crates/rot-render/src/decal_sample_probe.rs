//! The decals sample's crack-and-puddle scene through the Game view, as the
//! player draws it: the dented crack's Normal Map lights its walls brighter
//! and darker than the same crack without it, and the wet patch shows a
//! highlight that it lacks at the default roughness. Also the cost of many
//! decals, timed with the GPU's timestamps.
use super::{particle_probe::Harness, *};
use profiler::{Gpu, GpuPass, Receipt};
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::decal::Decal;
use std::time::Duration;

const SIZE: [u32; 2] = [480, 270];

fn sample() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/decals")
        .canonicalize()
        .expect("the decals sample")
}

/// The sample's textures, imported from a copy of its Assets folder.
fn textures() -> BTreeMap<String, Arc<rot_assets::Texture>> {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in std::fs::read_dir(sample().join("Assets")).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(
            entry.path(),
            temp.path().join("Assets").join(entry.file_name()),
        )
        .unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assets.texture_snapshots()
}

/// Draw one Game view frame of `scene` until it paints with its shaders
/// and textures in; return the image, or with `profile` the frame's sample.
pub(super) fn game_frame(
    harness: &Harness,
    scene: &ComponentScene,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    read_pixels: bool,
    profile: Option<Receipt>,
) -> (Vec<u8>, Option<profiler::Sample>) {
    let preview = component_preview::project(scene).expect("project the scene");
    let mut settled = 0;
    for _ in 0..400 {
        let pending = maintain_assets(&harness.render, &harness.context).unwrap();
        harness
            .render
            .renderer
            .write()
            .callback_resources
            .get_mut::<Resources>()
            .unwrap()
            .surface_banks
            .finish_pending();
        let mut receipt = FrameReceipt::default();
        let image = harness.composite(read_pixels && settled >= 2, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    profiler: profile.clone(),
                    ..Default::default()
                };
                let surface = allocate_viewport(ui, preview.scene(), &[], &mut navigation);
                receipt = preview
                    .render(
                        ui,
                        &[],
                        &BTreeMap::new(),
                        textures,
                        &mut navigation,
                        surface,
                    )
                    .receipt;
            });
        });
        if pending || !receipt.is_fresh_painted() {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        settled += 1;
        if settled > 2 {
            harness
                .render
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            return (image, profile.map(|profile| profile.sample()));
        }
    }
    panic!("the Game view never settled");
}

/// Where `world` lands in the image of the scene's camera, 0..1.
fn project(scene: &ComponentScene, world: Vec3) -> (f32, f32) {
    let camera = scene
        .objects
        .iter()
        .find(|object| object.id == "camera")
        .unwrap();
    let [rx, ry, rz] = camera.transform.rotation;
    let rotation = Quat::from_euler(EulerRot::ZYX, rz, ry, rx);
    let eye = Vec3::from(camera.transform.translation);
    let view = Mat4::look_to_rh(eye, rotation * Vec3::NEG_Z, rotation * Vec3::Y);
    let aspect = SIZE[0] as f32 / SIZE[1] as f32;
    let projection = Mat4::perspective_rh(45_f32.to_radians(), aspect, 0.1, 100.0);
    let ndc = (projection * view).project_point3(world);
    (ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5)
}

fn pixel(image: &[u8], (x, y): (f32, f32)) -> [i32; 3] {
    let column = ((x * SIZE[0] as f32) as usize).min(SIZE[0] as usize - 1);
    let row = ((y * SIZE[1] as f32) as usize).min(SIZE[1] as usize - 1);
    let index = (row * SIZE[0] as usize + column) * 4;
    std::array::from_fn(|channel| i32::from(image[index + channel]))
}

fn brightness([r, g, b]: [i32; 3]) -> i32 {
    r + g + b
}

fn decal_mut<'a>(scene: &'a mut ComponentScene, id: &str) -> &'a mut Decal {
    scene
        .objects
        .iter_mut()
        .flat_map(|object| &mut object.components)
        .find_map(|component| match &mut component.kind {
            Component::Decal(decal) if component.id == id => Some(decal),
            _ => None,
        })
        .unwrap()
}

/// With `ROT_DECAL_PROBE_DUMP` set to a folder, keep an image as a PPM.
fn dump(name: &str, image: &[u8]) {
    let Some(folder) = std::env::var_os("ROT_DECAL_PROBE_DUMP") else {
        return;
    };
    let mut bytes = format!("P6\n{} {}\n255\n", SIZE[0], SIZE[1]).into_bytes();
    for pixel in image.as_chunks::<4>().0 {
        bytes.extend_from_slice(&pixel[..3]);
    }
    std::fs::write(
        std::path::Path::new(&folder).join(format!("{name}.ppm")),
        bytes,
    )
    .unwrap();
}

#[test]
#[ignore = "offscreen Vulkan Game view of the decals sample"]
fn decal_sample_gpu_probe() {
    let scene = ComponentScene::open(sample().join("crack-and-puddle.scene.json")).unwrap();
    let textures = textures();
    // The same scene with the crack's Normal Map and the patch's
    // Roughness taken away.
    let mut plain = scene.clone();
    decal_mut(&mut plain, "dented-crack-decal").normal_texture = None;
    decal_mut(&mut plain, "wet-patch-decal").roughness = Decal::DEFAULT_ROUGHNESS;
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let info = harness.render.adapter.get_info();
        eprintln!(
            "decal sample probe adapter: {} ({:?})",
            info.name, info.driver
        );
        let (dented, _) = game_frame(&harness, &scene, &textures, true, None);
        let (flat, _) = game_frame(&harness, &plain, &textures, true, None);
        dump(&format!("sample-{samples}x"), &dented);
        dump(&format!("sample-plain-{samples}x"), &flat);
        // Across the crack's box, its walls are lit brighter and darker
        // than the flat crack.
        let (mut brighter, mut darker) = (0, 0);
        for step_x in 0..40 {
            for step_z in 0..20 {
                let world = Vec3::new(
                    -1.5 - 1.4 + 2.8 * step_x as f32 / 39.0,
                    0.0,
                    0.6 - 0.9 + 1.8 * step_z as f32 / 19.0,
                );
                let at = project(&scene, world);
                let change = brightness(pixel(&dented, at)) - brightness(pixel(&flat, at));
                brighter += i32::from(change > 30);
                darker += i32::from(change < -30);
            }
        }
        eprintln!("{samples}x crack: {brighter} brighter, {darker} darker of 800");
        // Without its Normal Map the two images agree and both counts are 0.
        assert!(
            brighter > 12 && darker > 40,
            "{samples}x crack: {brighter} brighter, {darker} darker of 800"
        );
        // The wet patch shows the sun's highlight where it reflects it
        // into the camera; at the default roughness it does not.
        let highlight = project(&scene, Vec3::new(1.6, 0.0, 0.3));
        let (wet, matte) = (pixel(&dented, highlight), pixel(&flat, highlight));
        assert!(
            brightness(wet) > brightness(matte) + 120,
            "{samples}x wet patch: {wet:?} vs {matte:?}"
        );
        // Outside both boxes the two images agree.
        for world in [Vec3::new(0.2, 0.0, 2.0), Vec3::new(-3.5, 0.0, -1.5)] {
            let at = project(&scene, world);
            assert_eq!(
                pixel(&dented, at),
                pixel(&flat, at),
                "{samples}x at {world}"
            );
        }
    }
}

/// A camera straight down at a floor, `count` decals tiling a quarter of
/// the 1080p image, all plain or all with a Normal Map and low roughness.
fn cost_scene(count: usize, dented: bool) -> ComponentScene {
    let mut objects = vec![
        r#"{"id":"camera","name":"Camera","enabled":true,"parent":null,
        "transform":{"translation":[0,10,0],"rotation":[-1.5707963,0,0],"scale":[1,1,1]},
        "components":[{"id":"camera-camera","enabled":true,"type":"camera",
        "view":{"type":"transform_perspective","vertical_fov_degrees":45.0}}]}"#
            .to_owned(),
        r#"{"id":"sun","name":"Sun","enabled":true,"parent":null,
        "transform":{"translation":[0,0,0],"rotation":[-0.9,0.4,0],"scale":[1,1,1]},
        "components":[{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
        "intensity":1.0,"kind":{"type":"directional"}}]}"#
            .to_owned(),
        r#"{"id":"floor","name":"Floor","enabled":true,"parent":null,
        "transform":{"translation":[0,-0.1,0],"rotation":[0,0,0],"scale":[40,0.2,40]},
        "components":[{"id":"floor-mesh","enabled":true,"type":"mesh_renderer",
        "geometry":{"type":"cube"},"tint":[0.55,0.55,0.52,1]}]}"#
            .to_owned(),
    ];
    // At 10 m with a 45 degree view the image is 8.28 m tall and 14.7 m
    // wide; a quarter of it is a 7.36 by 4.14 m area, tiled in a grid.
    let (width, depth) = (7.36_f32, 4.14_f32);
    let columns = (count as f32 * width / depth).sqrt().ceil().max(1.0) as usize;
    let rows = count.div_ceil(columns);
    let (cell_x, cell_z) = (width / columns as f32, depth / rows as f32);
    let shine = if dented {
        r#","normal_texture":"ridge","roughness":0.1"#
    } else {
        ""
    };
    for index in 0..count {
        let (column, row) = (index % columns, index / columns);
        let x = -width / 2.0 + cell_x * (column as f32 + 0.5);
        let z = -depth / 2.0 + cell_z * (row as f32 + 0.5);
        objects.push(format!(
            r#"{{"id":"decal-{index}","name":"Decal {index}","enabled":true,"parent":null,
            "transform":{{"translation":[{x},0.2,{z}],"rotation":[0,0,0],"scale":[1,1,1]}},
            "components":[{{"id":"decal-{index}-decal","enabled":true,"type":"decal",
            "texture":"white","size":[{cell_x},1,{cell_z}]{shine}}}]}}"#
        ));
    }
    let file = format!(
        r#"{{"format":"rot-scene","format_version":23,"scene":{{
        "id":"decal-cost","objects":[{}],"background":[0,0,0],
        "gameplay_camera":"camera-camera",
        "display":{{"type":"surface_hdr","exposure_stops":0.0}},
        "sky":{{"zenith":[0.1,0.28,0.72],"horizon":[0.58,0.74,0.9],
        "ground":[0.2,0.18,0.15],"intensity":1.0}}}}}}"#,
        objects.join(",")
    );
    ComponentScene::read_json(file.as_bytes()).unwrap()
}

fn cost_textures() -> BTreeMap<String, Arc<rot_assets::Texture>> {
    let role = rot_assets::TextureRole::BaseColor;
    let white = rot_assets::Texture {
        sampling: Default::default(),
        role,
        format: rot_assets::TextureFormat::for_role(role),
        width: 1,
        height: 1,
        mips: vec![rot_assets::TextureMip {
            width: 1,
            height: 1,
            bytes: vec![255; 4],
        }],
    };
    rot_assets::validate_texture(&white).unwrap();
    BTreeMap::from([
        ("white".to_owned(), Arc::new(white)),
        ("ridge".to_owned(), super::decal_probe::ridge()),
    ])
}

pub(super) fn load_average() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .map(|text| {
            text.split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_else(|_| "unavailable".into())
}

/// The Scene pass's GPU time at 1080p with no decals, and with 10 and 50
/// decals tiling a quarter of the image, plain and with a Normal Map and
/// low roughness. Prints each case's median and range over several runs;
/// it asserts nothing about the times. Run in release on the Intel adapter:
/// `cargo test --release -p rot-render --lib decal_cost_timing -- --ignored --nocapture`.
#[test]
#[ignore = "release GPU timing of many decals at 1080p"]
fn decal_cost_timing() {
    let harness = Harness::new([1920, 1080], 1);
    let info = harness.render.adapter.get_info();
    let timestamps = harness
        .render
        .device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY);
    eprintln!(
        "decal cost adapter: {} ({:?}), timestamps {timestamps}",
        info.name, info.driver
    );
    if !timestamps {
        return;
    }
    let textures = cost_textures();
    let cases = [
        ("no decals", 0, false),
        ("10 plain", 10, false),
        ("10 dented and glossy", 10, true),
        ("50 plain", 50, false),
        ("50 dented and glossy", 50, true),
    ];
    let runs = 5;
    let frames = 20;
    let mut results: Vec<(&str, Vec<f64>)> =
        cases.iter().map(|case| (case.0, Vec::new())).collect();
    // Interleave the cases so a change in the machine's load reaches each.
    for _ in 0..runs {
        for (index, (_, count, dented)) in cases.iter().enumerate() {
            let scene = cost_scene(*count, *dented);
            // Settle, then time each frame's Scene pass.
            game_frame(&harness, &scene, &textures, false, None);
            let mut times: Vec<f64> = (0..frames)
                .filter_map(|_| {
                    let (_, sample) =
                        game_frame(&harness, &scene, &textures, false, Some(Receipt::default()));
                    let sample = sample.unwrap();
                    matches!(sample.gpu, Gpu::MeasuredUs(_))
                        .then(|| sample.passes.get(GpuPass::Scene))
                        .flatten()
                })
                .collect();
            times.sort_by(f64::total_cmp);
            if let Some(median) = times.get(times.len() / 2) {
                results[index].1.push(*median);
            }
        }
    }
    eprintln!(
        "decal cost, Scene pass GPU time at 1920x1080, median of {frames} frames per run, {runs} runs (load average {}):",
        load_average()
    );
    for (name, medians) in &mut results {
        medians.sort_by(f64::total_cmp);
        let middle = medians.get(medians.len() / 2).copied().unwrap_or(f64::NAN);
        eprintln!(
            "  {name:<22} median {middle:>8.1} us, runs {:.1}..{:.1} us",
            medians.first().copied().unwrap_or(f64::NAN),
            medians.last().copied().unwrap_or(f64::NAN)
        );
    }
}
