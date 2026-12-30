//! A sprite drawn as the mesh of its 2D rig, bent by objects as bones.
//!
//! The Sprite Renderer names the rig and the Skin beside it names the bone
//! objects, one for each of the rig's bones in order. The Skin's inverse bind
//! matrices are from the sprite object's own space, so a sprite of another
//! size or picture keeps them. A flip mirrors the bent picture about the
//! object's origin; the bones, and what is on them, stay where they are.
use crate::component_scene::{Component, ComponentScene, ObjectNode};
use crate::sprite::{SpriteFrame, SpriteRenderer};
use crate::Transform;
use glam::{DMat4, DQuat, DVec3, Mat4};
pub use rot_assets::rig2d::{Rig2d, RigBone, RigSettings};
use std::collections::HashMap;
use std::sync::Arc;

#[path = "sprite_rig_bones.rs"]
mod bones;
pub use bones::{bone_objects, boned_users, skin_of, sprite_of, RigBefore};

/// What bends one sprite's mesh: the matrices from the built-in Plane's
/// space to each joint's, and which ways the drawing is mirrored.
#[derive(Clone, Debug)]
pub struct SpriteBinding {
    pub joints: Vec<usize>,
    pub inverse_binds: Vec<DMat4>,
    pub mirror: SpriteMirror,
}

/// The object a rigged sprite is on and its authored flips.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteMirror {
    pub owner: usize,
    pub flips: [bool; 2],
}

impl SpriteMirror {
    /// What its authored flips turn its skin by, from every object's world
    /// matrix; none when nothing flips.
    pub fn matrix(&self, world: &[DMat4]) -> Option<DMat4> {
        mirror(*world.get(self.owner)?, self.flips)
    }
}

/// How a rigged sprite is drawn, or none for a sprite without a rig. `skin`
/// is the object's own: its joints by object index and inverse binds. With
/// none the mesh stays as the picture is.
pub fn binding(
    sprite: &SpriteRenderer,
    owner: usize,
    skin: Option<(&[usize], &[DMat4])>,
) -> Option<SpriteBinding> {
    sprite.rig.as_ref()?;
    let plane = sprite.plane_matrix();
    let (joints, inverse_binds) = match skin {
        Some((joints, binds)) => (
            joints.to_vec(),
            binds.iter().map(|bind| *bind * plane).collect(),
        ),
        None => (vec![owner], vec![plane]),
    };
    Some(SpriteBinding {
        joints,
        inverse_binds,
        mirror: SpriteMirror {
            owner,
            flips: [sprite.flip_x, sprite.flip_y],
        },
    })
}

/// Mirrors world space about the origin of an object at `world`, across its
/// X, its Y or both; none when nothing flips.
pub fn mirror(world: DMat4, flips: [bool; 2]) -> Option<DMat4> {
    let side = |flip: bool| if flip { -1.0 } else { 1.0 };
    (flips != [false; 2])
        .then(|| world * DMat4::from_scale(DVec3::new(side(flips[0]), side(flips[1]), 1.0)))
        .map(|turned| turned * world.inverse())
        .filter(|matrix| matrix.is_finite())
}

/// A drawn row whose skin a flip mirrors.
#[derive(Clone, Debug)]
pub struct RigRow {
    pub row: usize,
    pub material: Arc<str>,
    pub world: DMat4,
    /// The scene's own flips, and those its matrices hold now.
    pub authored: [bool; 2],
    pub shown: [bool; 2],
}

