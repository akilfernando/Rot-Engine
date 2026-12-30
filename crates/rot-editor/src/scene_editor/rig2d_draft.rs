//! The Rig 2D editor's working copy of one rig: what each action does to it,
//! its own Undo and Redo, and a test pose that is never saved.
use rot_assets::rig2d::{Rig2d, RigBone, RigBrush, RigPicture, RigSettings};
use rot_assets::{Texture, TextureFormat};
use rot_scene::sprite::SpriteRenderer;
use std::sync::Arc;

/// Steps Undo keeps.
const HISTORY: usize = 200;

/// A sprite's frame cut out of its texture, at the size the sheet is
/// measured in.
#[derive(Clone)]
pub(super) struct Picture {
    /// The sheet's size, and the frame in it.
    pub(super) sheet: [u32; 2],
    pub(super) rect: [u32; 4],
    /// The frame's pixels.
    pub(super) rgba: Arc<Vec<u8>>,
}

impl Picture {
    /// What the sprite shows; an error a person can act on otherwise.
    pub(super) fn of(sprite: &SpriteRenderer, texture: &Texture) -> Result<Self, String> {
        let readable = matches!(
            texture.format,
            TextureFormat::Rgba8Srgb | TextureFormat::Rgba8Unorm
        );
        let mip = (texture.mips.first())
            .filter(|_| readable)
            .ok_or("A rig needs an uncompressed picture. Set its Compression to None.")?;
        let loaded = [mip.width.max(1), mip.height.max(1)];
        let (sheet, rect) = match sprite.sheet_frame(sprite.frame) {
            Some(cut) => (sprite.sheet_size.map(|side| side.max(1)), cut.rect),
            None => (loaded, grid_rect(sprite, loaded)),
        };
        let [left, top, width, height] = rect;
        if width.max(height) > Rig2d::MAX_FRAME {
            let most = Rig2d::MAX_FRAME;
            return Err(format!(
                "The frame is {width} by {height} pixels; the most is {most} by {most}."
            ));
        }
        // An import may have made the texture smaller than its sheet.
        let along = |at: u32, side: usize| {
            let at = u64::from(at) * u64::from(loaded[side]) / u64::from(sheet[side]);
            (at as usize).min(loaded[side] as usize - 1)
        };
        let columns: Vec<usize> = (0..width).map(|x| along(left + x, 0) * 4).collect();
        let mut rgba = Vec::with_capacity(columns.len() * height as usize * 4);
        for y in 0..height {
            let row = &mip.bytes[along(top + y, 1) * loaded[0] as usize * 4..];
            for &x in &columns {
                rgba.extend_from_slice(&row[x..x + 4]);
            }
        }
        Ok(Self {
            sheet,
            rect,
            rgba: Arc::new(rgba),
        })
    }

    pub(super) fn size(&self) -> [u32; 2] {
        [self.rect[2], self.rect[3]]
    }

    fn mesh(&self, settings: RigSettings) -> Result<Rig2d, String> {
        let [width, height] = self.size();
        let frame = RigPicture {
            size: [width, height],
            rgba: &self.rgba,
            rect: [0, 0, width, height],
        };
        let mut rig = Rig2d::from_picture(&frame, settings).map_err(|error| error.to_string())?;
        (rig.picture, rig.rect) = (self.sheet, self.rect);
        Ok(rig)
    }
}

/// A grid cell in whole pixels.
fn grid_rect(sprite: &SpriteRenderer, sheet: [u32; 2]) -> [u32; 4] {
    let columns = sprite.columns.clamp(1, SpriteRenderer::MAX_CELLS);
    let rows = sprite.rows.clamp(1, SpriteRenderer::MAX_CELLS);
    let cell = sprite.frame.min(columns * rows - 1);
    let part = |cell: u32, count: u32, side: u32| {
        let edge = |cell: u32| (u64::from(side) * u64::from(cell) / u64::from(count)) as u32;
        let start = edge(cell).min(side - 1);
        (start, edge(cell + 1).max(start + 1) - start)
    };
    let (left, width) = part(cell % columns, columns, sheet[0]);
    let (top, height) = part(cell / columns, rows, sheet[1]);
    [left, top, width, height]
}

#[derive(Clone, Debug, PartialEq)]
struct State {
    rig: Rig2d,
    /// For each bone, the bone of the file it was opened from.
    was: Vec<Option<usize>>,
    /// The weights are those worked out from the bones, so they follow a
    /// change of the bones.
    worked_out: bool,
}

