//! Authored perspective follow rig and its renderer-independent nominal arm.
use crate::component_scene::{CameraClip, TransformCameraPose, TransformProjection};
use crate::input::{ActionKind, ActionMap};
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
    /// Axis action that turns the view around the target. None leaves the
    /// view behind the target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_yaw_action: Option<String>,
    /// Axis action that raises or lowers the view within the pitch limits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_pitch_action: Option<String>,
    /// Degrees per second at an axis value of 1.
    #[serde(default = "look_speed", skip_serializing_if = "is_look_speed")]
    pub look_speed_degrees: f32,
    #[serde(default = "pitch_min", skip_serializing_if = "is_pitch_min")]
    pub pitch_min_degrees: f32,
    #[serde(default = "pitch_max", skip_serializing_if = "is_pitch_max")]
    pub pitch_max_degrees: f32,
    /// Seconds without look input before the view returns behind the target.
    /// Zero keeps the view where the player left it.
    #[serde(default = "recentre_delay", skip_serializing_if = "is_recentre_delay")]
    pub recentre_delay: f32,
    #[serde(default = "recentre_speed", skip_serializing_if = "is_recentre_speed")]
    pub recentre_speed_degrees: f32,
    /// Keep the camera's position inside an object's box in Play. Boxed,
    /// as most cameras have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confine: Option<Box<crate::camera_confine::CameraConfine>>,
}

const fn look_speed() -> f32 {
    120.0
}
const fn pitch_min() -> f32 {
    -10.0
}
const fn pitch_max() -> f32 {
    60.0
}
const fn recentre_delay() -> f32 {
    2.0
}
const fn recentre_speed() -> f32 {
    90.0
}
fn is_look_speed(value: &f32) -> bool {
    *value == look_speed()
}
fn is_pitch_min(value: &f32) -> bool {
    *value == pitch_min()
}
fn is_pitch_max(value: &f32) -> bool {
    *value == pitch_max()
}
fn is_recentre_delay(value: &f32) -> bool {
    *value == recentre_delay()
}
fn is_recentre_speed(value: &f32) -> bool {
    *value == recentre_speed()
}

/// Player look state of one follow camera during Play: a yaw from the
/// target's heading and a pitch offset from the authored elevation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChaseLook {
    pub yaw_degrees: f64,
    pub pitch_offset_degrees: f64,
    /// Seconds since the last look input, held at the recentre delay.
    pub idle_seconds: f64,
}

/// Wrap an angle in degrees to (-180, 180].
fn wrap_degrees(degrees: f64) -> f64 {
    let wrapped = (degrees + 180.0).rem_euclid(360.0) - 180.0;
    if wrapped == -180.0 {
        180.0
    } else {
        wrapped
    }
}

fn approach(value: f64, goal: f64, step: f64) -> f64 {
    if (goal - value).abs() <= step {
        goal
    } else {
        value + step.copysign(goal - value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    ThirdPersonFollow,
}

/// A named starting point for the clear arm of a follow camera. Trying one
/// changes only `arm_distance`; any value in
/// [`ThirdPersonFollowView::ARM_DISTANCE`] stays available.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FramingExample {
    pub id: &'static str,
    pub name: &'static str,
    /// World units from the pivot when the view is clear.
    pub arm_distance: f32,
    pub summary: &'static str,
    pub trade_off: &'static str,
}

/// The tick a unit of mouse look is measured against: the default 60 ticks
/// a second, so scenes made at that rate keep their feel at any other.
pub const MOUSE_LOOK_TICK: f64 = 1.0 / 60.0;

/// One look axis for a tick: `rate` from keys or a stick, from -1 to 1 of
/// Look Speed per second, and `moved`, the mouse's movement times its
/// Sensitivity, a distance delivered once.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LookAxis {
    pub rate: f64,
    pub moved: f64,
}

impl LookAxis {
    pub fn rate(rate: f64) -> Self {
        Self { rate, moved: 0.0 }
    }

    /// Degrees this axis turns in a tick of `dt` at `speed` degrees a second.
    fn turn(self, speed: f64, dt: f64) -> f64 {
        let finite = |value: f64| if value.is_finite() { value } else { 0.0 };
        finite(finite(self.rate) * (speed * dt) + finite(self.moved) * (speed * MOUSE_LOOK_TICK))
    }
}

