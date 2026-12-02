//! Authored perspective follow rig and its renderer-independent nominal arm.
use crate::component_scene::{CameraClip, TransformCameraPose, TransformProjection};
use crate::{validate_id, SceneError};
use glam::{DMat4, DQuat, DVec3};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThirdPersonFollowView {
    #[serde(rename = "type")]
    kind: Kind,
    pub target: String,
    pub pivot_height: f32,
    pub arm_distance: f32,
    pub elevation_degrees: f32,
    pub vertical_fov_degrees: f32,
    pub probe_radius: f32,
    pub recovery_speed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    ThirdPersonFollow,
}

impl ThirdPersonFollowView {
    pub const PIVOT_HEIGHT: RangeInclusive<f32> = -1000.0..=1000.0;
    pub const ARM_DISTANCE: RangeInclusive<f32> = 0.1..=1000.0;
    pub const ELEVATION_DEGREES: RangeInclusive<f32> = -89.0..=89.0;
    pub const VERTICAL_FOV_DEGREES: RangeInclusive<f32> = 10.0..=120.0;
    pub const PROBE_RADIUS: RangeInclusive<f32> = 0.001..=1000.0;
    pub const RECOVERY_SPEED: RangeInclusive<f32> = 0.01..=1000.0;

    pub fn new(target: String) -> Self {
        Self {
            kind: Kind::ThirdPersonFollow,
            target,
            pivot_height: 1.25,
            arm_distance: 4.5,
            elevation_degrees: 12.0,
            vertical_fov_degrees: 55.0,
            probe_radius: 0.25,
            recovery_speed: 3.0,
        }
    }

    pub fn validate_settings(&self) -> Result<(), SceneError> {
        validate_id(&self.target)?;
        if !Self::PIVOT_HEIGHT.contains(&self.pivot_height)
            || !Self::ARM_DISTANCE.contains(&self.arm_distance)
            || !Self::ELEVATION_DEGREES.contains(&self.elevation_degrees)
            || !Self::VERTICAL_FOV_DEGREES.contains(&self.vertical_fov_degrees)
            || !Self::PROBE_RADIUS.contains(&self.probe_radius)
            || !Self::RECOVERY_SPEED.contains(&self.recovery_speed)
        {
            return Err(SceneError::Invalid(
                "Third Person Follow requires a pivot height within ±1000, arm 0.1..1000, elevation within ±89°, FOV 10..120°, probe radius 0.001..1000 and recovery speed 0.01..1000."
                    .into(),
            ));
        }
        Ok(())
    }