/// What a press on the picture took hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Grab {
    /// A new bone from this place, once the pointer moves.
    New([f32; 2]),
    Start(usize),
    Tip(usize),
    /// A whole bone and those on it, last seen at this place.
    Whole(usize, [f32; 2]),
}

pub(super) struct Draft {
    state: Arc<State>,
    undo: Vec<Arc<State>>,
    redo: Vec<Arc<State>>,
    opened: Arc<State>,
    pub(super) picture: Picture,
    pub(super) selected: Option<usize>,
    /// The state before the drag or brush stroke that is going on.
    stroke: Option<Arc<State>>,
    pub(super) grab: Option<Grab>,
    /// How far the test pose turns each bone, in radians, clockwise as seen.
    pub(super) turns: Vec<f32>,
    /// The corners of the triangles in the order they draw, with the state
    /// they are of.
    drawn: Option<(Arc<State>, Arc<Vec<u32>>)>,
}

impl Draft {
    /// Open a rig, or make a mesh for a picture that has none.
    pub(super) fn open(picture: Picture, rig: Option<Rig2d>) -> Result<Self, String> {
        let new = rig.is_none();
        let rig = match rig {
            Some(rig) => rig,
            None => {
                let default = RigSettings::default();
                // A very detailed picture takes a coarser mesh to start with.
                let mut made = picture.mesh(default);
                for detail in (1..default.detail).rev() {
                    if made.is_ok() {
                        break;
                    }
                    made = picture.mesh(RigSettings { detail, ..default });
                }
                made?
            }
        };
        let mut again = rig.clone();
        again.set_weights();
        let state = Arc::new(State {
            was: (0..rig.bones.len()).map(Some).collect(),
            worked_out: again.weights == rig.weights,
            rig,
        });
        let mut opened = state.clone();
        if new {
            // Nothing of it is saved yet.
            Arc::make_mut(&mut opened).rig.points.clear();
        }
        Ok(Self {
            turns: vec![0.0; state.rig.bones.len()],
            state,
            undo: Vec::new(),
            redo: Vec::new(),
            opened,
            picture,
            selected: None,
            stroke: None,
            grab: None,
            drawn: None,
        })
    }

    /// Three points for each triangle, those over the rest last.
    pub(super) fn corners(&mut self) -> Arc<Vec<u32>> {
        if let Some((state, corners)) = &self.drawn {
            if Arc::ptr_eq(state, &self.state) {
                return corners.clone();
            }
        }
        let corners = (self.state.rig.to_mesh())
            .map_or_else(|_| self.state.rig.triangles.concat(), |mesh| mesh.indices);
        let corners = Arc::new(corners);
        self.drawn = Some((self.state.clone(), corners.clone()));
        corners
    }

    pub(super) fn rig(&self) -> &Rig2d {
        &self.state.rig
    }

    pub(super) fn was(&self) -> &[Option<usize>] {
        &self.state.was
    }

    pub(super) fn worked_out(&self) -> bool {
        self.state.worked_out
    }

