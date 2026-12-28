//! Two Bone IK: bends an end bone's two parents (upper arm and forearm, or
//! thigh and shin) after animation so the end bone reaches a target object.
//! The solver and its place in the tick live in `rot-behavior`.
use crate::component_scene::{Component, ObjectNode};
use crate::SceneError;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Placed on the end bone's object (a hand or a foot). The chain is that
/// object, its parent and its grandparent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TwoBoneIk {
    /// Object the end bone reaches for. Without one the component does nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Object the middle joint (elbow or knee) bends toward. Without one the
    /// bend keeps the plane of the animated pose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pole: Option<String>,
    /// 0 keeps the animated pose, 1 reaches the target.
    #[serde(skip_serializing_if = "is_full")]
    pub weight: f32,
    /// The end bone also takes the target's world rotation.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub match_rotation: bool,
    /// Place the end bone (a foot) on the ground under its animated
    /// position instead of on the target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stick_to_ground: Option<StickToGround>,
}

/// Where Stick to Ground looks for the ground, measured from the height of
/// the character's origin under the animated foot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StickToGround {
    /// Metres above the character's own ground the foot may rise to.
    #[serde(skip_serializing_if = "is_default_reach")]
    pub reach_up: f32,
    /// Metres below the character's own ground the foot may reach down to.
    #[serde(skip_serializing_if = "is_default_reach")]
    pub reach_down: f32,
    /// A foot the animation holds higher than this above the character's
    /// origin is swinging and left alone.
    #[serde(skip_serializing_if = "is_default_lift")]
    pub lifted_above: f32,
    /// A bone above both legs (the hips) lowered by the larger drop of the
    /// feet that name it, so the lower foot still reaches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hips: Option<String>,
}

pub const DEFAULT_REACH: f32 = 0.5;
pub const DEFAULT_LIFTED_ABOVE: f32 = 0.25;
/// The longest reach and lift, in metres.
pub const MAX_REACH: f32 = 100.0;

fn is_default_reach(value: &f32) -> bool {
    *value == DEFAULT_REACH
}

fn is_default_lift(value: &f32) -> bool {
    *value == DEFAULT_LIFTED_ABOVE
}

impl Default for StickToGround {
    fn default() -> Self {
        Self {
            reach_up: DEFAULT_REACH,
            reach_down: DEFAULT_REACH,
            lifted_above: DEFAULT_LIFTED_ABOVE,
            hips: None,
        }
    }
}

fn is_full(value: &f32) -> bool {
    *value == 1.0
}

impl Default for TwoBoneIk {
    fn default() -> Self {
        Self {
            target: None,
            pole: None,
            weight: 1.0,
            match_rotation: false,
            stick_to_ground: None,
        }
    }
}

impl TwoBoneIk {
    pub fn validate_settings(&self, component_id: &str) -> Result<(), SceneError> {
        if !(0.0..=1.0).contains(&self.weight) {
            return Err(SceneError::Invalid(format!(
                "Two Bone IK {component_id} weight must be in 0..=1"
            )));
        }
        for id in self.target.iter().chain(&self.pole) {
            crate::validate_id(id)?;
        }
        if let Some(ground) = &self.stick_to_ground {
            for (value, what) in [
                (ground.reach_up, "reach_up"),
                (ground.reach_down, "reach_down"),
                (ground.lifted_above, "lifted_above"),
            ] {
                if !(0.0..=MAX_REACH).contains(&value) {
                    return Err(SceneError::Invalid(format!(
                        "Two Bone IK {component_id} stick_to_ground {what} must be in 0..=100 metres"
                    )));
                }
            }
            if let Some(id) = &ground.hips {
                crate::validate_id(id)?;
            }
        }
        Ok(())
    }
}

