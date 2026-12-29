//! The asset Inspector's model preview: a model's objects under a fixed sun
//! and sky, seen from the front. The editor draws it in its own view slot;
//! nothing here is kept between frames.
use std::collections::BTreeMap;
use std::sync::Arc;

use glam::Vec3;
use rot_scene::component_scene::{
    CameraClip, Component, ComponentScene, ObjectNode, TransformCameraPose, TransformProjection,
    FORMAT_VERSION,
};
use rot_scene::{ComponentDrawPlan, OpaqueMaterial, SceneDrawFrame, SceneError};

use crate::component_preview;

const FOV_DEGREES: f32 = 30.0;

/// The preview scene of a placed model's `objects` and `materials`, and the
/// camera that fits them in a view of this aspect ratio. Only the surfaces
/// and their skins are kept.
pub fn model_preview(
    mut objects: Vec<ObjectNode>,
    materials: BTreeMap<String, OpaqueMaterial>,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    aspect: f32,
) -> Result<(SceneDrawFrame, TransformCameraPose), SceneError> {
    let file = format!(
        r#"{{"format":"rot-scene","format_version":{FORMAT_VERSION},"scene":{{
        "id":"model-preview","objects":[
        {{"id":"sun","name":"sun","enabled":true,"parent":null,
        "transform":{{"translation":[0,0,0],"rotation":[-0.6,0.5,0],"scale":[1,1,1]}},
        "components":[{{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
        "intensity":1.4,"kind":{{"type":"directional"}}}}]}}],
        "background":[0.09,0.09,0.1],
        "display":{{"type":"surface_hdr","exposure_stops":0.0}},
        "sky":{{"zenith":[0.32,0.36,0.42],"horizon":[0.3,0.3,0.32],
        "ground":[0.12,0.11,0.1],"intensity":0.8}}}}}}"#
    );
    let mut scene = ComponentScene::read_json(file.as_bytes())?;
    for object in &mut objects {
        object.components.retain(|component| {
            matches!(
                component.kind,
                Component::MeshRenderer { .. } | Component::Skin { .. }
            )
        });
    }
    scene.objects.extend(objects);
    scene.materials.extend(materials);
    scene.validate()?;
    let frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default())?;
    let (low, high) = component_preview::drawn_bounds(&frame, meshes)
        .ok_or_else(|| SceneError::Invalid("The model has nothing to draw.".into()))?;
    // Far enough for the front of the box to fit, with a little room.
    let size = (high - low).max(Vec3::splat(1e-3));
    let tall = size.y.max(size.x / aspect.max(0.1)) * 1.15;
    let distance = tall * 0.5 / (FOV_DEGREES * 0.5).to_radians().tan() + size.z * 0.5;
    let eye = (low + high) * 0.5 + Vec3::Z * distance;
    let pose = TransformCameraPose {
        eye: eye.to_array(),
        forward: Vec3::NEG_Z.to_array(),
        up: Vec3::Y.to_array(),
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: FOV_DEGREES,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: distance * 0.02,
            far: Some(distance * 20.0),
        }),
    };
    Ok((frame, pose))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_seen_from_the_front_and_its_weights_reach_the_draw() {
        let objects: Vec<ObjectNode> = serde_json::from_str(
            r#"[{"id":"box","name":"box","enabled":true,"parent":null,
            "transform":{"translation":[5,1,0],"rotation":[0,0,0],"scale":[2,2,2]},
            "components":[
              {"id":"box-mesh","enabled":true,"type":"mesh_renderer","geometry":{"type":"cube"},
               "tint":[1,1,1,1],"shapes":{"Smile":0.5}},
              {"id":"box-light","enabled":true,"type":"light","color":[1,1,1],"intensity":1,
               "kind":{"type":"directional"}}]}]"#,
        )
        .unwrap();
        let (frame, pose) =
            model_preview(objects, Default::default(), &Default::default(), 4.0 / 3.0).unwrap();
        assert_eq!(frame.scene().objects.len(), 1);
        let rows = frame.hierarchy().unwrap().shape_rows();
        assert_eq!(rows.row(0).unwrap().get("Smile"), 0.5);
        // In front of the box, level with it and looking at it.
        assert!((pose.eye[0] - 5.0).abs() < 1e-3 && (pose.eye[1] - 1.0).abs() < 1e-3);
        assert!(pose.eye[2] > 2.0, "{pose:?}");
        assert!(pose.forward[2] < -0.999, "{pose:?}");

        let nothing = model_preview(Vec::new(), Default::default(), &Default::default(), 1.0);
        assert!(nothing.is_err());
    }
}
