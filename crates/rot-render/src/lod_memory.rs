//! What each view remembers of the levels of detail it shows.
//!
//! Without a memory an object at the edge of two levels changes with every
//! small move of the camera. A view with one keeps the level an object shows
//! until its height on screen is [`MARGIN`](crate::mesh_lod::MARGIN) past
//! the level's Screen Height. The level for the height alone is taken at
//! once on first sight, a camera cut, a jump of the camera or the object and
//! a change of LOD bias.
//!
//! In Play a renderer with Cross-Fade on changes over [`SECONDS`] of game
//! time (`lod_fade`), so a paused game holds a fade as it is. An object that
//! turns back while it fades fades back from where it was.
//!
//! The memory lives in the window's egui context, one [`Slot`] for each
//! camera a view draws, and holds only the rows that camera drew last time.
//! A slot not drawn in the previous pass is dropped. Captures, thumbnails
//! and previews ask for no memory, so equal scenes give equal images.
use crate::{
    lod_fade::{Refusal, Share, SECONDS},
    mesh_lod::{Choice, Leaving, Wanted},
    post_motion::continues,
    post_velocity::{hash_id, JUMP_METRES_PER_TICK},
    DrawScene, NavigationOptions, ViewKey,
};
use eframe::egui;
use glam::{Mat4, Vec3};
use rot_scene::post_effects::MOTION_BLUR_TICK_SECONDS;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// How a view changes an object from one level of detail to another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LodSwitching {
    /// Each frame takes the level for the object's height on screen, with no
    /// memory. For images drawn once: captures, thumbnails and previews.
    #[default]
    Plain,
    /// The view keeps the level it shows until the object is well past the
    /// level's Screen Height. For the Scene view and a stopped Game view.
    Steady,
    /// As `Steady`, in game time: renderers with Cross-Fade on fade to the
    /// new level, and time going backwards or a long step takes the right
    /// level at once. For a Game view in Play.
    Play,
}

/// Which of a view's cameras draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Place {
    /// The view's own camera, whichever is active.
    #[default]
    Main,
    /// A camera with a rectangle of its own on the screen.
    Region(u64),
    /// A camera that draws to a render texture.
    Texture(u64),
}

/// An object's height on screen changing by more than this factor from one
/// drawn frame to the next is a jump.
const JUMP_HEIGHT: f32 = 1.25;

/// So is a move of the object against the camera by more than this share of
/// the distance between them.
const JUMP_SHARE: f32 = 0.25;

/// A change of active camera is no cut when the new one starts where the old
/// one was, as a blend does.
const BLEND_START_METRES: f32 = 0.25;
const BLEND_START_TURN: f32 = 0.05;

/// A Mesh Renderer's identity from one frame to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    object: u64,
    /// Renderers with levels on the same object before this one.
    occurrence: u32,
}

#[derive(Clone, Copy, Debug)]
struct Row {
    key: Key,
    shown: u32,
    levels: u32,
    height: Option<f32>,
    /// From the camera to the object.
    offset: Vec3,
    /// Inside the view, not only casting into it.
    seen: bool,
    fade: Option<Fade>,
}

/// Seconds that adding up game time can be out by.
const ROUNDING: f32 = 0.001;

/// A change of level under way: `Row::shown` is the level arrived at.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade {
    from: u32,
    /// Game time when it began.
    start: f32,
    /// It turned back, so the two levels' pixels are swapped.
    swapped: bool,
}

/// The camera a slot drew last.
#[derive(Clone, Copy, Debug)]
struct Shot {
    scene: u64,
    epoch: u64,
    camera: u64,
    view_projection: Mat4,
    /// The eye, none for an orthographic camera.
    eye: Option<Vec3>,
    time: f32,
    bias: f32,
}

impl Shot {
    /// Whether what `self` showed still stands in `next`.
    fn leads_to(&self, next: &Self, switching: LodSwitching) -> bool {
        if self.scene != next.scene
            || self.epoch != next.epoch
            || self.bias != next.bias
            || self.eye.is_some() != next.eye.is_some()
        {
            return false;
        }
        let step = next.time - self.time;
        let in_play = switching == LodSwitching::Play;
        if in_play && !continues(step) {
            return false;
        }
        let ticks = if in_play {
            (step / MOTION_BLUR_TICK_SECONDS).round().max(1.0)
        } else {
            1.0
        };
        let moved = match (self.eye, next.eye) {
            (Some(before), Some(now)) => before.distance(now),
            _ => 0.0,
        };
        // Also false for a pose that is not a number.
        let near = moved <= JUMP_METRES_PER_TICK * ticks;
        near && (self.camera == next.camera || moved <= BLEND_START_METRES && self.looks_like(next))
    }