/// Mirror the skins of rows whose flips in `sprites` are not those shown.
pub(crate) fn show_flips(
    rows: &mut Arc<Vec<RigRow>>,
    sprites: Option<&SpriteFrame>,
    ranges: &[(u32, u32)],
    matrices: &mut Arc<Vec<Mat4>>,
) {
    let wanted = |row: &RigRow| {
        sprites
            .and_then(|sprites| sprites.get(&row.material)?.flips)
            .unwrap_or(row.authored)
    };
    if rows.iter().all(|row| wanted(row) == row.shown) {
        return;
    }
    let matrices = Arc::make_mut(matrices);
    for row in Arc::make_mut(rows) {
        let flips = wanted(row);
        let change = [0, 1].map(|side| flips[side] != row.shown[side]);
        let Some(mirror) = mirror(row.world, change) else {
            continue;
        };
        row.shown = flips;
        let (base, count) = ranges.get(row.row).copied().unwrap_or((0, 0));
        for matrix in &mut matrices[base as usize..(base + count) as usize] {
            *matrix = (mirror * matrix.as_dmat4()).as_mat4();
        }
    }
}

/// The matrix from a bone's own space to its sprite object's: the bone's
/// start is its origin and its tip lies along its X.
pub fn bone_rest(sprite: &SpriteRenderer, rig: &Rig2d, bone: &RigBone) -> DMat4 {
    let [from, to] = bone_ends(sprite, rig, bone);
    DMat4::from_rotation_translation(turn_toward(from, to), from)
}

/// A bone's start and tip in its sprite object's space.
pub fn bone_ends(sprite: &SpriteRenderer, rig: &Rig2d, bone: &RigBone) -> [DVec3; 2] {
    let plane = sprite.plane_matrix();
    [bone.from, bone.to].map(|[x, y]| {
        let [width, height] = [rig.rect[2], rig.rect[3]].map(f64::from);
        let at = DVec3::new(
            (f64::from(x) / width - 0.5) * 10.0,
            0.0,
            (f64::from(y) / height - 0.5) * 10.0,
        );
        plane.transform_point3(at)
    })
}

/// The turn about Z that takes +X toward `to`, by half angles so that it
/// needs no platform trigonometry.
fn turn_toward(from: DVec3, to: DVec3) -> DQuat {
    let along = (to - from).truncate();
    let length = along.length();
    if length <= 0.0 || !length.is_finite() {
        return DQuat::IDENTITY;
    }
    let cos = (along.x / length).clamp(-1.0, 1.0);
    let half_cos = ((1.0 + cos) / 2.0).sqrt();
    let half_sin = ((1.0 - cos) / 2.0).sqrt();
    DQuat::from_xyzw(0.0, 0.0, half_sin.copysign(along.y), half_cos)
}

/// The inverse bind matrices a Skin holds for a rig's bones, in order.
pub fn inverse_binds(sprite: &SpriteRenderer, rig: &Rig2d) -> Vec<[f32; 16]> {
    (rig.bones.iter())
        .map(|bone| {
            let bind = bone_rest(sprite, rig, bone).inverse();
            bind.as_mat4().to_cols_array()
        })
        .collect()
}

/// Whether a Skin's inverse binds are those of the rig's bones on this
/// sprite now; false after the rig, or the sprite's size, changed.
pub fn matches_rig(sprite: &SpriteRenderer, rig: &Rig2d, held: &[[f32; 16]]) -> bool {
    let now = inverse_binds(sprite, rig);
    let scale = now
        .iter()
        .flatten()
        .fold(1.0_f32, |most, value| most.max(value.abs()));
    held.len() == now.len()
        && (held.iter().flatten())
            .zip(now.iter().flatten())
            .all(|(a, b)| (a - b).abs() <= scale * 1e-4)
}

/// Each bone's transform under its parent bone, or under the sprite object
/// for a bone on none, in the rig's rest pose.
pub fn rest_transforms(sprite: &SpriteRenderer, rig: &Rig2d) -> Vec<Transform> {
    let rests: Vec<DMat4> = (rig.bones.iter())
        .map(|bone| bone_rest(sprite, rig, bone))
        .collect();
    (rig.parents().into_iter().zip(&rests))
        .map(|(parent, rest)| {
            let local = match parent {
                Some(parent) => rests[parent].inverse() * *rest,
                None => *rest,
            };
            // Bones only turn about Z.
            let turn = local.x_axis.y.atan2(local.x_axis.x);
            Transform {
                translation: local.w_axis.truncate().as_vec3().to_array(),
                rotation: [0.0, 0.0, turn as f32],
                ..Transform::default()
            }
        })
        .collect()
}

