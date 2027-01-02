//! 2D rig files (`.rig2d`): the outline of a picture, the triangles that fill
//! it, named bones and how far each point follows them. A rig imports as a
//! mesh over the built-in Plane's square, so a Sprite Renderer draws it with
//! the frame it shows and a Skin bends it.
//!
//! Places are in pixels of the rig's rectangle, from its top-left corner.
//! Everything is worked out with whole numbers and the four operations and
//! square roots of IEEE floats, so the same picture and settings make the
//! same file on every computer.
use crate::{compute_mesh_tangents, error, AssetError, Mesh, Vertex};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

#[path = "rig2d_outline.rs"]
mod outline;
#[path = "rig2d_paint.rs"]
mod paint;
#[path = "rig2d_triangles.rs"]
mod triangles;
#[path = "rig2d_weights.rs"]
mod weights;
pub use paint::{RigBrush, RigBrushMode};

pub const RIG2D_EXTENSION: &str = ".rig2d";
pub const MAX_RIG2D_BYTES: usize = 4 * 1024 * 1024;

const FORMAT: &str = "rot-rig2d";
const VERSION: u32 = 1;

/// A named bone of a rig, from where it turns to its tip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigBone {
    pub name: String,
    /// The bone it is on; none hangs from the sprite's own object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Where it turns, and its tip.
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// Parts that follow a bone of a higher order draw over the rest.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub order: i32,
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

impl RigBone {
    pub fn length(&self) -> f64 {
        let [x, y] = self.span();
        (x * x + y * y).sqrt()
    }

    /// From its start to its tip, in pixels with Y down.
    fn span(&self) -> [f64; 2] {
        [0, 1].map(|side| f64::from(self.to[side]) - f64::from(self.from[side]))
    }
}

/// How a rig's mesh is made from its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigSettings {
    /// 1 to 10: how close the outline runs and how small the triangles are.
    pub detail: u32,
    /// Pixels with at least this much alpha, 1 to 255, are in the shape.
    pub alpha: u8,
}

impl Default for RigSettings {
    fn default() -> Self {
        Self {
            detail: 5,
            alpha: 10,
        }
    }
}

impl RigSettings {
    pub const DETAIL: std::ops::RangeInclusive<u32> = 1..=10;
}

/// The pixels a rig is made from: a sheet's RGBA8 rows, top first, and the
/// frame's rectangle in it as left, top, width and height.
#[derive(Clone, Copy)]
pub struct RigPicture<'a> {
    pub size: [u32; 2],
    pub rgba: &'a [u8],
    pub rect: [u32; 4],
}

/// One `.rig2d` file.
#[derive(Clone, Debug, PartialEq)]
pub struct Rig2d {
    /// The picture's width and height when the rig was made.
    pub picture: [u32; 2],
    /// The frame it was made for: left, top, width and height in pixels.
    pub rect: [u32; 4],
    pub settings: RigSettings,
    pub bones: Vec<RigBone>,
    /// Closed runs of points: around each part, and around each hole.
    pub outline: Vec<Vec<u32>>,
    pub points: Vec<[f32; 2]>,
    pub triangles: Vec<[u32; 3]>,
    /// For each point, up to four bones by index and their shares, which add
    /// up to 1. Every list is empty while the rig has no bones.
    pub weights: Vec<Vec<(u32, f32)>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: String,
    version: u32,
    picture: [u32; 2],
    rect: [u32; 4],
    settings: RigSettings,
    #[serde(default)]
    bones: Vec<RigBone>,
    outline: Vec<Vec<u32>>,
    points: Vec<[f32; 2]>,
    triangles: Vec<[u32; 3]>,
    #[serde(default)]
    weights: Vec<Vec<(u32, f32)>>,
}

