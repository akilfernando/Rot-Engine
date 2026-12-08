//! The material editor's preview: one material on a sphere, cube or plane
//! under a fixed sun and sky, seen from a fixed camera. The editor draws
//! it in its own view slot; nothing here is kept between frames.
use glam::Vec3;
use rot_scene::component_scene::{
    CameraClip, ComponentScene, TransformCameraPose, TransformProjection, FORMAT_VERSION,
};
use rot_scene::{ComponentDrawPlan, OpaqueMaterial, SceneDrawFrame, SceneError};

/// The shape a material is previewed on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PreviewShape {
    #[default]
    Sphere,
    Cube,
    Plane,
}

impl PreviewShape {
    pub const ALL: [Self; 3] = [Self::Sphere, Self::Cube, Self::Plane];
}

/// The material's ID in the preview scene.
pub const PREVIEW_MATERIAL: &str = "preview";
const FOV_DEGREES: f32 = 36.0;

/// The preview scene for `material` on `shape`, and the camera to draw it
/// from.
pub fn material_preview(
    material: &OpaqueMaterial,
    shape: PreviewShape,
) -> Result<(SceneDrawFrame, TransformCameraPose), SceneError> {
    // Sizes keep each shape about two units across in front of the camera.
    let (geometry, rotation, scale) = match shape {
        PreviewShape::Sphere => (
            r#"{"type":"primitive","shape":"sphere"}"#,
            [0.0; 3],
            [2.0; 3],
        ),
        PreviewShape::Cube => (r#"{"type":"cube"}"#, [0.45, 0.6, 0.0], [1.2; 3]),
        PreviewShape::Plane => (
            r#"{"type":"primitive","shape":"plane"}"#,
            [1.15, 0.0, 0.0],
            [0.2; 3],
        ),
    };
    let file = format!(
        r#"{{"format":"rot-scene","format_version":{FORMAT_VERSION},"scene":{{
        "id":"material-preview","objects":[
        {{"id":"sun","name":"sun","enabled":true,"parent":null,
        "transform":{{"translation":[0,0,0],"rotation":[-0.75,0.55,0],"scale":[1,1,1]}},
        "components":[{{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
        "intensity":1.6,"kind":{{"type":"directional"}}}}]}},
        {{"id":"shape","name":"shape","enabled":true,"parent":null,
        "transform":{{"translation":[0,0,0],"rotation":{rotation:?},"scale":{scale:?}}},
        "components":[{{"id":"shape-mesh","enabled":true,"type":"mesh_renderer",
        "geometry":{geometry},"tint":[1,1,1,1],"material":"{PREVIEW_MATERIAL}"}}]}}],
        "materials":{{"{PREVIEW_MATERIAL}":{{"tint":[1,1,1],"filter":"linear","address":"repeat"}}}},
        "background":[0.09,0.09,0.1],
        "display":{{"type":"surface_hdr","exposure_stops":0.0}},
        "sky":{{"zenith":[0.32,0.36,0.42],"horizon":[0.3,0.3,0.32],
        "ground":[0.12,0.11,0.1],"intensity":0.6}}}}}}"#
    );
    let mut scene = ComponentScene::read_json(file.as_bytes())?;
    scene
        .materials
        .insert(PREVIEW_MATERIAL.into(), material.clone());
    scene.validate()?;
    let frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default())?;
    let pose = TransformCameraPose {
        eye: [0.0, 0.0, 3.8],
        forward: Vec3::NEG_Z.to_array(),
        up: Vec3::Y.to_array(),
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: FOV_DEGREES,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(20.0),
        }),
    };
    Ok((frame, pose))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_shape_draws_the_material_once() {
        let material = OpaqueMaterial {
            tint: [0.2, 0.4, 0.8],
            response: rot_scene::MaterialResponse::dielectric(),
            ..Default::default()
        };
        for shape in PreviewShape::ALL {
            let (frame, _) = material_preview(&material, shape).unwrap();
            let scene = frame.scene();
            assert_eq!(scene.objects.len(), 1, "{shape:?}");
            assert_eq!(scene.objects[0].material.as_deref(), Some(PREVIEW_MATERIAL));
            assert_eq!(scene.materials[PREVIEW_MATERIAL], material);
        }
    }
}
