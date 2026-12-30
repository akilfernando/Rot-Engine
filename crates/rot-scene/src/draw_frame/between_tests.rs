use super::*;
use crate::component_scene::{TransformCameraPose, TransformProjection};
use crate::{Object, Scene};

fn frame(rows: &[(&str, Mat4)]) -> SceneDrawFrame {
    let objects = rows
        .iter()
        .map(|(id, _)| Object {
            id: (*id).into(),
            name: None,
            transform: Transform::default(),
            color: [1.0; 4],
            mesh: None,
            primitive: None,
            material: None,
            collider: None,
        })
        .collect();
    let mut scene = Scene::empty("scene");
    scene.objects = objects;
    SceneDrawFrame::component_frame(
        Arc::new(scene),
        Arc::new(HierarchyDraw::from_component_frame(
            rows.iter().map(|(_, matrix)| *matrix).collect(),
            Arc::new(Lighting::Legacy),
            None,
        )),
        None,
    )
}

fn at(x: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(x, 0.0, 0.0))
}

fn shown(frame: &SceneDrawFrame, row: usize) -> Mat4 {
    frame.hierarchy().unwrap().matrices()[row]
}

#[test]
fn both_ends_are_the_ticks_own_and_a_spin_keeps_its_size() {
    let from = Mat4::from_scale(Vec3::new(1.0, 2.0, 3.0));
    let to = Mat4::from_scale_rotation_translation(
        Vec3::new(1.0, 2.0, 3.0),
        Quat::from_rotation_y(1.5),
        Vec3::new(0.5, 0.0, 0.0),
    );
    let (a, b) = (frame(&[("a", from)]), frame(&[("a", to)]));
    assert_eq!(shown(&a.between(&b, None, 0.0), 0), from);
    assert!(shown(&a.between(&b, None, 1.0), 0).abs_diff_eq(to, 1e-5));
    let half = shown(&a.between(&b, None, 0.5), 0);
    let expected = Mat4::from_scale_rotation_translation(
        Vec3::new(1.0, 2.0, 3.0),
        Quat::from_rotation_y(0.75),
        Vec3::new(0.25, 0.0, 0.0),
    );
    // The turn is applied outside the scale, so the box is not squeezed.
    assert!((half.determinant() - 6.0).abs() < 1e-3, "{half}");
    assert!(half.abs_diff_eq(expected, 1e-4), "{half} {expected}");
}

#[test]
fn an_object_placed_elsewhere_shows_no_picture_on_the_way() {
    let ticks = [0.0, 0.2, 20.0].map(|x| frame(&[("a", at(x))]));
    let picture = ticks[1].between(&ticks[2], Some(&ticks[0]), 0.5);
    assert_eq!(shown(&picture, 0), at(0.2), "held until the next tick");
    // The same step, taken every tick, is speed.
    let ticks = [0.0, 20.0, 40.0].map(|x| frame(&[("a", at(x))]));
    let picture = ticks[1].between(&ticks[2], Some(&ticks[0]), 0.5);
    assert_eq!(shown(&picture, 0), at(30.0));
    // So is any step up to one unit, with no tick before to compare.
    let ticks = [0.0, 1.0].map(|x| frame(&[("a", at(x))]));
    assert_eq!(shown(&ticks[0].between(&ticks[1], None, 0.25), 0), at(0.25));
}

#[test]
fn rows_are_matched_by_object_when_one_comes_or_goes() {
    let from = frame(&[("a", at(0.0)), ("b", at(5.0)), ("c", at(8.0))]);
    let to = frame(&[("b", at(5.5)), ("c", at(8.0)), ("d", at(9.0))]);
    let picture = from.between(&to, None, 0.5);
    assert_eq!(shown(&picture, 0), at(0.0), "gone next tick: held");
    assert_eq!(shown(&picture, 1), at(5.25));
    assert_eq!(shown(&picture, 2), at(8.0));
    assert_eq!(picture.hierarchy().unwrap().matrices().len(), 3);
}

#[test]
fn skins_the_clock_and_the_camera_move_together() {
    let pose = |x: f32| TransformCameraPose {
        eye: [x, 0.0, 0.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 60.0,
        },
        aspect_ratio: None,
        clip: None,
    };
    let make = |x: f32, time: f32| {
        let plain = frame(&[("a", at(0.0))]);
        let hierarchy = HierarchyDraw::from_component_frame_with_skins(
            vec![at(0.0)],
            vec![at(0.0), at(x)],
            vec![(0, 2)],
            Arc::new(Lighting::Legacy),
            None,
            Default::default(),
            Default::default(),
        );
        let mut made =
            SceneDrawFrame::component_frame(plain.snapshot(), Arc::new(hierarchy), Some(pose(x)));
        made.set_shader_time(time);
        made
    };
    let (from, to) = (make(0.0, 2.0), make(0.4, 3.0));
    let picture = from.between(&to, None, 0.25);
    assert_eq!(picture.shader_time(), 2.25);
    let hierarchy = picture.hierarchy().unwrap();
    assert!(hierarchy.skin_matrices()[1].abs_diff_eq(at(0.1), 1e-6));
    assert!((picture.transform_camera().unwrap().eye[0] - 0.1).abs() < 1e-6);
    // Across a change of scene the earlier tick stays.
    let mut other = to.clone();
    other.scene_mut().id = "other".into();
    assert_eq!(from.between(&other, None, 0.25).shader_time(), 2.0);
}

#[test]
fn a_moving_light_is_placed_and_its_switch_waits_for_the_tick() {
    let make = |x: f32, intensity: f32| {
        let mut light = crate::Light::directional(None);
        light.intensity = intensity;
        light.transform.translation = [x, 0.0, 0.0];
        light.transform.rotation = [0.0, x, 0.0];
        let lighting = Lighting::Authored {
            ambient: Default::default(),
            lights: [("light".to_owned(), light)].into(),
        };
        let hierarchy = HierarchyDraw::from_component_frame(vec![], Arc::new(lighting), None);
        SceneDrawFrame::component_frame(frame(&[]).snapshot(), Arc::new(hierarchy), None)
    };
    let picture = make(0.0, 1.0).between(&make(0.2, 9.0), None, 0.5);
    let light = picture.hierarchy().unwrap().lighting().light("light");
    let light = light.unwrap();
    assert!((light.transform.translation[0] - 0.1).abs() < 1e-6);
    assert!((light.transform.rotation[1] - 0.1).abs() < 1e-6);
    assert_eq!(light.intensity, 1.0);
}
