//! Cameras in, above and half in water, through the Game entry point.
//!
//! The scenes are white objects on a white background with invisible water
//! (Opacity 0), so what a pixel loses is what the water took.
use crate::particle_probe::Harness;
use crate::*;
use glam::{DMat4, DVec3, Vec3};
use rot_scene::component_scene::ComponentScene;
use rot_scene::water::Water;
use rot_scene::water_volume::WaterVolume;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SIZE: [u32; 2] = [320, 180];
const FOV: f32 = 60.0;

fn node(id: &str, at: [f32; 3], turn: [f32; 3], scale: [f32; 3], part: Value) -> Value {
    let mut part = part;
    part["id"] = json!(format!("{id}-part"));
    part["enabled"] = json!(true);
    json!({"id":id, "name":id, "enabled":true, "parent":null,
        "transform":{"translation":at, "rotation":turn, "scale":scale}, "components":[part]})
}

fn cube(id: &str, at: [f32; 3], scale: [f32; 3]) -> Value {
    let part = json!({"type":"mesh_renderer", "geometry":{"type":"cube"}, "material":"white",
        "tint":[1.0, 1.0, 1.0, 1.0], "cast_shadows":"off"});
    node(id, at, [0.0; 3], scale, part)
}

fn water(id: &str, at: [f32; 3], fields: Value) -> Value {
    let mut part = json!({"type":"water", "opacity":0.0, "underwater":true,
        "underwater_distortion":0.0});
    for (name, value) in fields.as_object().unwrap() {
        part[name] = value.clone();
    }
    node(id, at, [0.0; 3], [1.0; 3], part)
}

fn camera(eye: [f32; 3], turn: [f32; 3], near: f32) -> Value {
    lens(
        eye,
        turn,
        json!({"type":"transform_perspective", "vertical_fov_degrees":FOV,
            "clip":{"near":near, "far":1000.0}}),
    )
}

fn lens(eye: [f32; 3], turn: [f32; 3], view: Value) -> Value {
    let part = json!({"type":"camera", "view":view});
    node("camera", eye, turn, [1.0; 3], part)
}

fn level(objects: Vec<Value>) -> ComponentScene {
    level_with(objects, Value::Null, json!({}))
}

fn level_with(objects: Vec<Value>, fog: Value, post: Value) -> ComponentScene {
    let mut settings = json!({"ssao":{"enabled":false}, "bloom":{"enabled":false},
        "grading":{"tonemapper":"none"}, "anti_aliasing":"off"});
    for (name, value) in post.as_object().unwrap() {
        settings[name] = value.clone();
    }
    let white = json!({"response":{"type":"unlit"}, "tint":[1.0, 1.0, 1.0],
        "filter":"linear", "address":"repeat"});
    let mut scene = json!({"id":"underwater-probe", "objects":objects,
        "background":[1.0, 1.0, 1.0], "materials":{"white":white},
        "display":{"type":"surface_hdr", "exposure_stops":0.0}, "post_process":settings});
    if !fog.is_null() {
        scene["fog"] = fog;
    }
    let file = json!({"format":"rot-scene", "format_version":23, "scene":scene});
    ComponentScene::read_json(file.to_string().as_bytes()).unwrap()
}

#[derive(Clone, Default)]
struct Shot {
    time: f32,
    /// Samples a pixel; 0 is one, as is 1.
    samples: u32,
    render_scale: Option<f64>,
    temporal: bool,
    receipt: Option<profiler::Receipt>,
}

fn at(time: f32) -> Shot {
    Shot {
        time,
        ..Shot::default()
    }
}

/// The first second, with this many samples a pixel.
fn smooth(samples: u32) -> Shot {
    Shot { samples, ..at(1.0) }
}

