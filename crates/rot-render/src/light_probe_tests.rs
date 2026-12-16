//! A baked Light Probe replaces the sky's diffuse light inside a closed room.
use super::{particle_probe::Harness, *};
use half::f16;
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    Ambient, AntiAliasing, DisplayProfile, Lighting, MaterialResponse, OpaqueMaterial, PostProcess,
    Primitive, ResolvedLightProbe, SceneDrawFrame, Sky,
};
use std::sync::atomic::AtomicBool;

const BLUE: [f32; 3] = [0.08, 0.3, 0.9];
const AMBER: [f32; 3] = [1.0, 0.45, 0.08];
/// Where the probe samples the room: above the sphere, inside the box.
const PROBE: [f32; 3] = [0.0, 1.0, 0.0];

/// A grey sphere under a blue sky inside a closed box whose walls glow amber.
fn room() -> Scene {
    let mut scene = Scene::empty("light-probe-room");
    scene.lighting = Lighting::Authored {
        ambient: Ambient {
            color: [0.0; 3],
            intensity: 0.0,
        },
        lights: BTreeMap::new(),
    };
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.post_process = Some(PostProcess {
        anti_aliasing: AntiAliasing::Off,
        ..Default::default()
    });
    scene.sky = Some(Sky {
        zenith: BLUE,
        horizon: BLUE,
        ground: BLUE,
        intensity: 1.0,
        show_backdrop: true,
    });
    scene.materials.insert(
        "grey".into(),
        OpaqueMaterial {
            tint: [0.5; 3],
            response: MaterialResponse::Dielectric { roughness: 1.0 },
            ..Default::default()
        },
    );
    scene.materials.insert(
        "kiln".into(),
        OpaqueMaterial {
            tint: [0.02; 3],
            emission_color: AMBER,
            emission_intensity: 2.0,
            ..Default::default()
        },
    );
    let mut sphere = Object::procedural("sphere", None, Some(Primitive::Sphere));
    sphere.color = [1.0; 4];
    sphere.material = Some("grey".into());
    scene.objects.push(sphere);
    for (id, center, scale) in [
        ("floor", [0.0, -2.0, 0.0], [4.2, 0.1, 4.2]),
        ("ceiling", [0.0, 2.0, 0.0], [4.2, 0.1, 4.2]),
        ("east", [2.0, 0.0, 0.0], [0.1, 4.2, 4.2]),
        ("west", [-2.0, 0.0, 0.0], [0.1, 4.2, 4.2]),
        ("north", [0.0, 0.0, -2.0], [4.2, 4.2, 0.1]),
        ("south", [0.0, 0.0, 2.0], [4.2, 4.2, 0.1]),
    ] {
        let mut wall = Object::cube(id, None);
        wall.transform.translation = center;
        wall.transform.scale = scale;
        wall.material = Some("kiln".into());
        scene.objects.push(wall);
    }
    scene
}

/// Look straight down at the sphere's top from just under the ceiling.
fn camera() -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0, 1.6, 0.0],
        forward: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, -1.0],
        projection: TransformProjection::Orthographic { vertical_size: 0.4 },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.05,
            far: Some(4.0),
        }),
    }
}

fn center(harness: &Harness) -> Vec3 {
    let texture = {
        let renderer = harness.render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        let target = resources.views[ViewKey::Scene.index()]
            .as_ref()
            .unwrap()
            .target
            .as_ref()
            .unwrap();
        assert_eq!(target.format, HDR_COLOR);
        target.color.texture().clone()
    };
    let bytes = matched_sdr::read_texture(&harness.render.device, &harness.render.queue, &texture);
    let pixel = ((texture.height() / 2 * texture.width() + texture.width() / 2) * 8) as usize;
    Vec3::from_array(std::array::from_fn(|channel| {
        let at = pixel + channel * 2;
        f16::from_le_bytes([bytes[at], bytes[at + 1]]).to_f32()
    }))
}