impl Rig2d {
    pub const MAX_POINTS: usize = 4_096;
    pub const MAX_TRIANGLES: usize = 8_192;
    pub const MAX_BONES: usize = 128;
    pub const MAX_BONE_NAME: usize = 64;
    /// Bones one point follows.
    pub const MAX_WEIGHTS: usize = 4;
    /// Longest side of a picture, and of a frame a mesh is made from.
    pub const MAX_PICTURE: u32 = 16_384;
    pub const MAX_FRAME: u32 = 4_096;
    /// Shortest bone, in pixels.
    pub const MIN_BONE: f64 = 0.25;
    /// How far weights may be from adding up to 1.
    const SUM_TOLERANCE: f64 = 0.01;

    /// Read a `.rig2d` file.
    pub fn read_json(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() > MAX_RIG2D_BYTES {
            return Err(error("2D rig file is larger than 4 MiB"));
        }
        let file: File = serde_json::from_slice(bytes)
            .map_err(|failure| error(format!("2D rig file: {failure}")))?;
        if file.format != FORMAT || file.version != VERSION {
            return Err(error(format!(
                "2D rig file: expected {FORMAT} version {VERSION}"
            )));
        }
        let rig = Self {
            picture: file.picture,
            rect: file.rect,
            settings: file.settings,
            bones: file.bones,
            outline: file.outline,
            points: file.points,
            triangles: file.triangles,
            weights: file.weights,
        };
        rig.validate()?;
        Ok(rig)
    }

    /// The file text: a line for each bone, point, triangle and weight.
    pub fn to_json(&self) -> String {
        let mut text = String::from("{\n");
        let _ = writeln!(text, "  \"format\": \"{FORMAT}\",");
        let _ = writeln!(text, "  \"version\": {VERSION},");
        let _ = writeln!(text, "  \"picture\": {},", json(&self.picture));
        let _ = writeln!(text, "  \"rect\": {},", json(&self.rect));
        let _ = writeln!(text, "  \"settings\": {},", json(&self.settings));
        let mut list = |name: &str, items: Vec<String>, last: bool| {
            let end = if last { "\n" } else { ",\n" };
            if items.is_empty() {
                let _ = write!(text, "  \"{name}\": []{end}");
            } else {
                let _ = write!(
                    text,
                    "  \"{name}\": [\n    {}\n  ]{end}",
                    items.join(",\n    ")
                );
            }
        };
        list("bones", lines(&self.bones), false);
        list("outline", lines(&self.outline), false);
        list("points", lines(&self.points), false);
        list("triangles", lines(&self.triangles), false);
        list("weights", lines(&self.weights), true);
        text.push_str("}\n");
        text
    }

