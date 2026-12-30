//! Bone objects for a 2D rig: put under a sprite by Create Bones, and kept
//! in step when the rig is edited.
use super::{inverse_binds, rest_transforms};
use crate::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use crate::sprite::SpriteRenderer;
use crate::SceneError;
use rot_assets::rig2d::Rig2d;
use std::collections::{HashMap, HashSet};

/// A rig before an edit, and for each bone of the edited one the bone it
/// was; none for a bone that is new.
#[derive(Clone, Copy)]
pub struct RigBefore<'a> {
    pub rig: &'a Rig2d,
    pub was: &'a [Option<usize>],
}

/// The object's Sprite Renderer, enabled or not.
pub fn sprite_of(object: &ObjectNode) -> Option<&SpriteRenderer> {
    (object.components.iter()).find_map(|part| match &part.kind {
        Component::SpriteRenderer(sprite) => Some(sprite),
        _ => None,
    })
}

/// The bones an object's Skin names and their inverse binds.
pub fn skin_of(object: &ObjectNode) -> Option<(&[String], &[[f32; 16]])> {
    (object.components.iter()).find_map(|part| match &part.kind {
        Component::Skin {
            joints,
            inverse_bind_matrices,
        } => Some((joints.as_slice(), inverse_bind_matrices.as_slice())),
        _ => None,
    })
}

/// Objects whose sprite uses a rig and has a Skin to bend it.
pub fn boned_users<'a>(scene: &'a ComponentScene, asset: &str) -> Vec<&'a ObjectNode> {
    (scene.objects.iter())
        .filter(|object| {
            skin_of(object).is_some()
                && sprite_of(object).is_some_and(|sprite| sprite.rig.as_deref() == Some(asset))
        })
        .collect()
}

/// The objects to put into `scene` so that the sprite on `owner` bends with
/// `rig`: a child object for each bone, and the Skin that names them.
///
/// A bone that is already there, by the rig before an edit or by its name
/// under the sprite, keeps its object with everything on it. Without `before`
/// every bone goes to its rest place; after an edit only those whose rest
/// place, name or parent changed. An object for a bone that is no longer in
/// the rig stays as an ordinary object.
pub fn bone_objects(
    scene: &ComponentScene,
    owner: &str,
    rig: &Rig2d,
    before: Option<RigBefore<'_>>,
    mut new_id: impl FnMut() -> String,
) -> Result<Vec<ObjectNode>, SceneError> {
    let refused = |text: &str| SceneError::Invalid(text.to_owned());
    if rig.bones.is_empty() {
        return Err(refused("The rig has no bones yet."));
    }
    let indices: HashMap<&str, usize> = (scene.objects.iter().enumerate())
        .map(|(index, object)| (object.id.as_str(), index))
        .collect();
    let node = |id: &str| indices.get(id).map(|&index| &scene.objects[index]);
    let object = node(owner).ok_or_else(|| refused("The sprite's object is gone."))?;
    let sprite = sprite_of(object).ok_or_else(|| refused("The object has no Sprite Renderer."))?;
    // Bones that are gone hand their points to the sprite's own object.
    let joints: &[String] = skin_of(object).map_or(&[], |(joints, _)| joints);
    let below = |id: &str| {
        let mut at = node(id).and_then(|object| object.parent.as_deref());
        for _ in 0..scene.objects.len() {
            match at {
                Some(parent) if parent == owner => return true,
                Some(parent) => at = node(parent).and_then(|object| object.parent.as_deref()),
                None => return false,
            }
        }
        false
    };
    let mut used: HashSet<&str> = HashSet::from([owner]);
    let mut found: Vec<Option<&ObjectNode>> = vec![None; rig.bones.len()];
    if let Some(before) = before {
        for (slot, was) in found.iter_mut().zip(before.was) {
            *slot = (*was)
                .and_then(|was| node(joints.get(was)?))
                .filter(|object| used.insert(&object.id));
        }
    }
    for (bone, slot) in rig.bones.iter().zip(&mut found) {
        if slot.is_none() {
            let named = |object: &&ObjectNode| object.name == bone.name;
            *slot = (joints.iter().filter_map(|id| node(id)))
                .filter(named)
                .chain(scene.objects.iter().filter(named).filter(|o| below(&o.id)))
                .find(|object| !used.contains(object.id.as_str()));
            if let Some(object) = slot {
                used.insert(&object.id);
            }
        }
    }
    let ids: Vec<String> = (found.iter())
        .map(|object| object.map_or_else(&mut new_id, |object| object.id.clone()))
        .collect();
    let parents = rig.parents();
    let rests = rest_transforms(sprite, rig);
    let old = before.map(|before| (rest_transforms(sprite, before.rig), before.rig.parents()));
    let mut out = Vec::new();
    // Parents first, so that an object is there before those on it.
    for index in rig.parents_first() {
        let bone = &rig.bones[index];
        let mut placed = found[index].cloned().unwrap_or_else(|| ObjectNode {
            tags: Vec::new(),
            layer: object.layer,
            layer_generation: object.layer_generation,
            id: ids[index].clone(),
            name: bone.name.clone(),
            enabled: true,
            parent: None,
            transform: Default::default(),
            components: Vec::new(),
        });
        let was = before.and_then(|before| before.was[index]);
        let stays = match (&old, was, found[index]) {
            (Some((rests_before, parents_before)), Some(was), Some(_)) => {
                let parent_was =
                    parents_before[was].map(|parent| before.map(|before| (before, parent)));
                let same_parent = match (parent_was.flatten(), parents[index]) {
                    (Some((before, parent)), Some(now)) => before.was[now] == Some(parent),
                    (None, None) => true,
                    _ => false,
                };
                same_parent && rests_before[was] == rests[index]
            }
            _ => false,
        };
        if !stays {
            let parent = parents[index].map_or(owner, |parent| ids[parent].as_str());
            placed.parent = Some(parent.to_owned());
            placed.transform = rests[index].clone();
        }
        if let (Some(before), Some(was)) = (before, was) {
            if placed.name == before.rig.bones[was].name {
                placed.name.clone_from(&bone.name);
            }
        }
        out.push(placed);
    }
    let mut changed = object.clone();
    let skin = Component::Skin {
        joints: ids,
        inverse_bind_matrices: inverse_binds(sprite, rig),
    };
    let held =
        (changed.components.iter_mut()).find(|part| matches!(part.kind, Component::Skin { .. }));
    match held {
        Some(part) => part.kind = skin,
        None => changed.components.push(ComponentInstance {
            id: new_id(),
            enabled: true,
            kind: skin,
        }),
    }
    out.insert(0, changed);
    Ok(out)
}
