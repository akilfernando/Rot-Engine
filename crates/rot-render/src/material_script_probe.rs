//! Offscreen checks of script material changes and the material preview:
//! per-object values on one of two objects sharing a material, a swapped
//! material against the same material assigned in the scene, and the
//! preview image following a field change.
use super::particle_probe::Harness;
use super::*;
use rot_scene::component_scene::{
    CameraClip, ComponentScene, ObjectHierarchy, TransformCameraPose, TransformProjection,
};
use rot_scene::{
    ComponentDrawPlan, MaterialOverrides, MeshRuntimeOverride, OpaqueMaterial,
    RuntimeVisualOverrides, SceneDrawFrame,
};
use std::collections::HashMap;
use std::time::Duration;

const SIZE: [u32; 2] = [192, 128];

fn paint(tint: [f32; 3]) -> OpaqueMaterial {
    OpaqueMaterial {
        tint,
        response: rot_scene::MaterialResponse::dielectric(),
        ..Default::default()
    }
}

/// Two cubes at x = -1 and x = 1 drawing `left` and `right`, lit by a sun
/// behind the camera.
fn scene(left: &str, right: &str) -> ComponentScene {
    let cube = |id: &str, x: f32, material: &str| {
        format!(
            r#"{{"id":"{id}","name":"{id}","enabled":true,"parent":null,
            "transform":{{"translation":[{x},0,0],"rotation":[0,0,0],"scale":[1,1,1]}},
            "components":[{{"id":"{id}-mesh","enabled":true,"type":"mesh_renderer",
            "geometry":{{"type":"cube"}},"tint":[1,1,1,1],"material":"{material}"}}]}}"#
        )
    };
    let file = format!(
        r#"{{"format":"rot-scene","format_version":{},"scene":{{
        "id":"material-script-probe","objects":[
        {{"id":"sun","name":"sun","enabled":true,"parent":null,
        "transform":{{"translation":[0,0,0],"rotation":[-0.3,0,0],"scale":[1,1,1]}},
        "components":[{{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
        "intensity":1.0,"kind":{{"type":"directional"}}}}]}},
        {},{}],
        "materials":{{"red":{{"tint":[1,1,1],"filter":"linear","address":"repeat"}},
        "green":{{"tint":[1,1,1],"filter":"linear","address":"repeat"}}}},
        "background":[0,0,0],
        "display":{{"type":"surface_hdr","exposure_stops":0.0}}}}}}"#,
        rot_scene::component_scene::FORMAT_VERSION,
        cube("left", -1.0, left),
        cube("right", 1.0, right),
    );
    let mut scene = ComponentScene::read_json(file.as_bytes()).unwrap();
    scene.materials.insert("red".into(), paint([0.8, 0.1, 0.1]));
    scene
        .materials
        .insert("green".into(), paint([0.1, 0.8, 0.1]));
    scene
}

/// `scene` drawn after `overrides`, as Play builds it.
fn frame(scene: &ComponentScene, overrides: &RuntimeVisualOverrides) -> SceneDrawFrame {
    let hierarchy = ObjectHierarchy::build(&scene.objects).unwrap();
    let indices: HashMap<String, usize> = scene
        .objects
        .iter()
        .enumerate()
        .map(|(index, object)| (object.id.clone(), index))
        .collect();
    let plan = ComponentDrawPlan::new(scene, &hierarchy, &indices, 1, &Default::default()).unwrap();
    let local: Vec<_> = scene.objects.iter().map(|o| o.transform.clone()).collect();
    let mut world = Vec::new();
    scene
        .resolve_world_matrices_into(&hierarchy, &local, &mut world)
        .unwrap();
    let mut rotations = Vec::new();
    scene.resolve_world_rotations_into(&hierarchy, &local, &mut rotations);
    plan.build_frame_with_overrides(scene, &hierarchy, &world, &rotations, overrides)
        .unwrap()
}