#[test]
#[ignore = "offscreen Vulkan Light Probe bake and diffuse replacement"]
fn light_probe_gpu_probe() {
    let harness = Harness::new([96, 96], 1);
    let textures = BTreeMap::new();
    let draw = |scene: &Scene| {
        let frame = SceneDrawFrame::new(scene.clone(), None);
        harness.draw_from(&frame, &textures, false, ShadingMode::Lit, camera());
        center(&harness)
    };
    let mut scene = room();
    let sky_lit = draw(&scene);
    assert_eq!(
        super::reflection_probe_tests::local_pipeline_variants(&harness),
        0,
        "a scene without baked probes keeps the plain pipeline"
    );
    assert!(
        sky_lit.z > sky_lit.x * 2.0,
        "blue-tinted sky fill {sky_lit}"
    );

    // Bake twice from the same scene on this machine.
    let mut baker =
        probe_capture::ProbeBaker::new(harness.render.device.clone(), harness.render.queue.clone());
    let frame = SceneDrawFrame::new(scene.clone(), None);
    let meshes = BTreeMap::new();
    let cancel = AtomicBool::new(false);
    let mut bake = || {
        let start = std::time::Instant::now();
        let mut faces = Vec::new();
        let sh = baker
            .bake_irradiance(
                probe_capture::ProbeCaptureInputs {
                    frame: &frame,
                    meshes: &meshes,
                    textures: &textures,
                    position: PROBE.map(f64::from),
                },
                &cancel,
                |done| faces.push(done),
            )
            .unwrap();
        assert_eq!(faces, [1, 2, 3, 4, 5, 6]);
        eprintln!(
            "light probe bake {:.1} ms, L0 {:?}",
            start.elapsed().as_secs_f64() * 1000.0,
            sh[0]
        );
        sh
    };
    let first = bake();
    let second = bake();
    for (a, b) in first.iter().flatten().zip(second.iter().flatten()) {
        assert!(
            (a - b).abs() <= 1e-4 * a.abs().max(1.0),
            "{first:?} {second:?}"
        );
    }
    assert!(
        first[0][0] > first[0][2] * 2.0,
        "the room's light is amber {:?}",
        first[0]
    );

    let probe = |center: [f32; 3]| ResolvedLightProbe {
        id: "kiln".into(),
        center,
        radius: 3.0,
        blend_distance: 2.0,
        intensity: 1.0,
        sh: first,
    };
    scene.light_probes = vec![probe(PROBE)];
    let room_lit = draw(&scene);
    eprintln!("sphere top: sky {sky_lit}, probe {room_lit}");
    assert!(
        room_lit.x > room_lit.z * 2.0 && room_lit.x > sky_lit.x * 2.0,
        "amber room light {room_lit}, sky {sky_lit}"
    );
    assert!(
        super::reflection_probe_tests::local_pipeline_variants(&harness) >= 1,
        "the Light Probe variant drew the sphere"
    );

    // Radius 3 and blend 2 at a distance of 2: smoothstep(0.5) is one half.
    scene.light_probes = vec![probe([2.0, 0.0, 0.0])];
    let halfway = draw(&scene);
    let expected = (sky_lit + room_lit) * 0.5;
    let separation = (room_lit - sky_lit).abs();
    assert!(
        (halfway - expected)
            .abs()
            .cmple(separation * 0.03 + Vec3::splat(2e-3))
            .all(),
        "halfway {halfway}, expected {expected}"
    );

    // An unbaked or out-of-range probe leaves the sky's light.
    scene.light_probes = vec![probe([0.0, 9.0, 0.0])];
    let outside = draw(&scene);
    assert!(
        (outside - sky_lit).abs().max_element() <= 2e-3,
        "outside {outside}, sky {sky_lit}"
    );
    scene.light_probes.clear();
    assert_eq!(draw(&scene), sky_lit);

    if let Some(path) = std::env::var_os("ROT_WORKSHOP_LIGHT_PROBE_OUT") {
        export_workshop(&mut baker, std::path::Path::new(&path));
    }
}

/// Optional sample regeneration through the same capture path: the Beacon
/// Workshop kiln probe's coefficients as JSON, for its `sh` field.
fn export_workshop(baker: &mut probe_capture::ProbeBaker, output: &std::path::Path) {
    use rot_scene::{component_scene::ComponentScene, ComponentDrawPlan};
    use std::io::Write;

    let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/beacon-workshop/workshop.scene.json");
    let scene = ComponentScene::read_json(std::fs::File::open(&sample).unwrap())
        .expect("workshop sample must parse");
    let owner = scene
        .objects
        .iter()
        .position(|object| object.id == "kiln-light")
        .unwrap();
    let position = scene.world_matrices().unwrap()[owner]
        .w_axis
        .truncate()
        .to_array();
    let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
    let sh = baker
        .bake_irradiance(
            probe_capture::ProbeCaptureInputs {
                frame: &frame,
                meshes: &BTreeMap::new(),
                textures: &BTreeMap::new(),
                position,
            },
            &AtomicBool::new(false),
            |_| {},
        )
        .expect("bake the workshop kiln probe");
    let rounded = sh.map(|rgb| rgb.map(|value| (value * 1.0e4).round() / 1.0e4));
    std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(output)
        .expect("create a new workshop coefficients file")
        // Debug output of nested float arrays is valid JSON.
        .write_all(format!("{rounded:?}").as_bytes())
        .unwrap();
    eprintln!("Workshop kiln probe from {position:?}: {rounded:?}");
}