    /// Use a scale-independent world rotation and the full affine translation.
    pub fn resolve_arm(&self, world: DMat4, rotation: DQuat) -> Result<ChaseArm, SceneError> {
        let pivot = world.w_axis.truncate() + DVec3::Y * f64::from(self.pivot_height);
        if !pivot.as_vec3().is_finite() || !rotation.is_finite() {
            return Err(SceneError::Invalid(
                "Third Person Follow target exceeds camera position or orientation precision."
                    .into(),
            ));
        }
        let flatten = |vector: DVec3| DVec3::new(vector.x, 0.0, vector.z);
        let back = flatten(rotation * DVec3::Z);
        let heading = if back.length_squared() > 1e-12 {
            back.normalize()
        } else {
            // When the target points vertically, its local right axis still
            // supplies a horizontal heading with a deterministic sign.
            flatten(rotation * DVec3::X).normalize().cross(DVec3::Y)
        };
        let (rise, run) = f64::from(self.elevation_degrees).to_radians().sin_cos();
        let direction = heading * run + DVec3::Y * rise;
        let right = DVec3::Y.cross(heading);
        let up = direction.cross(right);
        debug_assert!((up.length_squared() - 1.0).abs() < 1e-10);
        Ok(ChaseArm {
            pivot,
            direction,
            up,
            distance: f64::from(self.arm_distance),
            vertical_fov_degrees: self.vertical_fov_degrees,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ChaseArm {
    pub pivot: DVec3,
    pub direction: DVec3,
    pub distance: f64,
    up: DVec3,
    vertical_fov_degrees: f32,
}

impl ChaseArm {
    /// A zero-distance view keeps the nominal orientation and a positive near plane.
    pub fn pose(self, distance: f64, fov: Option<f32>) -> Result<TransformCameraPose, SceneError> {
        let eye = (self.pivot + self.direction * distance).as_vec3();
        let vertical_fov_degrees = fov.unwrap_or(self.vertical_fov_degrees);
        if !eye.is_finite()
            || !(0.0..=self.distance).contains(&distance)
            || !(10.0..=120.0).contains(&vertical_fov_degrees)
        {
            return Err(SceneError::Invalid(
                "Invalid Third Person Follow camera position, arm or FOV.".into(),
            ));
        }
        Ok(TransformCameraPose {
            eye: eye.to_array(),
            forward: (-self.direction).as_vec3().to_array(),
            up: self.up.as_vec3().to_array(),
            projection: TransformProjection::Perspective {
                vertical_fov_degrees,
            },
            aspect_ratio: None,
            clip: Some(CameraClip {
                near: (distance as f32 * 0.2).clamp(0.005, 0.05),
                far: None,
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{
        CameraView, Component, ComponentInstance, ComponentScene, ComponentSession, ObjectNode,
        PrefabSource,
    };
    use crate::{Scene, Session, Transform};

    fn node(id: &str, parent: Option<&str>, transform: Transform) -> ObjectNode {
        ObjectNode {
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: parent.map(str::to_owned),
            transform,
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            components: Vec::new(),
        }
    }

    fn rig_scene() -> ComponentScene {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("rig")).unwrap()).unwrap();
        scene.objects.push(node(
            "root",
            None,
            Transform {
                scale: [2.0, 3.0, 5.0],
                rotation: [0.0, std::f32::consts::FRAC_PI_2, 0.0],
                ..Default::default()
            },
        ));
        let mut cart = node(
            "cart",
            Some("root"),
            Transform {
                translation: [0.0, 0.0, 1.0],
                ..Default::default()
            },
        );
        let mut view = ThirdPersonFollowView::new("cart".into());
        view.elevation_degrees = 0.0;
        cart.components.push(ComponentInstance {
            id: "chase".into(),
            enabled: true,
            kind: Component::Camera {
                view: CameraView::ThirdPersonFollow(view),
                priority: 0,
                output: None,
            },
        });
        scene.objects.push(cart);
        scene.gameplay_camera = Some("chase".into());
        scene
    }

    #[test]
    fn chase_camera_nominal_uses_affine_translation_and_scale_free_heading() {
        let mut scene = rig_scene();
        let nominal = |scene: &ComponentScene| {
            let hierarchy = scene.validate().unwrap();
            let world = scene.world_matrices_in(&hierarchy).unwrap();
            let camera = scene.camera_selection(&hierarchy).unwrap();
            scene
                .camera_view_pose(camera.owner, &hierarchy, &world, camera.view)
                .unwrap()
        };
        let expected_eye = glam::Vec3::new(9.5, 1.25, 0.0);
        for rise in [0.0, std::f32::consts::FRAC_PI_2] {
            scene.objects[1].transform.rotation[0] = rise;
            let pose = nominal(&scene);
            let eye = glam::Vec3::from_array(pose.eye);
            let forward = glam::Vec3::from_array(pose.forward);
            let up = glam::Vec3::from_array(pose.up);
            assert!(eye.abs_diff_eq(expected_eye, 1e-5), "{pose:?}");
            assert!(forward.abs_diff_eq(-glam::Vec3::X, 1e-5), "{pose:?}");
            assert!(up.abs_diff_eq(glam::Vec3::Y, 1e-5) && forward.dot(up).abs() < 1e-6);
        }
        let mut json = Vec::new();
        scene.write_json(&mut json).unwrap();
        let reopened = ComponentScene::read_json(json.as_slice()).unwrap();
        assert_eq!(
            reopened.designated_camera().unwrap().2,
            scene.designated_camera().unwrap().2
        );
        let view = scene.designated_camera().unwrap().2;
        let mut malformed = serde_json::to_value(view).unwrap();
        malformed["target"] = serde_json::json!("../missing");
        assert!(serde_json::from_value::<CameraView>(malformed)
            .unwrap()
            .validate_settings()
            .is_err());
    }

    #[test]
    fn chase_camera_reference_survives_duplication_and_prefab_placement() {
        let scene = rig_scene();
        let prefab = PrefabSource::from_selection(&scene, "root").unwrap();
        let mut session = ComponentSession::new(scene).unwrap();
        let duplicated = session.duplicate_selection(0, &["root"]).unwrap();
        let copy = &duplicated.object_ids["cart"];
        let cart = session
            .scene()
            .objects
            .iter()
            .find(|object| &object.id == copy)
            .unwrap();
        assert!(matches!(&cart.components[0].kind,
            Component::Camera { view, .. } if view.followed_target() == Some(copy.as_str())));
        session
            .place_prefab(
                1,
                "rig-prefab".into(),
                "ab".repeat(32),
                &prefab,
                "placed",
                Transform::default(),
                None,
            )
            .unwrap();
        let instance = &session.scene().prefabs["placed"];
        let placed_cart = &instance.parts["cart"].object;
        let cart = session
            .scene()
            .objects
            .iter()
            .find(|object| &object.id == placed_cart)
            .unwrap();
        assert!(matches!(&cart.components[0].kind,
            Component::Camera { view, .. } if view.followed_target() == Some(placed_cart.as_str())));
    }
}
