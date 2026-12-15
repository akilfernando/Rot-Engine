//! Root motion: the ground travel a clip's root bone carries, taken out of the
//! bone and handed to the object that carries the character.
//!
//! Travel on the ground plane always counts: the root's X and Z in its
//! parent's space and its turn about that parent's Y axis. Its height counts
//! too when Root Motion's Include Height is on. The root's other rotation
//! stays on the bone.
use crate::{Clip, ClipProperty, SceneError, Transform};
use glam::{DQuat, EulerRot};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

/// Authored Root Motion of an Animator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootMotion {
    /// Binding key of the root bone, such as `Runner/Hips`.
    pub node: String,
    /// Object the travel moves: the Animator's own object when omitted, or
    /// one of its parents (the one with the Character Controller).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Include Height: the root's rise and fall move the target too, and
    /// the bone holds its starting height.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_height: bool,
}

impl RootMotion {
    pub(crate) fn validate(
        &self,
        component_id: &str,
        binding: &crate::AnimationBinding,
    ) -> Result<(), SceneError> {
        if !binding.targets.contains_key(&self.node) {
            return Err(SceneError::Invalid(format!(
                "Animator {component_id} Root Motion node {:?} is not a bone of its model; choose one of the bound nodes",
                self.node
            )));
        }
        if let Some(target) = &self.target {
            crate::validate_id(target)?;
        }
        Ok(())
    }
}

/// A move on the ground plane: turn by `yaw` radians about Y, then travel by
/// `x` and `z`. Composes like a rigid transform.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Planar {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
}

/// Turn a ground-plane vector by `yaw` about Y, as `DQuat::from_rotation_y` does.
pub fn turn(yaw: f64, x: f64, z: f64) -> (f64, f64) {
    let (sin, cos) = yaw.sin_cos();
    (cos * x + sin * z, -sin * x + cos * z)
}

/// The turn about Y in a rotation, with its tilt removed.
pub fn yaw_of(rotation: DQuat) -> f64 {
    if rotation.y == 0.0 && rotation.w == 0.0 {
        return 0.0;
    }
    2.0 * rotation.y.atan2(rotation.w)
}

fn wrap(angle: f64) -> f64 {
    let wrapped = (angle + PI).rem_euclid(TAU) - PI;
    if wrapped <= -PI {
        wrapped + TAU
    } else {
        wrapped
    }
}

impl Planar {
    pub const IDENTITY: Self = Self {
        x: 0.0,
        z: 0.0,
        yaw: 0.0,
    };

    /// This move followed by `next`, which is expressed in the frame this one ends in.
    pub fn then(self, next: Self) -> Self {
        let (x, z) = turn(self.yaw, next.x, next.z);
        Self {
            x: self.x + x,
            z: self.z + z,
            yaw: self.yaw + next.yaw,
        }
    }

    pub fn inverse(self) -> Self {
        let (x, z) = turn(-self.yaw, -self.x, -self.z);
        Self {
            x,
            z,
            yaw: -self.yaw,
        }
    }

    /// The move that takes this frame to `other`, in this frame.
    pub fn to(self, other: Self) -> Self {
        self.inverse().then(other)
    }

    /// The yaw brought into -π..π.
    pub fn wrapped(self) -> Self {
        Self {
            yaw: wrap(self.yaw),
            ..self
        }
    }

    /// Add a weighted move, for blending moves by pose weight.
    pub fn add_weighted(&mut self, other: Self, weight: f64) {
        self.x += other.x * weight;
        self.z += other.z * weight;
        self.yaw += other.yaw * weight;
    }

    fn repeated(self, mut times: u64) -> Self {
        let (mut out, mut step) = (Self::IDENTITY, self);
        while times > 0 {
            if times & 1 == 1 {
                out = out.then(step);
            }
            step = step.then(step);
            times >>= 1;
        }
        out
    }

    fn of(transform: &Transform) -> Self {
        Self {
            x: f64::from(transform.translation[0]),
            z: f64::from(transform.translation[2]),
            yaw: yaw_of(rotation_of(transform)),
        }
    }
}

fn rotation_of(transform: &Transform) -> DQuat {
    let [x, y, z] = transform.rotation.map(f64::from);
    DQuat::from_euler(EulerRot::ZYX, z, y, x).normalize()
}

/// The root bone's tracks in one clip, found once when Play starts.
#[derive(Clone, Debug, PartialEq)]
pub struct RootClip {
    translation: Option<usize>,
    rotation: Option<usize>,
    /// The bone's authored values, for a channel the clip does not key.
    authored: Planar,
    /// The bone's authored height, for a clip that does not key translation.
    authored_height: f64,
    start: Planar,
    end: Planar,
    start_height: f64,
    end_height: f64,
    duration: f64,
}