    pub fn validate(&self) -> Result<(), AssetError> {
        let bad = |message: String| Err(error(format!("2D rig: {message}")));
        let [width, height] = self.picture;
        let side = 1..=Self::MAX_PICTURE;
        if !side.contains(&width) || !side.contains(&height) {
            return bad(format!("picture sides must be 1 to {}", Self::MAX_PICTURE));
        }
        let [left, top, wide, high] = self.rect.map(u64::from);
        if wide == 0
            || high == 0
            || left + wide > u64::from(width)
            || top + high > u64::from(height)
        {
            return bad(format!(
                "its rectangle does not fit the {width} by {height} picture"
            ));
        }
        if !RigSettings::DETAIL.contains(&self.settings.detail) || self.settings.alpha == 0 {
            return bad("detail must be 1 to 10 and alpha 1 to 255".into());
        }
        self.validate_bones()?;
        if self.points.len() > Self::MAX_POINTS {
            return bad(format!(
                "it has {} points; the most is {}",
                self.points.len(),
                Self::MAX_POINTS
            ));
        }
        if self.triangles.len() > Self::MAX_TRIANGLES {
            return bad(format!(
                "it has {} triangles; the most is {}",
                self.triangles.len(),
                Self::MAX_TRIANGLES
            ));
        }
        if self.triangles.is_empty() {
            return bad("it has no triangles".into());
        }
        let frame = [self.rect[2] as f32, self.rect[3] as f32];
        for (index, point) in self.points.iter().enumerate() {
            if !(0..2).all(|side| (0.0..=frame[side]).contains(&point[side])) {
                return bad(format!("point {index} is outside its rectangle"));
            }
        }
        let count = self.points.len() as u32;
        for (index, corners) in self.triangles.iter().enumerate() {
            let [a, b, c] = *corners;
            if corners.iter().any(|&corner| corner >= count) || a == b || b == c || c == a {
                return bad(format!("triangle {index} does not name three points"));
            }
        }
        for (index, ring) in self.outline.iter().enumerate() {
            if ring.len() < 3 || ring.iter().any(|&point| point >= count) {
                return bad(format!("outline {index} does not name three points"));
            }
        }
        if self.outline.iter().map(Vec::len).sum::<usize>() > 4 * Self::MAX_POINTS {
            return bad("its outline is too long".into());
        }
        if self.weights.len() != self.points.len() {
            return bad(format!(
                "it has weights for {} of its {} points",
                self.weights.len(),
                self.points.len()
            ));
        }
        for (index, shares) in self.weights.iter().enumerate() {
            if self.bones.is_empty() && shares.is_empty() {
                continue;
            }
            if shares.is_empty() || shares.len() > Self::MAX_WEIGHTS {
                return bad(format!("point {index} must follow 1 to 4 bones"));
            }
            let mut sum = 0.0;
            for (place, &(bone, share)) in shares.iter().enumerate() {
                if bone as usize >= self.bones.len() {
                    return bad(format!("point {index} follows a missing bone, {bone}"));
                }
                if shares[..place].iter().any(|&(other, _)| other == bone) {
                    return bad(format!("point {index} names bone {bone} twice"));
                }
                if !(0.0..=1.0).contains(&share) {
                    return bad(format!("point {index} has a weight outside 0 to 1"));
                }
                sum += f64::from(share);
            }
            if (sum - 1.0).abs() > Self::SUM_TOLERANCE {
                return bad(format!("the weights of point {index} do not add up to 1"));
            }
        }
        Ok(())
    }

    fn validate_bones(&self) -> Result<(), AssetError> {
        let bad = |message: String| Err(error(format!("2D rig: {message}")));
        if self.bones.len() > Self::MAX_BONES {
            return bad(format!(
                "it has {} bones; the most is {}",
                self.bones.len(),
                Self::MAX_BONES
            ));
        }
        let mut names = BTreeMap::new();
        for (index, bone) in self.bones.iter().enumerate() {
            let name = bone.name.as_str();
            if name.trim().is_empty()
                || name.len() > Self::MAX_BONE_NAME
                || name.chars().any(char::is_control)
            {
                return bad(format!("bone {index} needs a name of 1 to 64 bytes"));
            }
            if names.insert(name, index).is_some() {
                return bad(format!("two bones are named \"{name}\""));
            }
            // A bone may stick out of the picture, but not far.
            for end in [bone.from, bone.to] {
                let near =
                    |at: f32, length: u32| (-(length as f32)..=2.0 * length as f32).contains(&at);
                if !near(end[0], self.rect[2]) || !near(end[1], self.rect[3]) {
                    return bad(format!("bone \"{name}\" is too far from its picture"));
                }
            }
            if bone.length() < Self::MIN_BONE {
                return bad(format!("bone \"{name}\" has no length"));
            }
        }
        for bone in &self.bones {
            let mut at = bone;
            let mut steps = 0;
            while let Some(parent) = &at.parent {
                let Some(&index) = names.get(parent.as_str()) else {
                    return bad(format!(
                        "bone \"{}\" is on a missing bone, \"{parent}\"",
                        at.name
                    ));
                };
                at = &self.bones[index];
                steps += 1;
                if steps > self.bones.len() {
                    return bad(format!("bone \"{}\" is on itself", bone.name));
                }
            }
        }
        Ok(())
    }

    /// A rig for a picture's frame with no bones yet: its outline, points
    /// and triangles.
    pub fn from_picture(
        picture: &RigPicture<'_>,
        settings: RigSettings,
    ) -> Result<Self, AssetError> {
        let shape = outline::shape(picture, settings)?;
        let made = triangles::fill(&shape)?;
        let rig = Self {
            picture: picture.size,
            rect: picture.rect,
            settings,
            bones: Vec::new(),
            outline: made.rings,
            weights: vec![Vec::new(); made.points.len()],
            points: (made.points.iter())
                .map(|point| point.map(|side| side as f32))
                .collect(),
            triangles: made.triangles,
        };
        rig.validate()?;
        Ok(rig)
    }

