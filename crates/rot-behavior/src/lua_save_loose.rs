//! Loose bones in a saved object: `host.save.objects` keeps those on an
//! object or below it, and `host.save.restore` puts them back where they
//! were, as fast and as loose. See `loose_bones.rs`.
use serde_json::{Map, Value as Json};

use super::super::*;
use super::{numbers, three};
use crate::loose_bones::{Ask, Fade, Restored, MAX_STRENGTH};

/// The loose bones on the object at `index` or below it, by object ID, as
/// the tick began.
pub(super) fn state(snapshot: &CallbackSnapshot, index: usize) -> Map<String, Json> {
    let mut saved = Map::new();
    let parents = &snapshot.lookup.parents;
    let scene = &snapshot.lookup.scene;
    for bone in snapshot.loose.bones() {
        let under =
            std::iter::successors(Some(bone.object), |&row| parents[row]).any(|row| row == index);
        if !under {
            continue;
        }
        let object = &scene.objects[bone.object];
        let velocities = snapshot.physics.as_ref().and_then(|physics| {
            let body = object
                .components
                .iter()
                .find(|part| part.enabled && matches!(part.kind, Component::RigidBody { .. }))?;
            physics.borrow().component_velocities(&body.id)
        });
        let Some((velocity, spin)) = velocities else {
            continue;
        };
        let number =
            |value: f64| serde_json::Number::from_f64(value).map_or(Json::Null, Json::Number);
        let pose = &snapshot.transforms[bone.object];
        let mut entry = Map::new();
        entry.insert("animator".into(), Json::String(bone.animator.clone()));
        entry.insert("weight".into(), number(bone.weight));
        entry.insert("strength".into(), number(bone.strength));
        if let Some(fade) = bone.fade {
            entry.insert(
                "fade".into(),
                Json::Array(vec![number(fade.to), number(fade.left)]),
            );
        }
        entry.insert("position".into(), numbers(&pose.translation));
        entry.insert("rotation".into(), numbers(&pose.rotation));
        entry.insert("velocity".into(), numbers(&velocity));
        entry.insert("spin".into(), numbers(&spin));
        saved.insert(object.id.clone(), Json::Object(entry));
    }
    saved
}

/// One loose bone, read back and checked.
pub(super) struct SavedBone {
    object: String,
    animator: String,
    weight: f64,
    strength: f64,
    fade: Option<Fade>,
    position: [f32; 3],
    rotation: [f32; 3],
    velocity: ([f32; 3], [f32; 3]),
}

const FIELDS: [&str; 8] = [
    "animator", "weight", "strength", "fade", "position", "rotation", "velocity", "spin",
];

impl SavedBone {
    fn read(object: &str, value: &Json) -> Result<Self, String> {
        let bad = || format!("loose bone {object:?} is damaged");
        let Json::Object(entry) = value else {
            return Err(bad());
        };
        if entry.keys().any(|key| !FIELDS.contains(&key.as_str())) {
            return Err(bad());
        }
        let number = |value: Option<&Json>, most: f64| {
            value
                .and_then(Json::as_f64)
                .filter(|value| (0.0..=most).contains(value))
                .ok_or_else(bad)
        };
        let animator = entry.get("animator").and_then(Json::as_str);
        let longest = f64::from(rot_scene::MAX_TRANSITION_DURATION_SECS);
        let fade = match entry.get("fade") {
            None => None,
            Some(Json::Array(fade)) if fade.len() == 2 => Some(Fade {
                to: number(fade.first(), 1.0)?,
                left: number(fade.get(1), longest)?,
            }),
            Some(_) => return Err(bad()),
        };
        let vector = |field: &str| three(entry, field)?.ok_or_else(bad);
        Ok(Self {
            object: object.to_owned(),
            animator: animator.ok_or_else(bad)?.to_owned(),
            weight: number(entry.get("weight"), 1.0)?,
            strength: number(entry.get("strength"), MAX_STRENGTH)?,
            fade,
            position: vector("position")?,
            rotation: vector("rotation")?,
            velocity: (vector("velocity")?, vector("spin")?),
        })
    }
}

/// The `loose` field of a saved object.
pub(super) fn read(value: Option<&Json>) -> Result<Vec<SavedBone>, String> {
    match value {
        None => Ok(Vec::new()),
        Some(Json::Object(bones)) => bones
            .iter()
            .map(|(object, entry)| SavedBone::read(object, entry))
            .collect(),
        Some(_) => Err("loose is not a table".into()),
    }
}

/// Stage the bones on or below the restored object at `index`: `saved` are
/// loose as they were, and any other goes back to its clip. Returns what
/// could not be put back.
pub(super) fn stage(
    snapshot: &CallbackSnapshot,
    writes: &mut CallbackWrites,
    index: usize,
    saved: Vec<SavedBone>,
) -> Vec<String> {
    let lookup = &snapshot.lookup;
    let mut warnings = Vec::new();
    let mut bones = Vec::with_capacity(saved.len());
    for bone in saved {
        let object = lookup.ids.get(&bone.object).copied();
        let up = |from: usize| std::iter::successors(Some(from), |&row| lookup.parents[row]);
        let owner = snapshot
            .animations
            .iter()
            .find(|animation| animation.component_id == bone.animator)
            .and_then(|animation| lookup.ids.get(&animation.object_id).copied());
        let fits = object.zip(owner).filter(|&(object, owner)| {
            up(object).any(|row| row == index)
                && up(object).skip(1).any(|row| row == owner)
                && crate::loose_bones::movable(&lookup.scene, object)
        });
        let Some((object, _)) = fits else {
            warnings.push(format!(
                "host.save.restore: saved loose bone {:?} is no bone of a running Animator here",
                bone.object
            ));
            continue;
        };
        bones.push(Restored {
            object,
            animator: bone.animator,
            weight: bone.weight,
            strength: bone.strength,
            fade: bone.fade,
            position: bone.position,
            rotation: bone.rotation,
            velocity: bone.velocity,
        });
    }
    writes.loose.push(Ask::Restore(index, bones));
    warnings
}