fn camera(orthographic: bool) -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0, 0.0, 5.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: if orthographic {
            TransformProjection::Orthographic { vertical_size: 3.0 }
        } else {
            TransformProjection::Perspective {
                vertical_fov_degrees: 36.0,
            }
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

fn draw(harness: &Harness, frame: &SceneDrawFrame, pose: TransformCameraPose) -> Vec<u8> {
    let textures = BTreeMap::new();
    harness.draw_from(frame, &textures, false, ShadingMode::Lit, pose);
    {
        let mut renderer = harness.render.renderer.write();
        let resources = renderer.callback_resources.get_mut::<Resources>().unwrap();
        resources.surface_banks.finish_pending();
        resources.shadow_masks.finish_pending();
    }
    std::thread::sleep(Duration::from_millis(10));
    harness.draw_from(frame, &textures, true, ShadingMode::Lit, pose)
}

fn mesh_override(f: impl FnOnce(&mut MeshRuntimeOverride)) -> RuntimeVisualOverrides {
    let mut overrides = RuntimeVisualOverrides::default();
    f(overrides.meshes.entry("right-mesh".into()).or_default());
    overrides
}

#[test]
#[ignore = "offscreen Vulkan per-object material values, swaps and the material preview"]
fn material_script_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let ortho = camera(true);
    let shared = scene("red", "red");

    // Two cubes share Red; the right one alone is made blue by its values.
    let plain = draw(&harness, &frame(&shared, &Default::default()), ortho);
    let values = mesh_override(|ov| {
        ov.material_values = Some(std::sync::Arc::new(MaterialOverrides {
            tint: Some([0.1, 0.1, 0.8]),
            ..Default::default()
        }));
    });
    let valued = draw(&harness, &frame(&shared, &values), ortho);
    let [plain_left, plain_right, valued_left, valued_right] = [
        harness.pixel(&plain, -1.0, 0.0),
        harness.pixel(&plain, 1.0, 0.0),
        harness.pixel(&valued, -1.0, 0.0),
        harness.pixel(&valued, 1.0, 0.0),
    ];
    println!(
        "shared: left {plain_left:?} right {plain_right:?}; values: left {valued_left:?} right {valued_right:?}"
    );
    assert!(plain_left[0] > plain_left[2] + 40, "{plain_left:?}");
    assert_eq!(plain_left, plain_right, "the same material draws the same");
    assert_eq!(valued_left, plain_left, "the other cube is unchanged");
    assert!(valued_right[2] > valued_right[0] + 40, "{valued_right:?}");

    // A swap to Green draws as Green assigned in the scene.
    let swapped = draw(
        &harness,
        &frame(
            &shared,
            &mesh_override(|ov| ov.material = Some("green".into())),
        ),
        ortho,
    );
    let assigned = draw(
        &harness,
        &frame(&scene("red", "green"), &Default::default()),
        ortho,
    );
    let [swapped_right, assigned_right] = [
        harness.pixel(&swapped, 1.0, 0.0),
        harness.pixel(&assigned, 1.0, 0.0),
    ];
    println!("swapped right {swapped_right:?}; assigned right {assigned_right:?}");
    assert!(
        swapped_right[1] > swapped_right[0] + 40,
        "{swapped_right:?}"
    );
    assert_eq!(swapped, assigned, "every pixel matches");

    // The preview follows a field change.
    let preview = |material: &OpaqueMaterial, shape| {
        let (frame, pose) = material_preview::material_preview(material, shape).unwrap();
        draw(&harness, &frame, pose)
    };
    for shape in material_preview::PreviewShape::ALL {
        let red = preview(&paint([0.8, 0.1, 0.1]), shape);
        let blue = preview(&paint([0.1, 0.1, 0.8]), shape);
        let centre = |image: &[u8]| {
            let index = ((SIZE[1] / 2 * SIZE[0] + SIZE[0] / 2) * 4) as usize;
            std::array::from_fn::<i32, 3, _>(|channel| i32::from(image[index + channel]))
        };
        let [red_centre, blue_centre] = [centre(&red), centre(&blue)];
        println!("preview {shape:?}: red {red_centre:?} blue {blue_centre:?}");
        assert!(
            red_centre[0] > red_centre[2] + 30,
            "{shape:?} {red_centre:?}"
        );
        assert!(
            blue_centre[2] > blue_centre[0] + 30,
            "{shape:?} {blue_centre:?}"
        );
    }
}