    /// Whether Apply would write something.
    pub(super) fn changed(&self) -> bool {
        self.state.rig != self.opened.rig
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(super) fn undo(&mut self) {
        self.release();
        if let Some(state) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.state, state));
            self.fit();
        }
    }

    pub(super) fn redo(&mut self) {
        self.release();
        if let Some(state) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.state, state));
            self.fit();
        }
    }

    /// Keep the selection and the test pose inside the bones there are.
    fn fit(&mut self) {
        let count = self.state.rig.bones.len();
        self.selected = self.selected.filter(|&bone| bone < count);
        if self.turns.len() != count {
            self.turns = vec![0.0; count];
        }
    }

    fn record(&mut self, before: Arc<State>) {
        if *before == *self.state {
            return;
        }
        self.redo.clear();
        self.undo.push(before);
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
        self.fit();
    }

    /// One action as one Undo step.
    fn edit(
        &mut self,
        change: impl FnOnce(&mut State) -> Result<(), String>,
    ) -> Result<(), String> {
        self.release();
        let before = self.state.clone();
        let result = change(Arc::make_mut(&mut self.state));
        if result.is_err() {
            self.state = before;
        } else {
            self.record(before);
        }
        result
    }

    /// Make the mesh again from the picture as it is now.
    pub(super) fn make_mesh(&mut self, settings: RigSettings) -> Result<(), String> {
        let mut made = self.picture.mesh(settings)?;
        self.edit(|state| {
            // The bones stay where they are in the picture.
            let old = [state.rig.rect[2] as f32, state.rig.rect[3] as f32];
            let new = [made.rect[2] as f32, made.rect[3] as f32];
            made.bones = std::mem::take(&mut state.rig.bones);
            if old != new {
                for bone in &mut made.bones {
                    for end in [&mut bone.from, &mut bone.to] {
                        *end = [0, 1].map(|side| end[side] / old[side] * new[side]);
                    }
                }
            }
            made.set_weights();
            made.validate().map_err(|error| error.to_string())?;
            state.rig = made;
            state.worked_out = true;
            Ok(())
        })
    }

    /// Whether the picture is of another size than the rig was made for.
    pub(super) fn picture_changed(&self) -> bool {
        let rig = &self.state.rig;
        [rig.rect[2], rig.rect[3]] != self.picture.size()
    }

    pub(super) fn work_out_weights(&mut self) {
        let _ = self.edit(|state| {
            state.rig.set_weights();
            state.worked_out = true;
            Ok(())
        });
    }

    pub(super) fn rename(&mut self, bone: usize, name: &str) -> bool {
        self.edit(|state| {
            if state.rig.rename_bone(bone, name.trim()) {
                Ok(())
            } else {
                Err(String::new())
            }
        })
        .is_ok()
    }

    /// Bones that may carry `bone`: all but itself and those on it.
    pub(super) fn parents_for(&self, bone: usize) -> Vec<usize> {
        let parents = self.state.rig.parents();
        (0..parents.len())
            .filter(|&other| {
                let mut at = Some(other);
                while let Some(index) = at {
                    if index == bone {
                        return false;
                    }
                    at = parents[index];
                }
                true
            })
            .collect()
    }

    pub(super) fn set_parent(&mut self, bone: usize, parent: Option<usize>) {
        if parent.is_some_and(|parent| !self.parents_for(bone).contains(&parent)) {
            return;
        }
        let _ = self.edit(|state| {
            let name = parent.map(|parent| state.rig.bones[parent].name.clone());
            state.rig.bones[bone].parent = name;
            Ok(())
        });
    }

    pub(super) fn set_order(&mut self, bone: usize, order: i32) {
        let _ = self.edit(|state| {
            state.rig.bones[bone].order = order;
            Ok(())
        });
    }

    pub(super) fn remove(&mut self, bone: usize) {
        self.selected = None;
        self.turns.clear();
        let _ = self.edit(|state| {
            state.rig.remove_bone(bone);
            state.was.remove(bone);
            if state.worked_out {
                state.rig.set_weights();
            }
            Ok(())
        });
        self.fit();
    }

    /// Begin a drag or a brush stroke, which Undo takes back whole.
    fn begin(&mut self) {
        self.release();
        self.stroke = Some(self.state.clone());
    }

    /// End what is going on: weights that were worked out are again.
    pub(super) fn release(&mut self) {
        let grab = self.grab.take();
        let Some(before) = self.stroke.take() else {
            return;
        };
        if grab.is_some() && *before != *self.state && self.state.worked_out {
            Arc::make_mut(&mut self.state).rig.set_weights();
        }
        self.record(before);
    }

    /// Take hold of what is within `reach` pixels: a tip, a start, a bone,
    /// or else begin a new bone. `fresh` begins one wherever it is, as from
    /// a joint.
    pub(super) fn press(&mut self, at: [f32; 2], reach: f32, fresh: bool) {
        self.begin();
        let grab = if fresh {
            Grab::New(at)
        } else {
            self.at(at, reach)
        };
        if let Grab::Start(bone) | Grab::Tip(bone) | Grab::Whole(bone, _) = grab {
            self.selected = Some(bone);
        }
        self.grab = Some(grab);
    }

    /// What a press would take hold of. The selected bone comes first.
    pub(super) fn at(&self, at: [f32; 2], reach: f32) -> Grab {
        let bones = &self.state.rig.bones;
        let order = || {
            (self.selected.into_iter())
                .chain((0..bones.len()).rev())
                .filter(|&index| index < bones.len())
        };
        let near = |end: [f32; 2]| apart(end, at) <= reach;
        if let Some(bone) = order().find(|&bone| near(bones[bone].to)) {
            return Grab::Tip(bone);
        }
        if let Some(bone) = order().find(|&bone| near(bones[bone].from)) {
            return Grab::Start(bone);
        }
        let over = |bone: &usize| off_line(bones[*bone].from, bones[*bone].to, at) <= reach;
        match order().find(over) {
            Some(bone) => Grab::Whole(bone, at),
            None => Grab::New(at),
        }
    }

    /// Move what is held to `at`, inside the picture.
    pub(super) fn drag(&mut self, at: [f32; 2], reach: f32) -> Result<(), String> {
        let Some(grab) = self.grab else {
            return Ok(());
        };
        let at = self.inside(at);
        match grab {
            Grab::New(start) => {
                if apart(start, at) < reach.max(1.0) {
                    return Ok(());
                }
                let bone = self.add_bone(start, at, reach)?;
                self.selected = Some(bone);
                self.grab = Some(Grab::Tip(bone));
            }
            Grab::Start(bone) => self.move_bone(bone, Some(at), None),
            Grab::Tip(bone) => self.move_bone(bone, None, Some(at)),
            Grab::Whole(bone, last) => {
                let moved = [at[0] - last[0], at[1] - last[1]];
                self.shift(bone, moved);
                self.grab = Some(Grab::Whole(bone, at));
            }
        }
        Ok(())
    }

    fn inside(&self, at: [f32; 2]) -> [f32; 2] {
        let rect = self.state.rig.rect;
        [0, 1].map(|side| at[side].clamp(0.0, rect[2 + side] as f32))
    }

    /// Add a bone. It hangs from the bone whose tip it starts at or just
    /// beside, else from the selected one.
    fn add_bone(&mut self, from: [f32; 2], to: [f32; 2], reach: f32) -> Result<usize, String> {
        let parent = self.selected;
        let state = Arc::make_mut(&mut self.state);
        let rig = &mut state.rig;
        if rig.bones.len() >= Rig2d::MAX_BONES {
            self.grab = None;
            return Err(format!("A rig has at most {} bones.", Rig2d::MAX_BONES));
        }
        // Wider than what a press takes hold of, so that a bone begun beside
        // a tip still joins it.
        let from = (rig.bones.iter())
            .map(|bone| (bone.to, apart(bone.to, from)))
            .filter(|(_, off)| *off <= 2.0 * reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(from, |(tip, _)| tip);
        let parent = (rig.bones.iter())
            .position(|bone| bone.to == from)
            .or(parent)
            .map(|parent| rig.bones[parent].name.clone());
        let name = (1..)
            .map(|number| format!("Bone {number}"))
            .find(|name| rig.bone_index(name).is_none())
            .expect("a free number");
        rig.bones.push(RigBone {
            name,
            parent,
            from,
            to,
            order: 0,
        });
        state.was.push(None);
        if rig.bones.len() == 1 {
            // Every point follows its only bone.
            rig.set_weights();
        }
        let bone = rig.bones.len() - 1;
        self.fit();
        Ok(bone)
    }

    /// Move a bone's start or tip. Bones on it that start at its tip go
    /// along, and so does the tip it starts at.
    fn move_bone(&mut self, bone: usize, from: Option<[f32; 2]>, to: Option<[f32; 2]>) {
        let parents = self.state.rig.parents();
        let bones = &mut Arc::make_mut(&mut self.state).rig.bones;
        let before = bones.clone();
        if let Some(from) = from {
            let joint = std::mem::replace(&mut bones[bone].from, from);
            if let Some(parent) = parents[bone].filter(|&parent| bones[parent].to == joint) {
                bones[parent].to = from;
                for other in 0..bones.len() {
                    if parents[other] == Some(parent) && bones[other].from == joint {
                        bones[other].from = from;
                    }
                }
            }
        }
        if let Some(to) = to {
            let joint = std::mem::replace(&mut bones[bone].to, to);
            for child in 0..bones.len() {
                if parents[child] == Some(bone) && bones[child].from == joint {
                    bones[child].from = to;
                }
            }
        }
        if bones.iter().any(|bone| bone.length() < Rig2d::MIN_BONE) {
            *bones = before;
        }
    }

    /// Move a bone and every bone on it, as far as they stay in the picture.
    fn shift(&mut self, bone: usize, by: [f32; 2]) {
        let below: Vec<usize> = {
            let not = self.parents_for(bone);
            (0..self.state.rig.bones.len())
                .filter(|index| !not.contains(index))
                .collect()
        };
        let rect = self.state.rig.rect;
        let bones = &mut Arc::make_mut(&mut self.state).rig.bones;
        let by: [f32; 2] = [0, 1].map(|side| {
            let ends =
                || (below.iter()).flat_map(|&bone| [bones[bone].from[side], bones[bone].to[side]]);
            let least = ends().fold(f32::INFINITY, f32::min);
            let most = ends().fold(f32::NEG_INFINITY, f32::max);
            let room = [(-least).min(0.0), (rect[2 + side] as f32 - most).max(0.0)];
            by[side].clamp(room[0], room[1])
        });
        for index in below {
            let bone = &mut bones[index];
            for end in [&mut bone.from, &mut bone.to] {
                *end = [end[0] + by[0], end[1] + by[1]];
            }
        }
    }

    /// Press the brush, as part of the stroke that is going on.
    pub(super) fn paint(&mut self, brush: &RigBrush) {
        if self.stroke.is_none() {
            self.begin();
        }
        let mut rig = self.state.rig.clone();
        if rig.paint_weights(brush) {
            let state = Arc::make_mut(&mut self.state);
            state.rig = rig;
            state.worked_out = false;
        }
    }

    /// In the test pose, take hold of the bone nearest within `reach`.
    pub(super) fn press_pose(&mut self, at: [f32; 2], reach: f32) {
        let posed = self.posed_bones();
        self.selected = (0..posed.len())
            .map(|bone| (bone, off_line(posed[bone].0, posed[bone].1, at)))
            .filter(|(_, off)| *off <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(bone, _)| bone);
    }

    /// Turn the held bone so that it points at `at`.
    pub(super) fn drag_pose(&mut self, at: [f32; 2]) {
        let Some(bone) = self.selected else {
            return;
        };
        let (from, to) = self.posed_bones()[bone];
        let angle = |to: [f32; 2]| (to[1] - from[1]).atan2(to[0] - from[0]);
        if apart(from, at) > 0.01 {
            let turn = self.turns[bone] + angle(at) - angle(to);
            self.turns[bone] = (turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
        }
    }

    /// Each bone's start and tip in the test pose.
    pub(super) fn posed_bones(&self) -> Vec<([f32; 2], [f32; 2])> {
        let bones = &self.state.rig.bones;
        (self.pose().iter().zip(bones))
            .map(|(turn, bone)| (turn.apply(bone.from), turn.apply(bone.to)))
            .collect()
    }

    /// Every point in the test pose.
    pub(super) fn posed_points(&self) -> Vec<[f32; 2]> {
        let rig = &self.state.rig;
        if self.turns.iter().all(|turn| *turn == 0.0) {
            return rig.points.clone();
        }
        let pose = self.pose();
        (rig.points.iter().zip(&rig.weights))
            .map(|(&point, shares)| {
                let mut at = [0.0; 2];
                for &(bone, share) in shares {
                    let turned = pose[bone as usize].apply(point);
                    at = [at[0] + turned[0] * share, at[1] + turned[1] * share];
                }
                at
            })
            .collect()
    }

    fn pose(&self) -> Vec<Turn> {
        let rig = &self.state.rig;
        let parents = rig.parents();
        let mut pose = vec![Turn::NONE; rig.bones.len()];
        for bone in rig.parents_first() {
            let own = Turn::about(rig.bones[bone].from, self.turns[bone]);
            pose[bone] = match parents[bone] {
                Some(parent) => pose[parent].after(&own),
                None => own,
            };
        }
        pose
    }
}

/// A turn and a move of the picture's plane.
#[derive(Clone, Copy)]
struct Turn {
    cos: f32,
    sin: f32,
    by: [f32; 2],
}

impl Turn {
    const NONE: Self = Self {
        cos: 1.0,
        sin: 0.0,
        by: [0.0; 2],
    };

    fn about(center: [f32; 2], angle: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        let turned = Self {
            cos,
            sin,
            by: [0.0; 2],
        }
        .apply(center);
        Self {
            cos,
            sin,
            by: [center[0] - turned[0], center[1] - turned[1]],
        }
    }

    fn apply(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [
            x * self.cos - y * self.sin + self.by[0],
            x * self.sin + y * self.cos + self.by[1],
        ]
    }

    /// First `first`, then this.
    fn after(&self, first: &Self) -> Self {
        Self {
            cos: self.cos * first.cos - self.sin * first.sin,
            sin: self.sin * first.cos + self.cos * first.sin,
            by: self.apply(first.by),
        }
    }
}

fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// How far `at` is from the line between two places.
fn off_line(from: [f32; 2], to: [f32; 2], at: [f32; 2]) -> f32 {
    let along = [to[0] - from[0], to[1] - from[1]];
    let square = along[0] * along[0] + along[1] * along[1];
    let part = if square > 0.0 {
        (((at[0] - from[0]) * along[0] + (at[1] - from[1]) * along[1]) / square).clamp(0.0, 1.0)
    } else {
        0.0
    };
    apart([from[0] + along[0] * part, from[1] + along[1] * part], at)
}

#[cfg(test)]
#[path = "rig2d_draft_tests.rs"]
mod tests;