/// Draw the Game view until it paints with its shaders ready.
fn draw(harness: &Harness, scene: &ComponentScene, shot: &Shot) -> Vec<u8> {
    let mut scene = scene.clone();
    if shot.samples > 1 {
        scene.post_process.as_mut().unwrap().anti_aliasing = rot_scene::AntiAliasing::Msaa4x;
    }
    let mut frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
    frame.set_shader_time(shot.time);
    for _ in 0..200 {
        maintain_assets(&harness.render, &harness.context).unwrap();
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(shot.receipt.is_none(), |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    temporal_aa: shot.temporal,
                    profiler: shot.receipt.clone(),
                    ..Default::default()
                };
                if let Some(scale) = shot.render_scale {
                    navigation.quality = rot_scene::quality::ResolvedQuality {
                        render_scale: rot_scene::quality::RenderScale::new(scale).unwrap(),
                        ..navigation.quality
                    };
                }
                let surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                receipt = render_game_draw_frame(
                    ui,
                    &frame,
                    &[],
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &mut navigation,
                    surface,
                )
                .receipt;
            });
        });
        let waited = (harness.render.renderer.write().callback_resources)
            .get_mut::<Resources>()
            .is_some_and(|resources| resources.surface_banks.finish_pending());
        if receipt.is_fresh_painted() && !waited {
            let renderer = harness.render.renderer.read();
            let resources = renderer.callback_resources.get::<Resources>().unwrap();
            let metrics = resources.metrics[ViewKey::Game.index()].lock().unwrap();
            assert_eq!(metrics.sample_count, shot.samples.max(1));
            return pixels;
        }
    }
    panic!("the Game view never painted a fresh scene image");
}

/// Whether the Game view holds anything for being under water.
fn made(harness: &Harness) -> bool {
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>().unwrap();
    resources.views[ViewKey::Game.index()]
        .as_ref()
        .is_some_and(|view| view.post.underwater_allocated())
}

