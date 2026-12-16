//! A Timeline keying a point light's range and a camera's far clip changes
//! what the stopped preview draws: a shorter range darkens the lit wall and
//! a far clip in front of it leaves the background.
use crate::*;
use rot_scene::component_scene::{ComponentScene, ObjectNode};
use rot_scene::timeline::{Timeline, TimelineEase};
use rot_scene::timeline_preview::TimelinePreview;
use rot_scene::timeline_property::{TimelinePropertyKey, TimelinePropertyTrack, TimelineValue};
use rot_scene::{SceneDrawFrame, Session};
use serde_json::json;

const SIZE: [u32; 2] = [64, 64];

fn object(id: &str, z: f32, scale: [f32; 3], component: serde_json::Value) -> ObjectNode {
    let mut component = component;
    component["id"] = json!(format!("{id}-part"));
    component["enabled"] = json!(true);
    serde_json::from_value(json!({
        "id": id, "name": id, "enabled": true, "parent": null,
        "transform": {"translation": [0, 0, z], "rotation": [0, 0, 0], "scale": scale},
        "components": [component],
    }))
    .unwrap()
}

fn key(time: f32, value: f32) -> TimelinePropertyKey {
    TimelinePropertyKey {
        time,
        value: TimelineValue::Number(value),
        ease: TimelineEase::Linear,
        curve: None,
    }
}

fn track(target: &str, field: &str, keys: Vec<TimelinePropertyKey>) -> TimelinePropertyTrack {
    TimelinePropertyTrack {
        target: target.into(),
        component: format!("{target}-part"),
        field: field.into(),
        keys,
    }
}

/// A camera at z 5 looking down -Z at a wall at z -5, with a point light at
/// z 2 between them. The Timeline shortens the light's range from 30 to 1
/// by 1 s and pulls the far clip from 100 to 5, in front of the wall, by
/// 2 s.
fn scene() -> (ComponentScene, Timeline) {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("keyed")).unwrap()).unwrap();
    scene.objects.extend([
        object(
            "camera",
            5.,
            [1.; 3],
            json!({"type": "camera", "view": {"type": "transform_perspective",
                "vertical_fov_degrees": 60, "clip": {"near": 0.1, "far": 100}}}),
        ),
        object(
            "wall",
            -5.,
            [20., 20., 0.2],
            json!({"type": "mesh_renderer", "geometry": {"type": "cube"}, "tint": [1, 1, 1, 1]}),
        ),
        object(
            "lamp",
            2.,
            [1.; 3],
            json!({"type": "light", "color": [1, 1, 1], "intensity": 8,
                "kind": {"type": "point", "range": 30}}),
        ),
    ]);
    let timeline = Timeline {
        duration: 3.0,
        property_tracks: vec![
            track("lamp", "kind.range", vec![key(0., 30.), key(1., 1.)]),
            track("camera", "view.clip.far", vec![key(0., 100.), key(2., 5.)]),
        ],
        ..Timeline::default()
    };
    (scene, timeline)
}

fn navigation() -> NavigationOptions {
    NavigationOptions {
        view_key: ViewKey::Game,
        player_view: true,
        ..Default::default()
    }
}

fn pixels(harness: &crate::particle_probe::Harness, frame: &SceneDrawFrame) -> Vec<u8> {
    for _ in 0..8 {
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    show_controls: false,
                    ..navigation()
                };
                let surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                receipt = render_game_draw_frame(
                    ui,
                    frame,
                    &[],
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &mut navigation,
                    surface,
                )
                .receipt;
            });
        });
        if receipt.is_fresh_painted() {
            return pixels;
        }
    }
    panic!("the view never painted");
}

#[test]
#[ignore = "requires a Vulkan adapter for viewport readback"]
fn timeline_keyed_light_range_and_far_clip_gpu_probe() {
    let harness = crate::particle_probe::Harness::new(SIZE, 1);
    let (scene, timeline) = scene();
    let mut preview = TimelinePreview::new(&scene, &timeline, 1.0 / 60.0).unwrap();
    let mut centre = |time: f64| {
        let frame = preview.sample(time).unwrap().frame;
        let image = pixels(&harness, &frame);
        let i = 4 * ((SIZE[1] as usize / 2) * SIZE[0] as usize + SIZE[0] as usize / 2);
        [image[i], image[i + 1], image[i + 2]].map(i32::from)
    };
    let lit = centre(0.0);
    let short = centre(1.5);
    let clipped = centre(2.5);
    eprintln!(
        "GPU probe: keyed range and far clip: lit {lit:?}, short {short:?}, clipped {clipped:?}"
    );
    let sum = |rgb: [i32; 3]| rgb.iter().sum::<i32>();
    assert!(
        sum(lit) > sum(short) + 30,
        "a range of 1 leaves the wall darker than 30: {lit:?} vs {short:?}"
    );
    assert_ne!(
        short, clipped,
        "a far clip of 5 leaves out the wall 10 away"
    );
}