/// A sphere's top from just above it, wherever it is along X.
fn camera_over(x: f32) -> TransformCameraPose {
    TransformCameraPose {
        eye: [x, 1.6, 0.0],
        ..camera()
    }
}

/// A dark room with an amber glowing wall to the west and a blue one to the
/// east, a grey sphere at `ball` and, when baked, a Light Probe Volume over
/// the middle: 4 by 2 by 2 probes in a 4 by 2 by 2 box with a 1 m fade.
fn volume_room(ball: f32, baked: bool) -> rot_scene::component_scene::ComponentScene {
    use rot_scene::component_scene::ComponentScene;
    let object = |id: &str, at: [f32; 3], scale: [f32; 3], parts: serde_json::Value| {
        serde_json::json!({"id":id,"name":id,"enabled":true,"parent":null,
            "transform":{"translation":at,"rotation":[0,0,0],"scale":scale},"components":parts})
    };
    let mesh = |id: &str, shape: &str, material: &str| {
        let geometry = if shape == "cube" {
            serde_json::json!({"type":"cube"})
        } else {
            serde_json::json!({"type":"primitive","shape":shape})
        };
        serde_json::json!([{"id":id,"enabled":true,"type":"mesh_renderer",
            "geometry":geometry,"tint":[1,1,1,1],"material":material}])
    };
    let mut volume = serde_json::json!({"id":"grid","enabled":true,"type":"light_probe_volume",
        "size":[4,2,2],"probes":[4,2,2],"blend_distance":1.0});
    if baked {
        volume["baked"] = serde_json::json!({"texture":"grid-light","inputs":"0".repeat(64)});
    }
    let glow = |color: [f32; 3]| {
        serde_json::json!({"tint":[0.02,0.02,0.02],"emission_color":color,"emission_intensity":4.0,
            "response":{"type":"dielectric","roughness":1.0},"metallic":0,
            "filter":"linear","address":"repeat"})
    };
    let bytes = serde_json::to_vec(
        &serde_json::json!({"format":"rot-scene","format_version":23,
            "scene":{"id":"volume-room","objects":[
                object("ball",[ball,1.0,0.0],[1.0,1.0,1.0],mesh("ball-mesh","sphere","grey")),
                object("west",[-5.0,1.0,0.0],[0.2,6.0,8.0],mesh("west-mesh","cube","amber")),
                object("east",[5.0,1.0,0.0],[0.2,6.0,8.0],mesh("east-mesh","cube","blue")),
                object("room",[0.0,1.0,0.0],[1.0,1.0,1.0],serde_json::json!([volume]))],
            "materials":{
                "grey":{"tint":[0.5,0.5,0.5],"response":{"type":"dielectric","roughness":1.0},
                    "metallic":0,"filter":"linear","address":"repeat"},
                "amber":glow(AMBER),"blue":glow(BLUE)},
            "sky":{"zenith":[0.03,0.03,0.03],"horizon":[0.03,0.03,0.03],"ground":[0.03,0.03,0.03],
                "intensity":1.0,"show_backdrop":true},
            "ambient":{"color":[0,0,0],"intensity":0},
            "display":{"type":"surface_hdr","exposure_stops":0}
        }}),
    )
    .unwrap();
    let mut scene = ComponentScene::read_json(bytes.as_slice()).unwrap();
    scene.post_process = Some(PostProcess {
        anti_aliasing: AntiAliasing::Off,
        ..Default::default()
    });
    scene
}