/// The chain of the Two Bone IK on `owner`: root (grandparent), middle
/// (parent) and end (the owner). `None` when the owner lacks two parents.
pub fn chain(owner: usize, parents: &[Option<usize>]) -> Option<[usize; 3]> {
    let middle = parents[owner]?;
    let root = parents[middle]?;
    Some([root, middle, owner])
}

/// One per object; the object needs a parent and a grandparent; target and
/// pole name objects outside the chain.
pub(crate) fn validate_two_bone_ik(
    owner: usize,
    objects: &[ObjectNode],
    parents: &[Option<usize>],
    indices: &HashMap<&str, usize>,
) -> Result<(), SceneError> {
    let object = &objects[owner];
    let mut found = None;
    for component in &object.components {
        if let Component::TwoBoneIk(ik) = &component.kind {
            if found.is_some() {
                return Err(SceneError::Invalid(format!(
                    "object {} cannot have more than one Two Bone IK component",
                    object.id
                )));
            }
            found = Some((component, ik));
        }
    }
    let Some((component, ik)) = found else {
        return Ok(());
    };
    ik.validate_settings(&component.id)?;
    let Some(chain) = chain(owner, parents) else {
        return Err(SceneError::Invalid(format!(
            "Two Bone IK {} needs its object {} to have a parent and a grandparent (the upper and middle bones)",
            component.id, object.id
        )));
    };
    for (field, id) in [("target", &ik.target), ("pole", &ik.pole)] {
        let Some(id) = id else { continue };
        let Some(&index) = indices.get(id.as_str()) else {
            return Err(SceneError::Invalid(format!(
                "Two Bone IK {} references missing {field} {id}",
                component.id
            )));
        };
        if chain.contains(&index) {
            return Err(SceneError::Invalid(format!(
                "Two Bone IK {} {field} {id} cannot be one of the chain's three bones",
                component.id
            )));
        }
    }
    if let Some(id) = ik
        .stick_to_ground
        .as_ref()
        .and_then(|ground| ground.hips.as_ref())
    {
        let Some(&index) = indices.get(id.as_str()) else {
            return Err(SceneError::Invalid(format!(
                "Two Bone IK {} references missing hips {id}",
                component.id
            )));
        };
        let mut above = std::iter::successors(parents[chain[0]], |&row| parents[row]);
        if !above.any(|row| row == index) {
            return Err(SceneError::Invalid(format!(
                "Two Bone IK {} hips {id} must be above the chain's upper bone",
                component.id
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{
        ComponentInstance, ComponentScene, ComponentSession, PrefabSource,
    };
    use crate::{Scene, Session, Transform};

    fn node(id: &str, parent: Option<&str>) -> ObjectNode {
        ObjectNode {
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: parent.map(str::to_owned),
            transform: Transform::default(),
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            components: Vec::new(),
        }
    }

    fn arm_scene(ik: TwoBoneIk) -> ComponentScene {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("arm")).unwrap()).unwrap();
        scene.objects.push(node("rig", None));
        scene.objects.push(node("upper", Some("rig")));
        scene.objects.push(node("fore", Some("upper")));
        let mut hand = node("hand", Some("fore"));
        hand.components.push(ComponentInstance {
            id: "ik".into(),
            enabled: true,
            kind: Component::TwoBoneIk(ik),
        });
        scene.objects.push(hand);
        scene.objects.push(node("lever", Some("rig")));
        scene.objects.push(node("elbow-hint", Some("rig")));
        scene
    }

    fn reaching() -> TwoBoneIk {
        TwoBoneIk {
            target: Some("lever".into()),
            pole: Some("elbow-hint".into()),
            weight: 0.5,
            match_rotation: true,
            ..TwoBoneIk::default()
        }
    }

    fn ik_of<'a>(scene: &'a ComponentScene, object: &str) -> &'a TwoBoneIk {
        let object = scene.objects.iter().find(|item| item.id == object).unwrap();
        object
            .components
            .iter()
            .find_map(|component| match &component.kind {
                Component::TwoBoneIk(ik) => Some(ik),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn two_bone_ik_round_trips_and_defaults_are_omitted() {
        let plain = arm_scene(TwoBoneIk::default());
        plain.validate().unwrap();
        let mut bytes = Vec::new();
        plain.write_json(&mut bytes).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("\"type\": \"two_bone_ik\""), "{text}");
        for field in ["target", "pole", "weight", "match_rotation"] {
            assert!(!text.contains(&format!("\"{field}\"")), "{field}: {text}");
        }
        assert_eq!(ComponentScene::read_json(bytes.as_slice()).unwrap(), plain);

        let full = arm_scene(reaching());
        full.validate().unwrap();
        let mut bytes = Vec::new();
        full.write_json(&mut bytes).unwrap();
        let back = ComponentScene::read_json(bytes.as_slice()).unwrap();
        assert_eq!(back, full);
        assert_eq!(ik_of(&back, "hand"), &reaching());
    }

    #[test]
    fn two_bone_ik_validation_names_what_is_wrong() {
        let error = |scene: ComponentScene| scene.validate().unwrap_err().to_string();
        // The chain needs two parents above the end bone.
        let mut scene = arm_scene(TwoBoneIk::default());
        scene.objects[3].parent = Some("rig".into());
        assert!(error(scene).contains("parent and a grandparent"));

        for (field, id) in [("target", "fore"), ("pole", "upper"), ("target", "hand")] {
            let mut ik = reaching();
            match field {
                "target" => ik.target = Some(id.into()),
                _ => ik.pole = Some(id.into()),
            }
            let message = error(arm_scene(ik));
            assert!(
                message.contains(field) && message.contains("chain"),
                "{message}"
            );
        }
        let message = error(arm_scene(TwoBoneIk {
            target: Some("ghost".into()),
            ..Default::default()
        }));
        assert!(message.contains("missing target ghost"), "{message}");
        for weight in [-0.1, 1.5, f32::NAN] {
            let message = error(arm_scene(TwoBoneIk {
                weight,
                ..Default::default()
            }));
            assert!(message.contains("weight"), "{message}");
        }
        let mut twice = arm_scene(TwoBoneIk::default());
        twice.objects[3].components.push(ComponentInstance {
            id: "ik2".into(),
            enabled: true,
            kind: Component::TwoBoneIk(TwoBoneIk::default()),
        });
        assert!(error(twice).contains("more than one Two Bone IK"));
    }

    #[test]
    fn two_bone_ik_references_follow_prefab_placement_and_duplication() {
        let scene = arm_scene(reaching());
        let prefab = PrefabSource::from_selection(&scene, "rig").unwrap();
        // A prefab of the arm alone would reach for objects it does not hold.
        let error = PrefabSource::from_selection(&scene, "upper")
            .unwrap_err()
            .to_string();
        assert!(error.contains("outside the prefab"), "{error}");

        let mut session = ComponentSession::new(scene).unwrap();
        session
            .place_prefab(
                0,
                "arm-prefab".into(),
                "ab".repeat(32),
                &prefab,
                "placed",
                Transform::default(),
                None,
            )
            .unwrap();
        let parts = &session.scene().prefabs["placed"].parts;
        let ik = ik_of(session.scene(), &parts["hand"].object);
        assert_eq!(ik.target.as_deref(), Some(parts["lever"].object.as_str()));
        assert_eq!(
            ik.pole.as_deref(),
            Some(parts["elbow-hint"].object.as_str())
        );

        let revision = session.revision();
        let copy = session.duplicate_selection(revision, &["rig"]).unwrap();
        let ik = ik_of(session.scene(), &copy.object_ids["hand"]);
        assert_eq!(ik.target.as_ref(), Some(&copy.object_ids["lever"]));
        assert_eq!(ik.pole.as_ref(), Some(&copy.object_ids["elbow-hint"]));
    }
}