    /// Whether both look the same way through the same lens.
    fn looks_like(&self, next: &Self) -> bool {
        (0..3).all(|column| {
            let (a, b) = (
                self.view_projection.col(column),
                next.view_projection.col(column),
            );
            (a - b).abs().max_element() <= BLEND_START_TURN * a.abs().max_element().max(1.0)
        })
    }
}

/// What one camera of one view showed the last time it drew.
struct Slot {
    view: ViewKey,
    place: Place,
    viewport: egui::ViewportId,
    pass: u64,
    shot: Shot,
    rows: Vec<Row>,
    refusal: Refusal,
}

type Slots = Arc<Mutex<Vec<Slot>>>;

fn slots(context: &egui::Context) -> Slots {
    context.data_mut(|data| {
        data.get_temp_mut_or_default::<Slots>(egui::Id::unique("rot-lod-memory"))
            .clone()
    })
}

/// The memory of the camera being drawn: taken from its slot by [`begin`],
/// asked once for each Mesh Renderer with levels, and put back by
/// [`View::finish`].
pub(crate) struct View {
    slots: Slots,
    view: ViewKey,
    place: Place,
    viewport: egui::ViewportId,
    pass: u64,
    shot: Shot,
    /// The shot before, when what it showed still stands.
    before: Option<Shot>,
    /// Whether changes may fade in this view.
    fades: bool,
    /// Told when the renderer could not draw this frame's fades.
    pub refusal: Refusal,
    prior: Vec<Row>,
    rows: Mutex<Vec<Row>>,
}

/// The memory for the view `draw` is about to build, or none when it keeps
/// none or draws nothing with levels.
pub(crate) fn begin(
    context: &egui::Context,
    navigation: &NavigationOptions,
    draw: &DrawScene<'_>,
    view_projection: Mat4,
    camera_eye_mode: [f32; 4],
) -> Option<View> {
    if navigation.lod_switching == LodSwitching::Plain
        || draw.lod_rows.is_none_or(rot_scene::MeshLodRows::is_empty)
    {
        return None;
    }
    let shot = Shot {
        scene: hash_id(&draw.scene.id),
        epoch: navigation.view_content_epoch,
        camera: draw.camera_key,
        view_projection,
        eye: (camera_eye_mode[3] > 0.5).then(|| Vec3::from_slice(&camera_eye_mode[..3])),
        time: crate::material_shader::view_time(navigation.shader_time, draw.shader_time),
        bias: draw.lod_bias,
    };
    let slots = slots(context);
    let viewport = context.viewport_id();
    let pass = context.cumulative_pass_nr();
    let mut prior = Vec::new();
    let mut before = None;
    {
        let mut slots = slots.lock().expect("LOD memory");
        // A view closed, moved to another window or not drawn in the last
        // pass starts again.
        slots.retain(|slot| {
            if slot.viewport == viewport {
                slot.pass + 1 >= pass
            } else {
                slot.view != navigation.view_key
            }
        });
        if let Some(index) = slots
            .iter()
            .position(|slot| slot.view == navigation.view_key && slot.place == draw.lod_place)
        {
            let slot = slots.swap_remove(index);
            if slot.shot.leads_to(&shot, navigation.lod_switching) {
                prior = slot.rows;
                before = Some(slot.shot);
                // The renderer drew the levels arrived at alone.
                if slot.refusal.is_refused() {
                    for row in &mut prior {
                        row.fade = None;
                    }
                }
            }
        }
    }
    Some(View {
        slots,
        view: navigation.view_key,
        place: draw.lod_place,
        viewport,
        pass,
        shot,
        before,
        fades: navigation.lod_switching == LodSwitching::Play,
        refusal: Refusal::default(),
        rows: Mutex::new(Vec::with_capacity(prior.len())),
        prior,
    })
}

impl View {
    /// Whether a change of level may fade in this view.
    pub fn fades(&self) -> bool {
        self.fades
    }

    /// What a row that showed `row` shows now: its level, and the fade to it.
    fn next(&self, row: &Row, wanted: &Wanted, may_fade: bool) -> (u32, Option<Fade>) {
        let now = self.shot.time;
        let fade = row
            .fade
            .filter(|fade| self.fades && row.seen && now - fade.start < SECONDS - ROUNDING);
        if (wanted.kept[0]..=wanted.kept[1]).contains(&(row.shown as usize)) {
            return (row.shown, fade);
        }
        let target = wanted.level as u32;
        let before = self.before.unwrap_or(self.shot);
        // The same moment drawn again.
        if now == before.time
            && self.shot.view_projection == before.view_projection
            && row.height == wanted.height
        {
            return (row.shown, fade);
        }
        // While time stands still nothing can fade.
        if !(self.fades && may_fade && row.seen && now > before.time) {
            return (target, None);
        }
        match fade {
            None => (
                target,
                Some(Fade {
                    from: row.shown,
                    start: before.time,
                    swapped: false,
                }),
            ),
            Some(fade) if fade.from == target => (
                target,
                Some(Fade {
                    from: row.shown,
                    start: now - (SECONDS - (now - fade.start)),
                    swapped: !fade.swapped,
                }),
            ),
            // A third level waits for the fade under way to end.
            Some(_) => (row.shown, fade),
        }
    }