    /// Work out every point's weights from how far each bone is, going
    /// inside the shape, so a hand beside a leg does not follow the leg.
    pub fn set_weights(&mut self) {
        self.weights = weights::from_bones(self);
    }

    pub fn bone_index(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|bone| bone.name == name)
    }

    /// Each bone's parent by index.
    pub fn parents(&self) -> Vec<Option<usize>> {
        let names: HashMap<&str, usize> = (self.bones.iter().enumerate())
            .map(|(index, bone)| (bone.name.as_str(), index))
            .collect();
        (self.bones.iter())
            .map(|bone| names.get(bone.parent.as_deref()?).copied())
            .collect()
    }

    /// Bone indices with every parent before its children, else in order.
    pub fn parents_first(&self) -> Vec<usize> {
        let parents = self.parents();
        let mut placed = vec![false; self.bones.len()];
        let mut order = Vec::with_capacity(self.bones.len());
        while order.len() < self.bones.len() {
            let before = order.len();
            for index in 0..self.bones.len() {
                if !placed[index] && parents[index].is_none_or(|parent| placed[parent]) {
                    placed[index] = true;
                    order.push(index);
                }
            }
            if order.len() == before {
                break;
            }
        }
        order
    }

    /// Remove a bone. Bones on it move to its parent, and points that
    /// followed it follow the parent, else the bone nearest them.
    pub fn remove_bone(&mut self, index: usize) {
        let parent = self.parents()[index];
        let gone = self.bones.remove(index);
        for bone in &mut self.bones {
            if bone.parent.as_deref() == Some(gone.name.as_str()) {
                bone.parent.clone_from(&gone.parent);
            }
        }
        let shift = |bone: usize| (bone - usize::from(bone > index)) as u32;
        for point in 0..self.weights.len() {
            let mut kept: Vec<(u32, f32)> = Vec::new();
            let mut orphaned = 0.0;
            for &(bone, share) in &self.weights[point] {
                match (bone as usize == index, parent) {
                    (true, None) => orphaned += share,
                    (true, Some(parent)) => add_share(&mut kept, shift(parent), share),
                    (false, _) => add_share(&mut kept, shift(bone as usize), share),
                }
            }
            if let Some(nearest) = weights::nearest_bone(self, point, None) {
                if orphaned > 0.0 {
                    add_share(&mut kept, nearest as u32, orphaned);
                }
            }
            let mut kept = (kept.into_iter())
                .map(|(bone, share)| (bone, f64::from(share)))
                .collect();
            self.weights[point] = if self.bones.is_empty() {
                Vec::new()
            } else {
                thousandths(&mut kept)
            };
        }
    }

    /// Rename a bone; false when the name is taken or not allowed.
    pub fn rename_bone(&mut self, index: usize, name: &str) -> bool {
        let taken = self.bone_index(name).is_some_and(|other| other != index);
        if taken
            || name.trim().is_empty()
            || name.len() > Self::MAX_BONE_NAME
            || name.chars().any(char::is_control)
        {
            return false;
        }
        let old = std::mem::replace(&mut self.bones[index].name, name.to_owned());
        for bone in &mut self.bones {
            if bone.parent.as_deref() == Some(old.as_str()) {
                bone.parent = Some(name.to_owned());
            }
        }
        true
    }

    /// The mesh a sprite draws: the built-in Plane's square, 10 by 10 in XZ
    /// facing +Y, with the frame's picture across it. Parts that follow bones
    /// of a higher order come later, so they draw over the rest.
    pub fn to_mesh(&self) -> Result<Mesh, AssetError> {
        self.validate()?;
        let [width, height] = [self.rect[2] as f32, self.rect[3] as f32];
        let vertices: Vec<_> = (self.points.iter())
            .map(|&[x, y]| Vertex {
                position: [(x / width - 0.5) * 10.0, 0.0, (y / height - 0.5) * 10.0],
                normal: [0.0, 1.0, 0.0],
            })
            .collect();
        let texcoords: Vec<_> = (self.points.iter())
            .map(|&[x, y]| [x / width, 1.0 - y / height])
            .collect();
        let order_of = |corners: &[u32; 3]| {
            let mut shares: Vec<(u32, f32)> = Vec::new();
            for &corner in corners {
                for &(bone, share) in &self.weights[corner as usize] {
                    add_share(&mut shares, bone, share);
                }
            }
            let mut best: Option<(u32, f32)> = None;
            for (bone, share) in shares {
                if best.is_none_or(|(held, most)| share > most || (share == most && bone < held)) {
                    best = Some((bone, share));
                }
            }
            best.map_or(0, |(bone, _)| self.bones[bone as usize].order)
        };
        let mut triangles: Vec<_> = (self.triangles.iter())
            .map(|corners| (order_of(corners), corners))
            .collect();
        triangles.sort_by_key(|(order, _)| *order);
        let indices: Vec<u32> = triangles
            .iter()
            .flat_map(|(_, corners)| **corners)
            .collect();
        let tangents = compute_mesh_tangents(&vertices, &indices, &texcoords);
        let bones = !self.bones.is_empty();
        let skin_joints = bones.then(|| {
            (self.weights.iter())
                .map(|shares| {
                    let mut joints = [0; 4];
                    for (slot, &(bone, _)) in joints.iter_mut().zip(shares) {
                        *slot = bone as u16;
                    }
                    joints
                })
                .collect()
        });
        let skin_weights = bones.then(|| {
            (self.weights.iter())
                .map(|shares| {
                    // The shader adds them up as they are.
                    let sum: f32 = shares.iter().map(|&(_, share)| share).sum();
                    let mut weights = [0.0; 4];
                    for (slot, &(_, share)) in weights.iter_mut().zip(shares) {
                        *slot = share / sum;
                    }
                    weights
                })
                .collect()
        });
        Ok(Mesh {
            vertices,
            indices,
            texcoords: Some(texcoords),
            tangents: Some(tangents),
            skin_joints,
            skin_weights,
            colors: None,
            shapes: Vec::new(),
            terrain: false,
        })
    }
}