/// A pixel as light, 0 to 1 a channel.
fn light(pixels: &[u8], x: usize, y: usize) -> [f32; 3] {
    let index = 4 * (y * SIZE[0] as usize + x);
    [0, 1, 2].map(|channel| {
        let value = f32::from(pixels[index + channel]) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn close(a: [f32; 3], b: [f32; 3], by: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

/// The direction through the middle of a pixel of a camera that looks along
/// -Z, pitched by `pitch`, one metre along its forward.
fn ray(x: usize, y: usize, pitch: f32) -> Vec3 {
    let half = (FOV / 2.0).to_radians().tan();
    let [width, height] = SIZE.map(|edge| edge as f32);
    let across = ((x as f32 + 0.5) / width * 2.0 - 1.0) * half * width / height;
    let up = (1.0 - (y as f32 + 0.5) / height * 2.0) * half;
    glam::Quat::from_rotation_x(pitch) * Vec3::new(across, up, -1.0)
}

const DEEP: [f32; 3] = [0.0, 0.2, 0.4];

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn near_and_far_objects_fade_by_the_water_between_gpu_probe() {
    let sea = |on: bool| {
        water(
            "sea",
            [0.0; 3],
            json!({"size":[80.0, 80.0], "depth":10.0, "wave_height":0.1, "underwater":on,
                "underwater_color":DEEP, "underwater_visibility":10.0}),
        )
    };
    // Fronts 4 and 16 metres away, right and left of the middle.
    let scene = |eye: f32, on: bool, fog: Value| {
        level_with(
            vec![
                sea(on),
                cube("near", [1.5, eye, -4.5], [2.0, 2.0, 1.0]),
                cube("far", [-6.0, eye, -16.5], [8.0, 8.0, 1.0]),
                camera([0.0, eye, 0.0], [0.0; 3], 0.1),
            ],
            fog,
            json!({}),
        )
    };
    let middle = SIZE[1] as usize / 2;
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let unused = draw(&harness, &scene(-3.0, false, Value::Null), &smooth(samples));
        assert!(!made(&harness), "nothing is made with Underwater off");
        for eye in [1.0, -10.5] {
            let clear = draw(&harness, &scene(eye, true, Value::Null), &smooth(samples));
            assert!(!made(&harness), "nor above the water, nor under its Depth");
            assert!(clear == draw(&harness, &scene(eye, false, Value::Null), &smooth(samples)));
        }
        assert!(close(light(&unused, 220, middle), [1.0; 3], 0.01));
        let under = draw(&harness, &scene(-3.0, true, Value::Null), &smooth(samples));
        assert!(made(&harness));
        for (name, x, depth) in [("near", 220, 4.0), ("far", 100, 16.0)] {
            let reach = ray(x, middle, 0.0).length() * (depth - 0.1);
            let left = (-3.0 * reach / 10.0).exp();
            let expected = DEEP.map(|channel| left + channel * (1.0 - left));
            let got = light(&under, x, middle);
            eprintln!("GPU probe: {samples}x {name}: {got:?}, expected {expected:?}");
            assert!(close(got, expected, 0.012), "{name}");
        }
        // The scene's fog does not count again over the same water.
        let mist = json!({"mode":"exponential", "color":[1.0, 0.0, 0.0], "density":0.05,
            "sky_affect":0.0});
        let dry = draw(
            &harness,
            &scene(-3.0, false, mist.clone()),
            &smooth(samples),
        );
        let dry = light(&dry, 220, middle);
        assert!(dry[1] < 0.9, "the fog shows without the water: {dry:?}");
        let misty = draw(&harness, &scene(-3.0, true, mist), &smooth(samples));
        let (got, plain) = (light(&misty, 220, middle), light(&under, 220, middle));
        eprintln!("GPU probe: {samples}x with scene fog {got:?}, without {plain:?}");
        assert!(close(got, plain, 0.012));
        // Coming up, the view is clear at once and holds nothing.
        draw(&harness, &scene(1.0, true, Value::Null), &at(1.1));
        assert!(!made(&harness));
    }
}

/// The first wet row of a column: from the picture, from the surface as it is
/// drawn where that pixel cuts the near plane, and from the waves
/// `Water:height_at` gives there.
fn lines(pixels: &[u8], volume: &WaterVolume, eye: Vec3, near: f32, time: f32) -> Vec<[f32; 4]> {
    let rows = SIZE[1] as usize;
    (0..SIZE[0] as usize)
        .step_by(8)
        .filter_map(|x| {
            let drawn = (0..rows).find(|&y| light(pixels, x, y)[0] < 0.5)?;
            let held = (0..rows).find(|&y| {
                let at = eye + ray(x, y, PITCH) * near;
                volume.contains(at.as_dvec3(), time)
            })?;
            let shown = (0..rows).find(|&y| {
                let at = (eye + ray(x, y, PITCH) * near).as_dvec3();
                at.y < volume.drawn_at(at.x, at.z, time)
            })?;
            Some([x as f32, drawn as f32, shown as f32, held as f32])
        })
        .collect()
}

/// Down far enough that every ray under the surface stays there.
const PITCH: f32 = -0.75;

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn the_waterline_is_where_height_at_says_gpu_probe() {
    let near = 0.5;
    let place = DVec3::new(0.4, 2.0, -0.3);
    // A grid with four cells across the shortest wave, and one so large that
    // its cells are longer than that wave.
    for (size, samples, scale, temporal) in [
        (8.0, 1, None, false),
        (8.0, 4, None, false),
        (8.0, 4, Some(0.5), false),
        (8.0, 4, None, true),
        (60.0, 1, None, false),
        (60.0, 4, None, false),
    ] {
        let fields = json!({"size":[size, size], "wave_height":0.12, "wave_length":0.9,
            "wave_speed":0.6, "direction":25.0, "underwater_color":[0.0, 0.0, 0.0],
            "underwater_visibility":0.1, "underwater_distortion":0.3});
        let mut wet = fields.clone();
        wet["underwater"] = json!(true);
        let authored: Water = serde_json::from_value(wet).unwrap();
        let volume = WaterVolume::new(&authored, DMat4::from_translation(place)).unwrap();
        let harness = Harness::new(SIZE, samples);
        let mut bends: f32 = 0.0;
        let (mut worst, mut waves, mut bare, mut seen): (f32, f64, usize, usize) = (0.0, 0.0, 0, 0);
        for step in 0..8 {
            let time = 0.4 + step as f32 * 0.83;
            // The middle of the near plane is at the surface.
            let mut eye = Vec3::new(1.0, 0.0, 2.0);
            let cut = eye + ray(160, 90, PITCH) * near;
            let surface = volume.surface_at(f64::from(cut.x), f64::from(cut.z), time) as f32;
            eye.y = surface - (cut.y - eye.y);
            let scene = level_with(
                vec![
                    water("sea", place.as_vec3().to_array(), fields.clone()),
                    camera(eye.to_array(), [PITCH, 0.0, 0.0], near),
                ],
                Value::Null,
                json!({"anti_aliasing":if temporal { "taa" } else { "off" }}),
            );
            let shot = Shot {
                render_scale: scale,
                temporal,
                samples: if temporal { 1 } else { samples },
                ..at(time)
            };
            let mut pixels = draw(&harness, &scene, &shot);
            for _ in 0..8 * usize::from(temporal) {
                pixels = draw(&harness, &scene, &shot);
            }
            let rows = lines(&pixels, &volume, eye, near, time);
            assert!(rows.len() >= 30, "a line across the view: {}", rows.len());
            seen += rows.len();
            // The same with a surface that hides the white behind it.
            let mut solid = scene.clone();
            for part in solid.objects.iter_mut().flat_map(|o| &mut o.components) {
                if let rot_scene::component_scene::Component::Water(water) = &mut part.kind {
                    (water.opacity, water.shore_fade) = (1.0, 0.0);
                }
            }
            let solid = draw(&harness, &solid, &shot);
            for &[column, drawn, shown, held] in &rows {
                worst = worst.max((drawn - shown).abs());
                bends = bends.max((held - rows[0][3]).abs());
                let (column, drawn) = (column as usize, drawn as usize);
                let line = (eye + ray(column, drawn, PITCH) * near).as_dvec3();
                waves = waves.max((line.y - volume.surface_at(line.x, line.z, time)).abs());
                // Above the line is the surface, with no gap between them.
                let above = drawn.checked_sub(4).map(|y| light(&solid, column, y));
                bare += usize::from(above.is_some_and(|light| light[0] > 0.95));
            }
        }
        eprintln!(
            "GPU probe: size {size} {samples}x scale {scale:?} TAA {temporal}: {seen} columns at 8 \
             times, at most {worst} rows from the drawn surface and {waves:.4} m from height_at; {bare} \
             bare; the line spans {bends} rows"
        );
        assert!(bends > 12.0, "a wave crosses the lens: {bends}");
        assert!(worst <= if scale.is_some() { 3.0 } else { 1.5 }, "{worst}");
        assert!(size > 10.0 || waves <= 0.022, "{waves}");
        assert_eq!(bare, 0, "no gap between the line and the surface");
    }
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn two_waters_at_different_heights_keep_their_own_gpu_probe() {
    let pool = |id: &str, x: f32, y: f32, color: [f32; 3], sight: f32| {
        water(
            id,
            [x, y, 0.0],
            json!({"size":[10.0, 40.0], "wave_height":0.0, "underwater_color":color,
                "underwater_visibility":sight}),
        )
    };
    let (red, green) = ([0.5, 0.0, 0.0], [0.0, 0.5, 0.0]);
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let middle = SIZE[1] as usize / 2;
        let look = |eye: [f32; 3], turn: f32, sight: f32| {
            let scene = level(vec![
                pool("upper", -5.0, 1.0, red, sight),
                pool("lower", 5.0, -1.0, green, 0.1),
                camera(eye, [0.0, turn, 0.0], 0.1),
            ]);
            let pixels = draw(&harness, &scene, &smooth(samples));
            [80, 240].map(|x| light(&pixels, x, middle))
        };
        let both = look([0.0, -2.0, 0.0], 0.0, 0.1);
        let one = look([0.0, 0.0, 0.0], 0.0, 0.1);
        // From a metre inside the upper, east through its side into the lower.
        let through = look([-1.0, -2.0, 0.0], -std::f32::consts::FRAC_PI_2, 6.0);
        eprintln!("GPU probe: two waters: both {both:?}, one {one:?}, through {through:?}");
        assert!(close(both[0], red, 0.02) && close(both[1], green, 0.02));
        assert!(close(one[0], red, 0.02) && close(one[1], [1.0; 3], 0.02));
        for side in through {
            // About a metre of the upper at a Visibility of 6, then the lower.
            assert!((0.17..0.27).contains(&side[0]) && (0.25..0.34).contains(&side[1]));
        }
    }
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn split_screen_render_textures_and_flat_views_decide_for_themselves_gpu_probe() {
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let middle = SIZE[1] as usize / 2;
        let sea = || {
            water(
                "sea",
                [0.0; 3],
                json!({"size":[40.0, 40.0], "wave_height":0.0, "underwater_color":DEEP,
                "underwater_visibility":0.1}),
            )
        };
        let with = |id: &str, y: f32, output: Value| {
            let mut camera = camera([0.0, y, 0.0], [0.0; 3], 0.1);
            camera["id"] = json!(id);
            camera["components"][0]["id"] = json!(format!("{id}-part"));
            camera["components"][0]["output"] = output;
            camera
        };
        let half = |x: f32, primary: bool| json!({"type":"viewport", "rect":[x, 0.0, 0.5, 1.0], "primary":primary, "order":0});
        let split = level(vec![
            sea(),
            with("left", -2.0, half(0.0, true)),
            with("right", 2.0, half(0.5, false)),
        ]);
        let pixels = draw(&harness, &split, &smooth(samples));
        let [under, over] = [80, 240].map(|x| light(&pixels, x, middle));
        eprintln!("GPU probe: split screen: under {under:?}, over {over:?}");
        assert!(close(under, DEEP, 0.02) && close(over, [1.0; 3], 0.02));
        // A camera above the water watches a screen fed by one under it.
        let mut fed = level(vec![
            sea(),
            cube("monitor", [0.0, 2.0, -3.0], [2.0, 2.0, 0.1]),
            with("main", 2.0, Value::Null),
            with(
                "feed-camera",
                -2.0,
                json!({"type":"texture", "name":"feed", "size":[64, 64], "format":"rgba8_srgb",
                "excluded_objects":["monitor"]}),
            ),
        ]);
        fed.materials
            .get_mut("white")
            .unwrap()
            .base_color_render_texture =
            Some(rot_scene::camera_output::RenderTextureName("feed".into()));
        draw(&harness, &fed, &smooth(samples));
        let pixels = draw(&harness, &fed, &smooth(samples));
        let (shown, beside) = (light(&pixels, 160, middle), light(&pixels, 20, middle));
        eprintln!("GPU probe: render texture: screen {shown:?}, beside it {beside:?}");
        assert!(close(shown, DEEP, 0.02) && close(beside, [1.0; 3], 0.02));
        // Orthographic views and Legacy SDR have no water to be under.
        let flat = lens(
            [0.0, -2.0, 0.0],
            [0.0; 3],
            json!({"type":"transform_orthographic", "vertical_size":4.0,
            "clip":{"near":0.1, "far":100.0}}),
        );
        let flat = draw(&harness, &level(vec![sea(), flat]), &smooth(samples));
        assert!(!made(&harness) && close(light(&flat, 160, middle), [1.0; 3], 0.01));
        let mut legacy = level(vec![sea(), camera([0.0, -2.0, 0.0], [0.0; 3], 0.1)]);
        legacy.display = rot_scene::DisplayProfile::LegacySdr;
        draw(&harness, &legacy, &smooth(samples));
        assert!(!made(&harness));
    }
}

/// Ambient occlusion fades with what it darkens, and is not put on twice.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn ambient_occlusion_fades_with_the_scene_gpu_probe() {
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let middle = SIZE[1] as usize / 2;
        let look = |on: bool, sight: f32| {
            let scene = level_with(
                vec![
                    water(
                        "sea",
                        [0.0, 5.0, 0.0],
                        json!({"size":[40.0, 40.0], "wave_height":0.0, "underwater_color":DEEP,
                        "underwater":on, "underwater_visibility":sight}),
                    ),
                    cube("floor", [0.0, -1.0, -5.0], [20.0, 1.0, 20.0]),
                    cube("wall", [0.0, 0.0, -4.0], [20.0, 8.0, 0.5]),
                    camera([0.0; 3], [0.0; 3], 0.1),
                ],
                Value::Null,
                json!({"ssao":{"enabled":true, "radius":0.6, "intensity":3.0}}),
            );
            draw(&harness, &scene, &smooth(samples))
        };
        let darkest = |pixels: &[u8]| {
            (middle..SIZE[1] as usize)
                .map(|y| light(pixels, 160, y)[1])
                .fold(1.0, f32::min)
        };
        let dry = darkest(&look(false, 1.0));
        let clear = darkest(&look(true, 10_000.0));
        let murky = darkest(&look(true, 0.5));
        eprintln!("GPU probe: darkest: dry {dry:.3}, clear water {clear:.3}, murky {murky:.3}");
        assert!(dry < 0.85, "the corner is shaded: {dry}");
        assert!((clear - dry).abs() < 0.02 && (murky - DEEP[1]).abs() < 0.02);
    }
}

/// GPU time of the pass and the whole frame at 1080p, and the frame's time
/// on the CPU: no water, water with Underwater off, and with it on above,
/// half under and under.
#[ignore = "benchmark: a camera under water at 1920x1080 on a GPU"]
#[test]
fn underwater_cost_timing() {
    let load = || std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let median = |mut values: Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
    };
    for samples in [1, 4] {
        let harness = Harness::new([1920, 1080], samples);
        let info = harness.render.adapter.get_info();
        eprintln!(
            "{:?} {} ({}), 1920x1080, {samples}x; load {}",
            info.backend,
            info.name,
            info.driver_info,
            load().trim()
        );
        for (name, eye, sea) in [
            ("no water", 2.0, None),
            ("off, above", 2.0, Some(false)),
            ("off, under", -2.0, Some(false)),
            ("on, above", 2.0, Some(true)),
            ("on, half under", 0.0, Some(true)),
            ("on, under", -2.0, Some(true)),
        ] {
            let mut objects = vec![
                cube("floor", [0.0, -5.5, -20.0], [80.0, 1.0, 80.0]),
                cube("rock", [2.0, -2.0, -8.0], [2.0, 6.0, 2.0]),
                camera([0.0, eye, 0.0], [-0.1, 0.0, 0.0], 0.1),
            ];
            if let Some(on) = sea {
                objects.push(water(
                    "sea",
                    [0.0; 3],
                    json!({"size":[80.0, 80.0], "opacity":0.8, "underwater":on,
                        "underwater_distortion":0.3}),
                ));
            }
            let scene = level(objects);
            let (mut pass, mut span, mut wall) = (Vec::new(), Vec::new(), Vec::new());
            for step in 0..80 {
                let receipt = profiler::Receipt::default();
                let start = Instant::now();
                draw(
                    &harness,
                    &scene,
                    &Shot {
                        receipt: Some(receipt.clone()),
                        samples,
                        ..at(1.0 + step as f32 / 60.0)
                    },
                );
                (harness.render.device)
                    .poll(wgpu::PollType::wait_indefinitely())
                    .unwrap();
                if step < 20 {
                    continue;
                }
                wall.push(start.elapsed().as_secs_f64() * 1e3);
                let passes = receipt.sample().passes;
                pass.extend(passes.get(profiler::GpuPass::Underwater).map(|us| us / 1e3));
                span.extend(passes.span_us.map(|us| us / 1e3));
            }
            eprintln!(
                "{name:>15}: pass {:.2} ms, every pass {:.2} ms, frame {:.2} ms",
                median(pass),
                median(span),
                median(wall)
            );
        }
        eprintln!("load after {}", load().trim());
    }
}