    /// Reads and writes the rows while the draw groups are built.
    pub fn tracker<'v, 'a>(&'v self) -> Tracker<'v, 'a> {
        Tracker {
            view: self,
            rows: self.rows.lock().expect("LOD rows"),
            cursor: 0,
            by_key: None,
            last: None,
        }
    }

    /// Keeps what this frame showed for the next one.
    pub fn finish(self) {
        let rows = self.rows.into_inner().expect("LOD rows");
        self.slots.lock().expect("LOD memory").push(Slot {
            view: self.view,
            place: self.place,
            viewport: self.viewport,
            pass: self.pass,
            shot: self.shot,
            rows,
            refusal: self.refusal,
        });
    }
}

pub(crate) struct Tracker<'v, 'a> {
    view: &'v View,
    rows: std::sync::MutexGuard<'v, Vec<Row>>,
    /// Where the next row was last time, when the order has not changed.
    cursor: usize,
    /// The rows of last time by key, made once the order has.
    by_key: Option<HashMap<Key, usize>>,
    last: Option<(&'a str, u32)>,
}

impl<'a> Tracker<'_, 'a> {
    /// The level object `id` at `position` shows this frame, and the one it
    /// fades from when it `may_fade`. Remembered unless [`Self::forget`]
    /// follows.
    pub fn choose(
        &mut self,
        id: &'a str,
        position: Vec3,
        wanted: Wanted,
        may_fade: bool,
    ) -> Choice {
        let occurrence = match self.last {
            Some((last, count)) if last == id => count + 1,
            _ => 0,
        };
        self.last = Some((id, occurrence));
        let key = Key {
            object: hash_id(id),
            occurrence,
        };
        let offset = self.view.shot.eye.map_or(Vec3::ZERO, |eye| position - eye);
        let levels = wanted.levels as u32;
        let (shown, fade) = self
            .prior(key)
            .filter(|row| row.levels == levels && !jumped(row, wanted.height, offset))
            .map_or((wanted.level as u32, None), |row| {
                let fade = row.fade.filter(|_| may_fade);
                self.view.next(&Row { fade, ..row }, &wanted, may_fade)
            });
        self.rows.push(Row {
            key,
            shown,
            levels,
            height: wanted.height,
            offset,
            seen: true,
            fade,
        });
        Choice {
            level: shown as usize,
            leaving: fade.map(|fade| {
                let progress = (self.view.shot.time - fade.start) / SECONDS;
                Leaving {
                    level: fade.from as usize,
                    arriving: Share::arriving(progress, fade.swapped),
                }
            }),
        }
    }

    /// The row just chosen only casts a shadow into the view: whatever it
    /// was changing to is what it shows.
    pub fn unseen(&mut self) {
        if let Some(row) = self.rows.last_mut() {
            row.seen = false;
            row.fade = None;
        }
    }

    /// Drops the row just chosen: the view neither draws the object nor
    /// casts its shadow.
    pub fn forget(&mut self) {
        self.rows.pop();
    }

    fn prior(&mut self, key: Key) -> Option<Row> {
        let prior = &self.view.prior;
        if prior.get(self.cursor).is_none_or(|row| row.key != key) {
            let by_key = self.by_key.get_or_insert_with(|| {
                prior
                    .iter()
                    .enumerate()
                    .map(|(index, row)| (row.key, index))
                    .collect()
            });
            self.cursor = *by_key.get(&key)?;
        }
        let row = prior.get(self.cursor).copied();
        self.cursor += 1;
        row
    }
}

/// Whether an object is somewhere else than its last frame leads to.
fn jumped(row: &Row, height: Option<f32>, offset: Vec3) -> bool {
    let resized = match (row.height, height) {
        (Some(before), Some(now)) => now > before * JUMP_HEIGHT || before > now * JUMP_HEIGHT,
        // Reaching or leaving the near plane is the finest level anyway.
        _ => false,
    };
    let reach = JUMP_SHARE * row.offset.length().min(offset.length());
    resized || row.offset.distance(offset) > reach
}

#[cfg(test)]
mod tests;