fn add_share(shares: &mut Vec<(u32, f32)>, bone: u32, share: f32) {
    match shares.iter_mut().find(|(held, _)| *held == bone) {
        Some((_, held)) => *held += share,
        None => shares.push((bone, share)),
    }
}

/// Shares as whole thousandths that add up to exactly 1000, largest first:
/// what a file holds. The remainders go to the largest fractions.
fn thousandths(shares: &mut Vec<(u32, f64)>) -> Vec<(u32, f32)> {
    shares.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    shares.truncate(Rig2d::MAX_WEIGHTS);
    let sum: f64 = shares.iter().map(|&(_, share)| share).sum();
    let mut whole: Vec<(u32, u32, f64)> = (shares.iter())
        .map(|&(bone, share)| {
            let exact = share / sum * 1000.0;
            (bone, exact.floor() as u32, exact - exact.floor())
        })
        .collect();
    let short = 1000
        - whole
            .iter()
            .map(|&(_, part, _)| part)
            .sum::<u32>()
            .min(1000);
    let mut by_rest: Vec<usize> = (0..whole.len()).collect();
    by_rest.sort_by(|&a, &b| whole[b].2.total_cmp(&whole[a].2).then(a.cmp(&b)));
    for index in 0..short as usize {
        let place = by_rest[index % by_rest.len()];
        whole[place].1 += 1;
    }
    whole
        .into_iter()
        .filter(|&(_, part, _)| part > 0)
        .map(|(bone, part, _)| (bone, part as f32 / 1000.0))
        .collect()
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("rig values serialize")
}

fn lines<T: Serialize>(values: &[T]) -> Vec<String> {
    values.iter().map(json).collect()
}

#[cfg(test)]
#[path = "rig2d_tests.rs"]
mod tests;