#[test]
#[ignore = "offscreen Vulkan Light Probe Volume bake and smooth blend"]
fn light_probe_volume_gpu_probe() {
    use rot_scene::{component_scene::Component, ComponentDrawPlan};
    let harness = Harness::new([96, 96], 1);
    let frame = |scene: &rot_scene::component_scene::ComponentScene| {
        ComponentDrawPlan::build_initial_frame(scene, 0, &Default::default()).unwrap()
    };

    // Bake every probe of the volume with the ball out of the way.
    let room = volume_room(50.0, false);
    let positions = {
        let Component::LightProbeVolume(volume) = &room.objects[3].components[0].kind else {
            unreachable!()
        };
        volume.probe_positions(room.world_matrices().unwrap()[3])
    };
    let mut baker =
        probe_capture::ProbeBaker::new(harness.render.device.clone(), harness.render.queue.clone());
    let capture = frame(&room);
    let start = std::time::Instant::now();
    let baked: Vec<_> = positions
        .iter()
        .map(|&position| {
            Some(
                baker
                    .bake_irradiance(
                        probe_capture::ProbeCaptureInputs {
                            frame: &capture,
                            meshes: &BTreeMap::new(),
                            textures: &BTreeMap::new(),
                            position,
                        },
                        &AtomicBool::new(false),
                        |_| {},
                    )
                    .unwrap(),
            )
        })
        .collect();
    eprintln!(
        "volume bake: {} probes in {:.0} ms",
        baked.len(),
        start.elapsed().as_secs_f64() * 1000.0
    );
    let west = baked[0].unwrap()[0];
    let east = baked[3].unwrap()[0];
    assert!(
        west[0] > west[2] && east[2] > east[0],
        "west {west:?}, east {east:?}"
    );
    let texture = rot_assets::decode_texture_source(
        rot_assets::TextureSourceFormat::Hdr,
        &light_probe_volume::encode(&baked),
        rot_assets::TextureRole::BaseColor,
    )
    .unwrap();
    let textures = BTreeMap::from([("grid-light".to_owned(), Arc::new(texture))]);

    // Roll the ball from well west of the box to well east of it.
    let draw = |x: f32, baked: bool| {
        let scene = volume_room(x, baked);
        harness.draw_from(
            &frame(&scene),
            &textures,
            false,
            ShadingMode::Lit,
            camera_over(x),
        );
        center(&harness)
    };
    let path: Vec<f32> = (0..=136).map(|step| -3.4 + step as f32 * 0.05).collect();
    let lit: Vec<Vec3> = path.iter().map(|&x| draw(x, true)).collect();
    let (low, high) = lit
        .iter()
        .fold((Vec3::MAX, Vec3::MIN), |(low, high), &color| {
            (low.min(color), high.max(color))
        });
    let range = (high - low).max_element();
    let steepest = lit
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs().max_element())
        .fold(0.0, f32::max);
    let at = |x: f32| lit[((x + 3.4) / 0.05).round() as usize];
    eprintln!(
        "volume path: west {} middle {} east {}, range {range}, steepest step {steepest} ({:.1}% of the range)",
        at(-1.8),
        at(0.0),
        at(1.8),
        100.0 * steepest / range
    );
    assert!(at(-1.8).x > at(-1.8).z * 1.5, "amber west {}", at(-1.8));
    assert!(at(1.8).z > at(1.8).x * 1.5, "blue east {}", at(1.8));
    // The bound: no step between positions 5 cm apart moves any channel by
    // more than a tenth of the colour's whole range along the path. A hard
    // edge would move it by most of the range at once.
    assert!(
        steepest <= 0.1 * range,
        "steepest step {steepest} of range {range}"
    );
    // Past the blend distance the ball has the sky's light, as without a bake.
    for x in [-3.4, 3.4] {
        let sky = draw(x, false);
        assert!(
            (at(x) - sky).abs().max_element() <= 2e-3,
            "at {x}: {} against the sky's {sky}",
            at(x)
        );
    }
}

/// `count` small grey spheres spread through the volume room's box, shifted
/// along X by `shift`.
fn crowd(count: usize, shift: f32, baked: bool) -> rot_scene::component_scene::ComponentScene {
    let mut scene = volume_room(50.0, baked);
    let ball = scene.objects[0].clone();
    scene.objects.remove(0);
    for index in 0..count {
        let mut copy = ball.clone();
        copy.id = format!("ball-{index}");
        copy.name = copy.id.clone();
        copy.components[0].id = format!("ball-{index}-mesh");
        let (column, row) = ((index % 20) as f32, (index / 20) as f32);
        copy.transform.translation = [
            -1.9 + column * 0.19 + shift,
            0.2 + (index % 3) as f32 * 0.7,
            -0.9 + row * 0.19,
        ];
        copy.transform.scale = [0.15; 3];
        scene.objects.push(copy);
    }
    scene
}