impl ThirdPersonFollowView {
    /// Framings to try on the Cart Course, whose sample authors a 4.5-unit
    /// arm. These are proposed experiments, not validated presets.
    pub const FRAMING_EXAMPLES: [FramingExample; 2] = [
        FramingExample {
            id: "closer",
            name: "Closer framing",
            arm_distance: 3.0,
            summary: "A starting point for seeing more of the subject.",
            trade_off: "The subject fills more of the frame; less of the route ahead shows.",
        },
        FramingExample {
            id: "wider",
            name: "Wider framing",
            arm_distance: 6.0,
            summary: "A starting point for seeing more of the surroundings.",
            trade_off: "More of the route shows; walls pull the camera in more often.",
        },
    ];
}

impl ThirdPersonFollowView {
    pub const PIVOT_HEIGHT: RangeInclusive<f32> = -1000.0..=1000.0;
    pub const ARM_DISTANCE: RangeInclusive<f32> = 0.1..=1000.0;
    pub const ELEVATION_DEGREES: RangeInclusive<f32> = -89.0..=89.0;
    pub const VERTICAL_FOV_DEGREES: RangeInclusive<f32> = 10.0..=120.0;
    pub const PROBE_RADIUS: RangeInclusive<f32> = 0.001..=1000.0;
    pub const RECOVERY_SPEED: RangeInclusive<f32> = 0.01..=1000.0;
    pub const LOOK_SPEED_DEGREES: RangeInclusive<f32> = 1.0..=720.0;
    pub const PITCH_LIMIT_DEGREES: RangeInclusive<f32> = -89.0..=89.0;
    pub const RECENTRE_DELAY: RangeInclusive<f32> = 0.0..=60.0;
    pub const RECENTRE_SPEED_DEGREES: RangeInclusive<f32> = 1.0..=720.0;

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
            look_yaw_action: None,
            look_pitch_action: None,
            look_speed_degrees: look_speed(),
            pitch_min_degrees: pitch_min(),
            pitch_max_degrees: pitch_max(),
            recentre_delay: recentre_delay(),
            recentre_speed_degrees: recentre_speed(),
            confine: None,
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
        for action in [&self.look_yaw_action, &self.look_pitch_action]
            .into_iter()
            .flatten()
        {
            validate_id(action)?;
        }
        if !Self::LOOK_SPEED_DEGREES.contains(&self.look_speed_degrees)
            || !Self::PITCH_LIMIT_DEGREES.contains(&self.pitch_min_degrees)
            || !Self::PITCH_LIMIT_DEGREES.contains(&self.pitch_max_degrees)
            || self.pitch_min_degrees > self.pitch_max_degrees
            || !Self::RECENTRE_DELAY.contains(&self.recentre_delay)
            || !Self::RECENTRE_SPEED_DEGREES.contains(&self.recentre_speed_degrees)
        {
            return Err(SceneError::Invalid(
                "Third Person Follow Player Look requires a look speed of 1..720°/s, pitch limits within ±89° with the minimum at most the maximum, a recentre delay of 0..60 s and a recentre speed of 1..720°/s."
                    .into(),
            ));
        }
        Ok(())
    }

    /// Each named look action must be an Axis action of the project.
    pub fn validate_look_actions(
        &self,
        actions: &ActionMap,
        camera: &str,
    ) -> Result<(), SceneError> {
        for action in [&self.look_yaw_action, &self.look_pitch_action]
            .into_iter()
            .flatten()
        {
            if !actions
                .get(action)
                .is_some_and(|definition| matches!(definition.kind, ActionKind::Axis1d { .. }))
            {
                return Err(SceneError::Invalid(format!(
                    "Camera {camera} needs Axis action {action:?} for Player Look. Choose an existing Axis action or None."
                )));
            }
        }
        Ok(())
    }

    pub fn has_look_actions(&self) -> bool {
        self.look_yaw_action.is_some() || self.look_pitch_action.is_some()
    }

    /// Degrees above horizontal for this look state.
    pub fn look_pitch(&self, look: ChaseLook) -> f64 {
        f64::from(self.elevation_degrees) + look.pitch_offset_degrees
    }

    /// Aim the view from a script. Pitch is held within the limits and the
    /// recentre delay starts again.
    pub fn aim_look(&self, look: ChaseLook, yaw: Option<f64>, pitch: Option<f64>) -> ChaseLook {
        let mut next = look;
        if let Some(yaw) = yaw.filter(|yaw| yaw.is_finite()) {
            next.yaw_degrees = wrap_degrees(yaw);
        }
        if let Some(pitch) = pitch.filter(|pitch| pitch.is_finite()) {
            next.pitch_offset_degrees = pitch.clamp(
                f64::from(self.pitch_min_degrees),
                f64::from(self.pitch_max_degrees),
            ) - f64::from(self.elevation_degrees);
        }
        next.idle_seconds = 0.0;
        next
    }

    /// Advance the look by one tick of `dt` seconds from keys or a stick.
    /// An axis value of 1 turns `look_speed_degrees` per second.
    pub fn advance_look(
        &self,
        look: ChaseLook,
        yaw_axis: f64,
        pitch_axis: f64,
        dt: f64,
    ) -> ChaseLook {
        self.advance_look_moved(
            look,
            LookAxis::rate(yaw_axis),
            LookAxis::rate(pitch_axis),
            dt,
        )
    }

    /// Advance the look by one tick of `dt` seconds. A rate of 1 turns
    /// `look_speed_degrees` per second. Mouse movement is a distance, not a
    /// rate: each unit turns `look_speed_degrees × MOUSE_LOOK_TICK`, as it
    /// did at the default 60 ticks a second, whatever the tick rate.
    pub fn advance_look_moved(
        &self,
        look: ChaseLook,
        yaw: LookAxis,
        pitch: LookAxis,
        dt: f64,
    ) -> ChaseLook {
        if !self.has_look_actions() || dt.is_nan() || dt <= 0.0 {
            return look;
        }
        let speed = f64::from(self.look_speed_degrees);
        let (yaw_turn, pitch_turn) = (yaw.turn(speed, dt), pitch.turn(speed, dt));
        let mut next = look;
        if yaw_turn != 0.0 || pitch_turn != 0.0 {
            next.yaw_degrees = wrap_degrees(look.yaw_degrees + yaw_turn);
            if pitch_turn != 0.0 {
                let pitch = (self.look_pitch(look) + pitch_turn).clamp(
                    f64::from(self.pitch_min_degrees),
                    f64::from(self.pitch_max_degrees),
                );
                next.pitch_offset_degrees = pitch - f64::from(self.elevation_degrees);
            }
            next.idle_seconds = 0.0;
            return next;
        }
        let delay = f64::from(self.recentre_delay);
        if delay <= 0.0 {
            return next;
        }
        let idle = look.idle_seconds + dt;
        // Tolerate rounding in the summed ticks so the delay ends on its tick.
        if idle + 1e-9 < delay {
            next.idle_seconds = idle;
            return next;
        }
        // Holding the idle time at the delay keeps a settled view unchanged.
        next.idle_seconds = delay;
        let step = f64::from(self.recentre_speed_degrees) * dt;
        next.yaw_degrees = approach(look.yaw_degrees, 0.0, step);
        next.pitch_offset_degrees = approach(look.pitch_offset_degrees, 0.0, step);
        next
    }

    /// Use a scale-independent world rotation and the full affine translation.
    pub fn resolve_arm(&self, world: DMat4, rotation: DQuat) -> Result<ChaseArm, SceneError> {
        self.resolve_arm_looking(world, rotation, ChaseLook::default())
    }

    /// The arm turned by the player's look: the heading rotated by the yaw
    /// (positive turns the view right) at the look pitch.
    pub fn resolve_arm_looking(
        &self,
        world: DMat4,
        rotation: DQuat,
        look: ChaseLook,
    ) -> Result<ChaseArm, SceneError> {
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
        let heading = if look.yaw_degrees == 0.0 {
            heading
        } else {
            (DQuat::from_rotation_y(-look.yaw_degrees.to_radians()) * heading).normalize()
        };
        let pitch = self.look_pitch(look).clamp(-89.0, 89.0);
        let (rise, run) = pitch.to_radians().sin_cos();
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
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        });
        scene.objects.push(cart);
        scene.gameplay_camera = Some("chase".into());
        scene
    }

    #[test]
    fn framing_examples_change_only_the_arm_and_keep_the_default() {
        let base = ThirdPersonFollowView::new("cart".into());
        assert_eq!(base.arm_distance, 4.5, "new cameras keep the sample arm");
        let mut ids = Vec::new();
        for example in ThirdPersonFollowView::FRAMING_EXAMPLES {
            assert!(ThirdPersonFollowView::ARM_DISTANCE.contains(&example.arm_distance));
            assert_ne!(example.arm_distance, base.arm_distance);
            for line in [example.name, example.summary, example.trade_off] {
                assert!(!line.is_empty() && line.chars().count() <= 80, "{line}");
            }
            let mut tried = base.clone();
            tried.arm_distance = example.arm_distance;
            tried.validate_settings().unwrap();
            tried.arm_distance = base.arm_distance;
            assert_eq!(tried, base);
            ids.push(example.id);
        }
        assert_eq!(ids, ["closer", "wider"]);
        assert_eq!(
            ThirdPersonFollowView::FRAMING_EXAMPLES.map(|example| example.arm_distance),
            [3.0, 6.0]
        );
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

    #[test]
    fn player_look_fields_are_omitted_at_defaults_and_round_trip() {
        let old = serde_json::json!({"type":"third_person_follow","target":"cart",
            "pivot_height":1.25,"arm_distance":4.5,"elevation_degrees":12.0,
            "vertical_fov_degrees":55.0,"probe_radius":0.25,"recovery_speed":3.0});
        let view: ThirdPersonFollowView = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(view, ThirdPersonFollowView::new("cart".into()));
        assert_eq!(serde_json::to_value(&view).unwrap(), old);
        let mut scene = rig_scene();
        let mut first = Vec::new();
        scene.write_json(&mut first).unwrap();
        let mut second = Vec::new();
        ComponentScene::read_json(first.as_slice())
            .unwrap()
            .write_json(&mut second)
            .unwrap();
        assert_eq!(first, second);
        assert!(!String::from_utf8(first).unwrap().contains("look"));

        let Component::Camera {
            view: CameraView::ThirdPersonFollow(view),
            ..
        } = &mut scene.objects[1].components[0].kind
        else {
            unreachable!("camera")
        };
        view.look_yaw_action = Some("look_x".into());
        view.look_pitch_action = Some("look_y".into());
        view.look_speed_degrees = 200.0;
        view.pitch_min_degrees = -30.0;
        view.pitch_max_degrees = 70.0;
        view.recentre_delay = 0.0;
        view.recentre_speed_degrees = 45.0;
        let edited = view.clone();
        let mut json = Vec::new();
        scene.write_json(&mut json).unwrap();
        let reopened = ComponentScene::read_json(json.as_slice()).unwrap();
        assert_eq!(
            reopened.designated_camera().unwrap().2,
            &CameraView::ThirdPersonFollow(edited.clone())
        );

        for invalid in [
            |view: &mut ThirdPersonFollowView| view.look_speed_degrees = 0.5,
            |view: &mut ThirdPersonFollowView| view.pitch_min_degrees = -90.0,
            |view: &mut ThirdPersonFollowView| view.pitch_max_degrees = -40.0,
            |view: &mut ThirdPersonFollowView| view.recentre_delay = 61.0,
            |view: &mut ThirdPersonFollowView| view.recentre_speed_degrees = 721.0,
            |view: &mut ThirdPersonFollowView| view.look_yaw_action = Some("../x".into()),
        ] {
            let mut view = edited.clone();
            invalid(&mut view);
            assert!(view.validate_settings().is_err(), "{view:?}");
        }
        edited.validate_settings().unwrap();
    }

    #[test]
    fn player_look_needs_existing_axis_actions() {
        use crate::input::{ActionDefinition, ActionKind};
        let axis = ActionDefinition {
            set: None,
            interaction: None,
            processors: Default::default(),
            label: None,
            kind: ActionKind::Axis1d {
                negative: Vec::new(),
                positive: Vec::new(),
                mouse: None,
                gamepad: None,
                sensitivity: 1.0,
            },
        };
        let button = ActionDefinition {
            set: None,
            interaction: None,
            processors: Default::default(),
            label: None,
            kind: ActionKind::Button {
                keys: Vec::new(),
                mouse_buttons: Vec::new(),
                gamepad_buttons: Vec::new(),
            },
        };
        let actions = std::collections::BTreeMap::from([
            ("look_x".to_owned(), axis),
            ("jump".to_owned(), button),
        ]);
        let mut view = ThirdPersonFollowView::new("cart".into());
        view.validate_look_actions(&actions, "chase").unwrap();
        view.look_yaw_action = Some("look_x".into());
        view.validate_look_actions(&actions, "chase").unwrap();
        for missing in ["jump", "look_y"] {
            view.look_pitch_action = Some(missing.into());
            let error = view
                .validate_look_actions(&actions, "chase")
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(missing) && error.contains("chase"),
                "{error}"
            );
        }
    }

    #[test]
    fn player_look_turns_clamps_and_recentres() {
        let dt = 1.0 / 60.0;
        let mut view = ThirdPersonFollowView::new("cart".into());
        let rest = ChaseLook::default();
        // Without look actions the view keeps its authored angle.
        assert_eq!(view.advance_look(rest, 1.0, 1.0, dt), rest);
        view.look_yaw_action = Some("look_x".into());
        view.look_pitch_action = Some("look_y".into());
        let mut look = rest;
        for _ in 0..30 {
            look = view.advance_look(look, 1.0, 0.0, dt);
        }
        assert!((look.yaw_degrees - 60.0).abs() < 1e-9, "{look:?}");
        for _ in 0..120 {
            look = view.advance_look(look, 0.0, 1.0, dt);
        }
        assert_eq!(view.look_pitch(look), 60.0);
        for _ in 0..240 {
            look = view.advance_look(look, 0.0, -1.0, dt);
        }
        assert_eq!(view.look_pitch(look), -10.0);
        // Idle for just under the delay: nothing moves.
        let held = look;
        for _ in 0..119 {
            look = view.advance_look(look, 0.0, 0.0, dt);
        }
        assert_eq!(
            (look.yaw_degrees, look.pitch_offset_degrees),
            (held.yaw_degrees, held.pitch_offset_degrees)
        );
        look = view.advance_look(look, 0.0, 0.0, dt);
        assert!((look.yaw_degrees - (60.0 - 1.5)).abs() < 1e-9, "{look:?}");
        // New input stops the recentre and restarts the delay.
        look = view.advance_look(look, 0.5, 0.0, dt);
        assert_eq!(look.idle_seconds, 0.0);
        let turned = look.yaw_degrees;
        look = view.advance_look(look, 0.0, 0.0, dt);
        assert_eq!(look.yaw_degrees, turned);
        for _ in 0..600 {
            look = view.advance_look(look, 0.0, 0.0, dt);
        }
        assert_eq!((look.yaw_degrees, look.pitch_offset_degrees), (0.0, 0.0));
        assert_eq!(look.idle_seconds, 2.0);
        view.recentre_delay = 0.0;
        let kept = view.advance_look(view.aim_look(rest, Some(190.0), Some(80.0)), 0.0, 0.0, dt);
        assert_eq!(kept.yaw_degrees, -170.0);
        assert_eq!(view.look_pitch(kept), 60.0);
        for _ in 0..600 {
            assert_eq!(view.advance_look(kept, 0.0, 0.0, dt), kept);
        }
    }

    #[test]
    fn player_look_yaw_turns_the_view_right_and_pitch_raises_the_arm() {
        let view = ThirdPersonFollowView::new("cart".into());
        let look = ChaseLook {
            yaw_degrees: 90.0,
            pitch_offset_degrees: -12.0,
            idle_seconds: 0.0,
        };
        let arm = view
            .resolve_arm_looking(DMat4::IDENTITY, DQuat::IDENTITY, look)
            .unwrap();
        let pose = arm.pose(arm.distance, None).unwrap();
        let forward = glam::Vec3::from_array(pose.forward);
        assert!(forward.abs_diff_eq(glam::Vec3::X, 1e-6), "{forward:?}");
        let up = view
            .resolve_arm_looking(
                DMat4::IDENTITY,
                DQuat::IDENTITY,
                ChaseLook {
                    pitch_offset_degrees: 30.0,
                    ..ChaseLook::default()
                },
            )
            .unwrap();
        assert!((up.direction.y - 42f64.to_radians().sin()).abs() < 1e-9);
    }
}