impl RootClip {
    pub fn resolve(clip: &Clip, node: &str, authored: &Transform) -> Self {
        let find = |property| {
            clip.tracks()
                .iter()
                .position(|track| track.node == node && track.property == property)
        };
        let mut root = Self {
            translation: find(ClipProperty::Translation),
            rotation: find(ClipProperty::Rotation),
            authored: Planar::of(authored),
            authored_height: f64::from(authored.translation[1]),
            start: Planar::IDENTITY,
            end: Planar::IDENTITY,
            start_height: 0.0,
            end_height: 0.0,
            duration: f64::from(clip.duration()),
        };
        (root.start, root.start_height) = root.sample(clip, 0.0);
        (root.end, root.end_height) = root.sample(clip, clip.duration());
        root
    }

    /// Whether the clip keys the root's translation, which carries its
    /// travel and height.
    pub fn keys_translation(&self) -> bool {
        self.translation.is_some()
    }

    /// Whether the clip keys the root's rotation, which carries its turn.
    pub fn keys_rotation(&self) -> bool {
        self.rotation.is_some()
    }

    /// Whether the clip keys the root's travel or turn at all.
    pub fn keyed(&self) -> bool {
        self.translation.is_some() || self.rotation.is_some()
    }

    /// The root's ground-plane frame at clip-local `time`.
    pub fn at(&self, clip: &Clip, time: f32) -> Planar {
        self.sample(clip, time).0
    }

    /// The root's ground-plane frame and height at clip-local `time`.
    fn sample(&self, clip: &Clip, time: f32) -> (Planar, f64) {
        let (mut out, mut height) = (self.authored, self.authored_height);
        if let Some(track) = self.translation {
            let value = clip.tracks()[track].sample(time);
            out.x = value[0];
            height = value[1];
            out.z = value[2];
        }
        if let Some(track) = self.rotation {
            out.yaw = yaw_of(DQuat::from_array(clip.tracks()[track].sample(time)).normalize());
        }
        (out, height)
    }

    /// The root's frame on the clip's first frame, where the bone is held.
    pub fn start(&self) -> Planar {
        self.start
    }

    /// The root's height on the clip's first frame, where Include Height
    /// holds the bone.
    pub fn start_height(&self) -> f64 {
        self.start_height
    }

    /// The root's move from normalized time `from` to `to`, in its frame at
    /// `from`. Times are unwrapped: a looping clip that passes its end adds
    /// the rest of that loop, each whole loop, and the start of the next one,
    /// so the travel has no jump at the seam.
    pub fn between(&self, clip: &Clip, from: f64, to: f64, looping: bool) -> Planar {
        self.step(clip, from, to, looping).0
    }

    /// [`Self::between`] with the root's rise over the same span, in its
    /// parent's units: the height at `to` less the height at `from`, with
    /// each whole loop adding its own rise. A loop that ends at its starting
    /// height adds none.
    pub fn step(&self, clip: &Clip, from: f64, to: f64, looping: bool) -> (Planar, f64) {
        if to.partial_cmp(&from) != Some(std::cmp::Ordering::Greater) || self.duration <= 0.0 {
            return (Planar::IDENTITY, 0.0);
        }
        let at = |phase: f64| self.sample(clip, (phase * self.duration) as f32);
        if !looping {
            let ((a, ha), (b, hb)) = (at(from.clamp(0.0, 1.0)), at(to.clamp(0.0, 1.0)));
            return (a.to(b), hb - ha);
        }
        let (first, last) = (from.floor(), to.floor());
        let (from, to) = (from - first, to - last);
        let ((a, ha), (b, hb)) = (at(from), at(to));
        if first == last {
            return (a.to(b), hb - ha);
        }
        let whole = (last - first - 1.0).max(0.0) as u64;
        let ground = a
            .to(self.end)
            .then(self.start.to(self.end).repeated(whole))
            .then(self.start.to(b));
        let rise = (self.end_height - ha)
            + whole as f64 * (self.end_height - self.start_height)
            + (hb - self.start_height);
        (ground, rise)
    }
}

/// Keep a sampled root bone in place on the ground: its X, Z and turn about
/// Y become `rest`; its height and other rotation stay as sampled.
pub fn hold_in_place(transform: &mut Transform, rest: Planar) {
    transform.translation[0] = rest.x as f32;
    transform.translation[2] = rest.z as f32;
    let rotation = rotation_of(transform);
    let turned = DQuat::from_rotation_y(wrap(rest.yaw - yaw_of(rotation))) * rotation;
    let (z, y, x) = turned.normalize().to_euler(EulerRot::ZYX);
    transform.rotation = [x as f32, y as f32, z as f32];
}