#[test]
#[ignore = "offscreen Vulkan Light Probe Volume bake and frame timings"]
fn light_probe_volume_cost_probe() {
    use rot_scene::{component_scene::Component, ComponentDrawPlan};
    let harness = Harness::new([640, 360], 1);
    let room = volume_room(50.0, false);
    let positions = {
        let Component::LightProbeVolume(volume) = &room.objects[3].components[0].kind else {
            unreachable!()
        };
        let mut volume = volume.clone();
        volume.probes = [4, 4, 4];
        volume.probe_positions(room.world_matrices().unwrap()[3])
    };
    assert_eq!(positions.len(), 64);
    let capture = ComponentDrawPlan::build_initial_frame(&room, 0, &Default::default()).unwrap();
    let mut baker =
        probe_capture::ProbeBaker::new(harness.render.device.clone(), harness.render.queue.clone());
    let mut bake = |position| {
        baker
            .bake_irradiance(
                probe_capture::ProbeCaptureInputs {
                    frame: &capture,
                    meshes: &BTreeMap::new(),
                    textures: &BTreeMap::new(),
                    position,
                },
                &AtomicBool::new(false),
                |_| {},
            )
            .unwrap()
    };
    bake(positions[0]);
    let mut baked = Vec::new();
    for run in 0..3 {
        let start = std::time::Instant::now();
        baked = positions
            .iter()
            .map(|&position| Some(bake(position)))
            .collect();
        eprintln!(
            "4x4x4 bake run {run}: {:.0} ms",
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
    let mut grid = baked.clone();
    grid.truncate(16);
    let texture = rot_assets::decode_texture_source(
        rot_assets::TextureSourceFormat::Hdr,
        &light_probe_volume::encode(&grid),
        rot_assets::TextureRole::BaseColor,
    )
    .unwrap();
    let textures = BTreeMap::from([("grid-light".to_owned(), Arc::new(texture))]);

    // The per-object blend alone, on this thread.
    let scene = volume_room(50.0, true);
    let Component::LightProbeVolume(volume) = &scene.objects[3].components[0].kind else {
        unreachable!()
    };
    let resolved = volume
        .resolve("grid", scene.world_matrices().unwrap()[3])
        .unwrap();
    let plan = light_probes::Plan::with_volumes(&[], &[resolved], &textures);
    let mut blends = Vec::with_capacity(200);
    for run in 0..3 {
        let start = std::time::Instant::now();
        for frame in 0..1000 {
            blends.clear();
            for index in 0..200 {
                let point = Vec3::new(
                    -1.9 + (index % 20) as f32 * 0.19 + (frame % 10) as f32 * 0.02,
                    0.2 + (index % 3) as f32 * 0.7,
                    -0.9 + (index / 20) as f32 * 0.19,
                );
                std::hint::black_box(plan.row(point, &mut blends));
            }
        }
        eprintln!(
            "blend run {run}: {:.1} us for 200 objects",
            start.elapsed().as_secs_f64() * 1e6 / 1000.0
        );
    }

    // 200 spheres move through the box, one position per frame.
    let camera = TransformCameraPose {
        eye: [0.0, 1.0, 6.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Orthographic { vertical_size: 4.0 },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.05,
            far: Some(20.0),
        }),
    };
    for baked in [false, true, false, true] {
        let frames: Vec<_> = (0..30)
            .map(|step| {
                let scene = crowd(200, (step % 10) as f32 * 0.02, baked);
                ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap()
            })
            .collect();
        for frame in &frames[..5] {
            harness.draw_from(frame, &textures, true, ShadingMode::Lit, camera);
        }
        let start = std::time::Instant::now();
        for frame in &frames {
            harness.draw_from(frame, &textures, true, ShadingMode::Lit, camera);
        }
        eprintln!(
            "200 moving spheres, volume {}: {:.2} ms a frame",
            if baked { "baked" } else { "unbaked" },
            start.elapsed().as_secs_f64() * 1000.0 / frames.len() as f64
        );
    }
}
