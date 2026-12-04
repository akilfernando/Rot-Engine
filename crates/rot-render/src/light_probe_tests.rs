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