/// Keep a sampled root bone at `height` in its parent's space, for Root
/// Motion with Include Height.
pub fn hold_height(transform: &mut Transform, height: f64) {
    transform.translation[1] = height as f32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_PI_2;

    /// A root that walks 2 m along +Z while turning a quarter turn left.
    fn walk_and_turn() -> Clip {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        Clip::decode(format!(
            r#"{{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
            {{"node":"Rig/Hips","property":"translation","interpolation":"linear","times":[0.0,1.0],"values":[[0.0,1.0,0.0],[0.0,1.2,2.0]]}},
            {{"node":"Rig/Hips","property":"rotation","interpolation":"linear","times":[0.0,1.0],"values":[[0.0,0.0,0.0,1.0],[0.0,{s},0.0,{s}]]}}]}}"#
        ).as_bytes())
        .unwrap()
    }

    fn close(a: Planar, b: Planar) -> bool {
        (a.x - b.x).abs() < 1e-6 && (a.z - b.z).abs() < 1e-6 && (wrap(a.yaw - b.yaw)).abs() < 1e-6
    }

    #[test]
    fn moves_compose_invert_and_repeat_like_rigid_transforms() {
        let quarter = Planar {
            x: 0.0,
            z: 2.0,
            yaw: FRAC_PI_2,
        };
        assert!(close(quarter.then(quarter.inverse()), Planar::IDENTITY));
        // Four quarter turns with 2 m legs close a square.
        assert!(close(quarter.repeated(4), Planar::IDENTITY));
        let two = quarter.repeated(2);
        assert!(
            close(
                two,
                Planar {
                    x: 2.0,
                    z: 2.0,
                    yaw: PI
                }
            ),
            "{two:?}"
        );
    }

    #[test]
    fn travel_across_loop_seams_adds_up_without_a_jump() {
        let clip = walk_and_turn();
        let root = RootClip::resolve(&clip, "Rig/Hips", &Transform::default());
        assert!(root.keyed());
        let one_loop = root.between(&clip, 0.0, 1.0, true);
        assert!(close(one_loop, root.start.to(root.end)));
        // Small steps across many seams equal the whole loops they cover.
        let mut walked = Planar::IDENTITY;
        let steps = 3 * 7;
        for step in 0..steps {
            let (a, b) = (step as f64 / 7.0, (step + 1) as f64 / 7.0);
            walked = walked.then(root.between(&clip, a, b, true));
        }
        assert!(close(walked, one_loop.repeated(3)), "{walked:?}");
        // One long step over several seams gives the same result.
        assert!(close(root.between(&clip, 0.25, 3.25, true), {
            let q = root.at(&clip, 0.25);
            q.to(root.end)
                .then(one_loop.repeated(2))
                .then(root.start.to(q))
        }));
        // A clip that does not loop stops at its end.
        assert_eq!(root.between(&clip, 1.0, 5.0, false), Planar::IDENTITY);
        assert_eq!(root.between(&clip, 0.5, 0.5, true), Planar::IDENTITY);
    }

    fn runner_wave() -> (Vec<u8>, crate::component_scene::ComponentScene) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/runner-wave/run-and-wave.scene.json");
        let scene =
            crate::component_scene::ComponentScene::read_json(std::fs::File::open(path).unwrap())
                .unwrap();
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        (bytes, scene)
    }

    fn root_motion(scene: &mut crate::component_scene::ComponentScene) -> &mut Option<RootMotion> {
        let rig = scene
            .objects
            .iter_mut()
            .find(|object| object.id == "runner-rig")
            .unwrap();
        let crate::component_scene::Component::Animator { root_motion, .. } =
            &mut rig.components[0].kind
        else {
            unreachable!("the rig's first component is its Animator");
        };
        root_motion
    }

    #[test]
    fn root_motion_round_trips_and_an_old_scene_resaves_unchanged() {
        let (saved, scene) = runner_wave();
        assert!(!String::from_utf8_lossy(&saved).contains("root_motion"));
        let reread = crate::component_scene::ComponentScene::read_json(saved.as_slice()).unwrap();
        let mut again = Vec::new();
        reread.write_json(&mut again).unwrap();
        assert_eq!(
            again, saved,
            "a scene without Root Motion saves the same bytes"
        );

        for target in [None, Some("runner-rig".to_owned())] {
            let mut scene = scene.clone();
            *root_motion(&mut scene) = Some(RootMotion {
                node: "Runner/Root".into(),
                target: target.clone(),
                include_height: false,
            });
            scene.validate().unwrap();
            let mut bytes = Vec::new();
            scene.write_json(&mut bytes).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains("\"root_motion\""));
            assert_eq!(text.contains("\"target\""), target.is_some());
            let back = crate::component_scene::ComponentScene::read_json(bytes.as_slice()).unwrap();
            assert_eq!(back, scene);
        }
    }

    #[test]
    fn root_motion_validation_names_a_bad_node_or_target() {
        let (_, mut scene) = runner_wave();
        // A parent above the Animator's object is an allowed target.
        let mut carrier = scene.objects[0].clone();
        carrier.id = "carrier".into();
        carrier.name = "Carrier".into();
        carrier.components.clear();
        scene.objects.push(carrier);
        let rig = scene
            .objects
            .iter_mut()
            .find(|object| object.id == "runner-rig")
            .unwrap();
        rig.parent = Some("carrier".into());
        *root_motion(&mut scene) = Some(RootMotion {
            node: "Runner/Root".into(),
            target: Some("carrier".into()),
            include_height: false,
        });
        scene.validate().unwrap();

        let mut bad = scene.clone();
        root_motion(&mut bad).as_mut().unwrap().node = "Runner/Tail".into();
        let error = bad.validate().unwrap_err().to_string();
        assert!(error.contains("\"Runner/Tail\""), "{error}");

        // A bone below the Animator, or an unrelated object, cannot carry it.
        for target in ["runner-rig-node-1", "track"] {
            let mut bad = scene.clone();
            root_motion(&mut bad).as_mut().unwrap().target = Some(target.into());
            let error = bad.validate().unwrap_err().to_string();
            assert!(error.contains(&format!("{target:?}")), "{error}");
            assert!(error.contains("parents"), "{error}");
        }
    }

    #[test]
    fn root_motion_target_follows_prefab_placement_and_duplication() {
        use crate::component_scene::{ComponentSession, PrefabSource};
        let (_, mut scene) = runner_wave();
        let mut carrier = scene.objects[0].clone();
        carrier.id = "carrier".into();
        carrier.name = "Carrier".into();
        carrier.parent = None;
        carrier.transform = Transform::default();
        carrier.components.clear();
        scene.objects.push(carrier);
        let rig = scene
            .objects
            .iter_mut()
            .find(|object| object.id == "runner-rig")
            .unwrap();
        rig.parent = Some("carrier".into());
        *root_motion(&mut scene) = Some(RootMotion {
            node: "Runner/Root".into(),
            target: Some("carrier".into()),
            include_height: false,
        });
        scene.validate().unwrap();

        // A prefab of the rig alone would move an object it does not hold.
        let error = PrefabSource::from_selection(&scene, "runner-rig")
            .unwrap_err()
            .to_string();
        assert!(error.contains("outside the prefab"), "{error}");

        let prefab = PrefabSource::from_selection(&scene, "carrier").unwrap();
        let mut session = ComponentSession::new(scene).unwrap();
        session
            .place_prefab(
                0,
                "carrier-prefab".into(),
                "ab".repeat(32),
                &prefab,
                "placed",
                Transform::default(),
                None,
            )
            .unwrap();
        let instance = &session.scene().prefabs["placed"];
        let placed_carrier = instance.parts["carrier"].object.clone();
        let placed_rig = instance.parts["runner-rig"].object.clone();
        let target_of = |scene: &crate::component_scene::ComponentScene, rig: &str| {
            let rig = scene
                .objects
                .iter()
                .find(|object| object.id == rig)
                .unwrap();
            let crate::component_scene::Component::Animator { root_motion, .. } =
                &rig.components[0].kind
            else {
                unreachable!("the rig's first component is its Animator");
            };
            root_motion.as_ref().unwrap().target.clone().unwrap()
        };
        assert_eq!(target_of(session.scene(), &placed_rig), placed_carrier);

        let revision = session.revision();
        let duplicated = session.duplicate_selection(revision, &["carrier"]).unwrap();
        assert_eq!(
            target_of(session.scene(), &duplicated.object_ids["runner-rig"]),
            duplicated.object_ids["carrier"]
        );
    }

    #[test]
    fn holding_keeps_height_and_tilt_and_removes_travel_and_turn() {
        let mut pose = Transform {
            translation: [3.0, 1.1, -4.0],
            rotation: [0.3, 1.2, 0.0],
            scale: [1.0; 3],
        };
        hold_in_place(&mut pose, Planar::IDENTITY);
        assert_eq!(pose.translation, [0.0, 1.1, 0.0]);
        let rotation = rotation_of(&pose);
        assert!(yaw_of(rotation).abs() < 1e-6);
        // The tilt about X survives.
        let tilt = (rotation * glam::DVec3::Y).angle_between(glam::DVec3::Y);
        assert!((tilt - 0.3).abs() < 1e-5, "{tilt}");
    }
}