/// The rigged sprite an object's Skin bends: its Sprite Renderer's ID and
/// component, when both are there and enabled.
pub fn rigged_sprite(object: &ObjectNode) -> Option<(&str, &SpriteRenderer)> {
    object.components.iter().find_map(|part| match &part.kind {
        Component::SpriteRenderer(sprite) if part.enabled && sprite.rig.is_some() => {
            Some((part.id.as_str(), sprite))
        }
        _ => None,
    })
}

/// The objects that are bones of a rigged sprite, each with that sprite's
/// object by index.
pub fn bone_sprites(scene: &ComponentScene) -> HashMap<&str, usize> {
    let mut out = HashMap::new();
    for (owner, object) in scene.objects.iter().enumerate() {
        if rigged_sprite(object).is_none() {
            continue;
        }
        for part in object.components.iter().filter(|part| part.enabled) {
            if let Component::Skin { joints, .. } = &part.kind {
                out.extend(joints.iter().map(|id| (id.as_str(), owner)));
            }
        }
    }
    // The sprite itself stands in for bones that are gone.
    out.retain(|id, owner| scene.objects[*owner].id != *id);
    out
}

/// What the Skins of rigged sprites become when some objects go: a bone
/// that goes hands its points to the nearest bone it was on that stays, else
/// to the sprite's own object, so the picture stays whole. Lists the object,
/// the component and its new kind.
pub fn without_removed_bones(
    scene: &ComponentScene,
    removed: &[bool],
) -> Vec<(usize, usize, Component)> {
    let mut out = Vec::new();
    let mut indices: Option<HashMap<&str, usize>> = None;
    let gone = |index: usize| removed.get(index).copied().unwrap_or(false);
    for (owner, object) in scene.objects.iter().enumerate() {
        if gone(owner) || rigged_sprite(object).is_none() {
            continue;
        }
        for (slot, part) in object.components.iter().enumerate() {
            let Component::Skin {
                joints,
                inverse_bind_matrices: binds,
            } = &part.kind
            else {
                continue;
            };
            let indices = indices.get_or_insert_with(|| {
                (scene.objects.iter().enumerate())
                    .map(|(index, object)| (object.id.as_str(), index))
                    .collect()
            });
            let lost = |id: &String| indices.get(id.as_str()).is_none_or(|&index| gone(index));
            if !joints.iter().any(lost) {
                continue;
            }
            let (mut kept, mut kept_binds) = (joints.clone(), binds.clone());
            for (joint, id) in joints.iter().enumerate().filter(|(_, id)| lost(id)) {
                let mut at = indices.get(id.as_str()).copied();
                // A file never has a cycle of parents, but nor may this hang.
                for _ in 0..scene.objects.len() {
                    at = at
                        .and_then(|index| scene.objects[index].parent.as_deref())
                        .and_then(|parent| indices.get(parent).copied());
                    if at.is_none_or(|index| !gone(index)) {
                        break;
                    }
                }
                let onto = at
                    .filter(|&index| !gone(index))
                    .and_then(|index| {
                        let id = &scene.objects[index].id;
                        joints.iter().position(|joint| joint == id)
                    })
                    .filter(|&onto| !lost(&joints[onto]));
                (kept[joint], kept_binds[joint]) = match onto {
                    Some(onto) => (joints[onto].clone(), binds[onto]),
                    None => (object.id.clone(), Mat4::IDENTITY.to_cols_array()),
                };
            }
            out.push((
                owner,
                slot,
                Component::Skin {
                    joints: kept,
                    inverse_bind_matrices: kept_binds,
                },
            ));
        }
    }
    out
}

#[cfg(test)]
#[path = "sprite_rig_tests.rs"]
mod tests;
