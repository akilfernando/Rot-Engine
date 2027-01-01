//! Line Renderer and Trail Renderer: camera-facing ribbons drawn with the
//! particle trail pipeline. A Line Renderer runs through authored points; a
//! Trail Renderer follows where its object has been. Both become
//! [`DrawTrailPoint`]s through [`push_ribbon_system`], with the tangent and fold
//! rule of [`push_path`], which particle trails use.
use crate::component_scene::{Component, ComponentScene, ObjectHierarchy};
use crate::particles::{
    DrawMeshSystem, DrawParticleSystem, DrawTrailPoint, ParticleBlend, ParticleFrame, TrailPicture,
};
use crate::{validate_id, Curve, CurveEase, Gradient, SceneError};
use glam::{DMat4, Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const WHITE: [f32; 4] = [1.0; 4];
const CLEAR_WHITE: [f32; 4] = [1.0, 1.0, 1.0, 0.0];
const DEFAULT_POINTS: [[f32; 3]; 2] = [[0.0; 3], [0.0, 0.0, 1.0]];

/// Ribbons drawn in one scene, lines and trails together, in object order.
pub const MAX_RIBBONS: usize = 256;
/// Widths, in scene units.
pub const WIDTH: std::ops::RangeInclusive<f32> = 0.0..=1_000.0;
/// Values of a width curve, which multiply Start Width.
pub const WIDTH_CURVE: std::ops::RangeInclusive<f64> = 0.0..=1_000.0;
/// Points a ribbon is drawn with beyond its own, for its curve and gradient.
pub const MAX_ADDED_POINTS: usize = 256;
/// Points each round end adds beyond that.
pub const CAP_POINTS: usize = 8;
/// Points added in one bend of a width curve, when they fit.
const EASE_POINTS: usize = 7;
/// How far before a Step's jump the width still holds, along the ribbon.
const STEP_GAP: f64 = 0.001;
/// Scene units one copy of a tiled texture covers.
pub const TILE_LENGTH: std::ops::RangeInclusive<f32> = 0.001..=10_000.0;
/// Texture lengths a second, either way.
pub const SCROLL: std::ops::RangeInclusive<f32> = -1_000.0..=1_000.0;
/// Largest coordinate of a line point, either way.
pub const MAX_COORDINATE: f32 = 1_000_000.0;

/// How a texture lies along a ribbon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureMode {
    /// Once over the whole length.
    #[default]
    Stretch,
    /// Again and again, each copy `tile_length` long.
    Tile,
}

/// How a ribbon's ends look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndCap {
    /// Cut straight at the last point.
    #[default]
    Flat,
    /// A half circle past the last point, as wide as the ribbon there.
    Round,
}

/// The texture a ribbon is drawn with.
#[derive(Clone, Debug, PartialEq)]
pub struct RibbonPicture {
    pub texture: Arc<str>,
    /// It is tiled, it scrolls or its ends meet, so it goes on past its ends.
    pub repeats: bool,
}

/// What a script changes of how a ribbon looks while the game runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RibbonChange {
    /// Multiplies the width all along, round ends included.
    pub width_scale: f32,
    /// Multiplies the colours, alpha included.
    pub color: [f32; 4],
    /// Moves the texture on as Scroll does, in its own lengths.
    pub texture_offset: f64,
}

impl RibbonChange {
    /// Width scales a script can set.
    pub const WIDTH_SCALE: std::ops::RangeInclusive<f32> = 0.0..=1_000.0;
}

impl Default for RibbonChange {
    fn default() -> Self {
        Self {
            width_scale: 1.0,
            color: WHITE,
            texture_offset: 0.0,
        }
    }
}

/// A ribbon through a list of points: a beam, a rope, a path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LineRenderer {
    /// 2 to 256 points, in the object's space unless `use_world_space`.
    #[serde(skip_serializing_if = "is_default_points")]
    pub points: Vec<[f32; 3]>,
    /// The points are world positions and do not move with the object.
    #[serde(skip_serializing_if = "is_false")]
    pub use_world_space: bool,
    /// The last point joins the first. Fewer than three places stay open.
    #[serde(rename = "loop", skip_serializing_if = "is_false")]
    pub looped: bool,
    /// Width at the first point, in scene units.
    #[serde(skip_serializing_if = "is_half")]
    pub start_width: f32,
    /// Width at the last point; between them it follows the distance along.
    #[serde(skip_serializing_if = "is_half")]
    pub end_width: f32,
    #[serde(skip_serializing_if = "is_white")]
    pub start_color: [f32; 4],
    #[serde(skip_serializing_if = "is_white")]
    pub end_color: [f32; 4],
    /// Multiplies `start_width` along the ribbon, 0 to 1, and replaces
    /// `end_width`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width_curve: Option<Curve>,
    /// Colours the ribbon along it, 0 to 1, in place of both colours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gradient: Option<Gradient>,
    /// How the ribbon's two ends look.
    #[serde(skip_serializing_if = "is_flat")]
    pub end_cap: EndCap,
    /// Base Color texture asset ID, shown along the ribbon with its height
    /// across it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    #[serde(skip_serializing_if = "is_stretch")]
    pub texture_mode: TextureMode,
    /// Scene units one copy of the texture covers, with [`TextureMode::Tile`].
    #[serde(skip_serializing_if = "is_one")]
    pub tile_length: f32,
    /// How fast the texture moves away from the start, in its own lengths a
    /// second of game time.
    #[serde(skip_serializing_if = "is_zero")]
    pub scroll: f32,
    #[serde(skip_serializing_if = "is_alpha")]
    pub blend: ParticleBlend,
}

impl Default for LineRenderer {
    fn default() -> Self {
        Self {
            points: DEFAULT_POINTS.to_vec(),
            use_world_space: false,
            looped: false,
            start_width: 0.5,
            end_width: 0.5,
            start_color: WHITE,
            end_color: WHITE,
            width_curve: None,
            gradient: None,
            end_cap: EndCap::Flat,
            texture: None,
            texture_mode: TextureMode::Stretch,
            tile_length: 1.0,
            scroll: 0.0,
            blend: ParticleBlend::Alpha,
        }
    }
}

/// A ribbon left behind a moving object over the last `time` seconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrailRenderer {
    /// How long a point stays on the trail, in seconds.
    #[serde(skip_serializing_if = "is_one")]
    pub time: f32,
    /// Width at the object, in scene units.
    #[serde(skip_serializing_if = "is_half")]
    pub start_width: f32,
    /// Width at the tail.
    #[serde(skip_serializing_if = "is_zero")]
    pub end_width: f32,
    #[serde(skip_serializing_if = "is_white")]
    pub start_color: [f32; 4],
    #[serde(skip_serializing_if = "is_clear_white")]
    pub end_color: [f32; 4],
    /// Multiplies `start_width` along the ribbon, 0 to 1, and replaces
    /// `end_width`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width_curve: Option<Curve>,
    /// Colours the ribbon along it, 0 to 1, in place of both colours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gradient: Option<Gradient>,
    /// How the ribbon's two ends look.
    #[serde(skip_serializing_if = "is_flat")]
    pub end_cap: EndCap,
    /// Base Color texture asset ID, shown along the ribbon with its height
    /// across it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    #[serde(skip_serializing_if = "is_stretch")]
    pub texture_mode: TextureMode,
    /// Scene units one copy of the texture covers, with [`TextureMode::Tile`].
    #[serde(skip_serializing_if = "is_one")]
    pub tile_length: f32,
    /// How fast the texture moves away from the start, in its own lengths a
    /// second of game time.
    #[serde(skip_serializing_if = "is_zero")]
    pub scroll: f32,
    #[serde(skip_serializing_if = "is_alpha")]
    pub blend: ParticleBlend,
    /// New points are added while the object moves. Off, the trail shortens
    /// to nothing.
    #[serde(skip_serializing_if = "is_true")]
    pub emitting: bool,
}

impl Default for TrailRenderer {
    fn default() -> Self {
        Self {
            time: 1.0,
            start_width: 0.5,
            end_width: 0.0,
            start_color: WHITE,
            end_color: CLEAR_WHITE,
            width_curve: None,
            gradient: None,
            end_cap: EndCap::Flat,
            texture: None,
            texture_mode: TextureMode::Stretch,
            tile_length: 1.0,
            scroll: 0.0,
            blend: ParticleBlend::Alpha,
            emitting: true,
        }
    }
}

fn is_default_points(value: &[[f32; 3]]) -> bool {
    value == DEFAULT_POINTS
}
fn is_false(value: &bool) -> bool {
    !*value
}
fn is_true(value: &bool) -> bool {
    *value
}
fn is_half(value: &f32) -> bool {
    *value == 0.5
}
fn is_one(value: &f32) -> bool {
    *value == 1.0
}
fn is_zero(value: &f32) -> bool {
    *value == 0.0
}
fn is_white(value: &[f32; 4]) -> bool {
    *value == WHITE
}
fn is_clear_white(value: &[f32; 4]) -> bool {
    *value == CLEAR_WHITE
}
fn is_flat(value: &EndCap) -> bool {
    *value == EndCap::Flat
}
fn is_stretch(value: &TextureMode) -> bool {
    *value == TextureMode::Stretch
}
fn is_alpha(value: &ParticleBlend) -> bool {
    *value == ParticleBlend::Alpha
}

fn valid_color(color: &[f32; 4]) -> bool {
    color.iter().all(|channel| (0.0..=1.0).contains(channel))
}

fn invalid(kind: &str, id: &str, field: &str) -> SceneError {
    SceneError::Invalid(format!("{kind} {id} has invalid {field}."))
}

/// A point a line can hold: finite and within [`MAX_COORDINATE`].
pub fn valid_point(point: [f32; 3]) -> bool {
    point
        .iter()
        .all(|axis| (-MAX_COORDINATE..=MAX_COORDINATE).contains(axis))
}

/// A width curve: times along the ribbon, values that multiply Start Width.
fn valid_width_curve(curve: &Curve) -> bool {
    curve.validate().is_ok()
        && curve
            .keys
            .iter()
            .all(|key| (0.0..=1.0).contains(&key.time) && WIDTH_CURVE.contains(&key.value))
}

/// What both ribbons share: their width and colour along them, 0 to 1.
struct Style<'a> {
    widths: [f32; 2],
    colors: [[f32; 4]; 2],
    width_curve: Option<&'a Curve>,
    gradient: Option<&'a Gradient>,
}

impl Style<'_> {
    /// The width and colour at `share` of the way along.
    fn at(&self, share: f32) -> (f32, [f32; 4]) {
        let [start, end] = self.widths;
        let width = match self.width_curve {
            Some(curve) => start * curve.evaluate(f64::from(share)) as f32,
            None => start + (end - start) * share,
        };
        let color = match self.gradient {
            Some(gradient) => gradient.evaluate(share),
            None => {
                let [start, end] = self.colors;
                std::array::from_fn(|channel| {
                    start[channel] + (end[channel] - start[channel]) * share
                })
            }
        };
        (width, color)
    }

    /// Points this close to the one before are left out: a thousandth of half
    /// the widest width.
    fn near(&self) -> f32 {
        let [start, end] = self.widths;
        let widest = match self.width_curve {
            Some(curve) => {
                let most = curve.keys.iter().fold(0.0, |most, key| key.value.max(most));
                start * most as f32
            }
            None => start.max(end),
        };
        (widest * 0.5e-3).max(1e-6)
    }

    /// The places along the ribbon, between 0 and 1 and rising, where it needs
    /// a point to show its curve and gradient, however few points it has:
    ///
    /// - each key of the width curve and each stop of the gradient;
    /// - just before a key that a Step leads to, so the width jumps there;
    /// - up to [`EASE_POINTS`] evenly between two keys with an ease that bends.
    ///
    /// At most [`MAX_ADDED_POINTS`]: keys, steps and stops always fit, and a
    /// curve with many bends gets fewer points for each. None without a curve
    /// or a gradient.
    fn cuts(&self) -> Vec<f32> {
        // Never before the key's own time, where the stretch before it holds.
        let at = |time: f64| {
            let near = time as f32;
            if f64::from(near) < time {
                near.next_up()
            } else {
                near
            }
        };
        let mut cuts = Vec::new();
        let mut bends = Vec::new();
        if let Some(curve) = self.width_curve {
            cuts.extend(curve.keys.iter().map(|key| at(key.time)));
            for pair in curve.keys.windows(2) {
                let (from, to) = (pair[0], pair[1]);
                match from.ease {
                    CurveEase::Linear => {}
                    CurveEase::Step => {
                        let gap = ((to.time - from.time) * 0.5).min(STEP_GAP);
                        cuts.push((to.time - gap) as f32);
                    }
                    CurveEase::EaseIn | CurveEase::EaseOut | CurveEase::Smooth => {
                        bends.push((from.time, to.time));
                    }
                }
            }
        }
        if let Some(gradient) = self.gradient {
            cuts.extend(gradient.colors.iter().map(|stop| stop.time));
            cuts.extend(gradient.alphas.iter().map(|stop| stop.time));
        }
        if !bends.is_empty() {
            let each = ((MAX_ADDED_POINTS - cuts.len()) / bends.len()).min(EASE_POINTS);
            for (from, to) in bends {
                cuts.extend(
                    (1..=each)
                        .map(|step| (from + (to - from) * step as f64 / (each + 1) as f64) as f32),
                );
            }
        }
        cuts.retain(|cut| *cut > 0.0 && *cut < 1.0);
        cuts.sort_by(f32::total_cmp);
        cuts.dedup();
        cuts
    }

    /// Styles `points`, which lie at rising `shares` along the ribbon, and adds
    /// one at each of `cuts` that falls between two of them.
    fn apply(&self, shares: &[f32], cuts: &[f32], points: &mut Vec<RibbonPoint>) {
        let styled = |position, along, share, part| {
            let (width, color) = self.at(share);
            RibbonPoint {
                position,
                half_width: width * 0.5,
                fade: 1.0,
                color,
                part,
                along,
            }
        };
        if cuts.is_empty() {
            for (point, &share) in points.iter_mut().zip(shares) {
                *point = styled(point.position, point.along, share, point.part);
            }
            return;
        }
        let mut detailed = Vec::with_capacity(points.len() + cuts.len());
        let mut cuts = cuts.iter().copied().peekable();
        for (index, (point, &share)) in points.iter().zip(shares).enumerate() {
            if let Some(before) = index.checked_sub(1) {
                let (from, start) = (points[before], shares[before]);
                while let Some(cut) = cuts.next_if(|cut| *cut < share) {
                    if cut > start {
                        let between = (cut - start) / (share - start);
                        let position = from.position.lerp(point.position, between);
                        let along = from.along + (point.along - from.along) * between;
                        let part = RibbonPart::Between(between);
                        detailed.push(styled(position, along, cut, part));
                    }
                }
            }
            detailed.push(styled(point.position, point.along, share, point.part));
        }
        *points = detailed;
    }
}

impl LineRenderer {
    /// Points a line holds.
    pub const POINTS: std::ops::RangeInclusive<usize> = 2..=256;

    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid = |field| invalid("Line Renderer", id, field);
        if !Self::POINTS.contains(&self.points.len())
            || !self.points.iter().all(|&point| valid_point(point))
        {
            return Err(invalid("points"));
        }
        if !WIDTH.contains(&self.start_width) {
            return Err(invalid("start width"));
        }
        if !WIDTH.contains(&self.end_width) {
            return Err(invalid("end width"));
        }
        if !valid_color(&self.start_color) {
            return Err(invalid("start color"));
        }
        if !valid_color(&self.end_color) {
            return Err(invalid("end color"));
        }
        if !self.width_curve.as_ref().is_none_or(valid_width_curve) {
            return Err(invalid("width curve"));
        }
        if let Some(gradient) = &self.gradient {
            gradient.validate()?;
        }
        if let Some(texture) = &self.texture {
            validate_id(texture)?;
        }
        if !TILE_LENGTH.contains(&self.tile_length) {
            return Err(invalid("tile length"));
        }
        if !SCROLL.contains(&self.scroll) {
            return Err(invalid("scroll"));
        }
        Ok(())
    }

    fn style(&self, width_scale: f32) -> Style<'_> {
        Style {
            widths: [self.start_width, self.end_width].map(|width| width * width_scale),
            colors: [self.start_color, self.end_color],
            width_curve: self.width_curve.as_ref(),
            gradient: self.gradient.as_ref(),
        }
    }

    /// The texture this ribbon shows. It changes only with the settings, so
    /// callers keep it.
    pub fn picture(&self) -> Option<RibbonPicture> {
        self.texture.as_deref().map(|texture| RibbonPicture {
            texture: texture.into(),
            repeats: self.texture_mode == TextureMode::Tile || self.scroll != 0.0 || self.looped,
        })
    }

    /// Where the ribbon gets points between its own, for its curve and
    /// gradient. It changes only with the settings, so callers keep it.
    pub fn cuts(&self) -> Vec<f32> {
        self.style(1.0).cuts()
    }

    /// The ribbon through `points` (the authored ones, or a script's), placed
    /// with the object's world matrix unless the line is in world space. Width
    /// and colour follow the distance along the line. Points closer than a
    /// thousandth of the width to the one before are skipped. `cuts` is
    /// [`Self::cuts`].
    ///
    /// A loop ends where it starts, and the way back counts as its length. A
    /// tiled texture then shows a whole number of copies, the nearest to
    /// `tile_length`, so they meet at the seam.
    pub fn ribbon(
        &self,
        points: &[[f32; 3]],
        world: Mat4,
        cuts: &[f32],
        out: &mut Vec<RibbonPoint>,
    ) {
        self.ribbon_with(points, world, cuts, &RibbonChange::default(), out);
    }

    /// [`Self::ribbon`] with the width and colour a script changed.
    pub fn ribbon_with(
        &self,
        points: &[[f32; 3]],
        world: Mat4,
        cuts: &[f32],
        change: &RibbonChange,
        out: &mut Vec<RibbonPoint>,
    ) {
        out.clear();
        let style = self.style(change.width_scale);
        // By the authored widths: a script's scale leaves out no points.
        let near = self.style(1.0).near();
        let mut along = Vec::with_capacity(points.len());
        let mut total = 0.0_f32;
        for &point in points {
            let mut position = Vec3::from_array(point);
            if !self.use_world_space {
                position = world.transform_point3(position);
            }
            if !position.is_finite() {
                out.clear();
                return;
            }
            if let Some(last) = out.last() {
                let step = position.distance(last.position);
                if step <= near {
                    continue;
                }
                total += step;
            }
            along.push(total);
            out.push(RibbonPoint::at(position, 0.0));
        }
        let closed = self.looped && {
            // A last point at the first is the same place twice.
            while out.len() > 1 && out[out.len() - 1].position.distance(out[0].position) <= near {
                out.pop();
                along.pop();
            }
            total = along.last().copied().unwrap_or(0.0);
            out.len() >= 3
        };
        if closed {
            out[0].part = RibbonPart::Seam;
            total += out[out.len() - 1].position.distance(out[0].position);
            along.push(total);
            out.push(out[0]);
        }
        if out.len() < 2 || !total.is_finite() || total <= 0.0 {
            out.clear();
            return;
        }
        let stretch = self.texture_mode == TextureMode::Stretch;
        if self.texture.is_some() {
            // The length of one copy.
            let copy = if stretch {
                total
            } else if closed {
                total / (total / self.tile_length).round().max(1.0)
            } else {
                self.tile_length
            };
            for (point, distance) in out.iter_mut().zip(&along) {
                point.along = distance / copy;
            }
        }
        for distance in &mut along {
            *distance /= total;
        }
        style.apply(&along, cuts, out);
        if self.end_cap == EndCap::Round && !closed {
            round_ends(if stretch { total } else { self.tile_length }, stretch, out);
        }
        tint(change.color, out);
    }
}

impl TrailRenderer {
    /// Trail times, in seconds.
    pub const TIME: std::ops::RangeInclusive<f32> = 0.05..=30.0;
    /// Positions remembered for one trail, the object's own one included.
    pub const POINTS: usize = 64;

    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid = |field| invalid("Trail Renderer", id, field);
        if !Self::TIME.contains(&self.time) {
            return Err(invalid("time"));
        }
        if !WIDTH.contains(&self.start_width) {
            return Err(invalid("start width"));
        }
        if !WIDTH.contains(&self.end_width) {
            return Err(invalid("end width"));
        }
        if !valid_color(&self.start_color) {
            return Err(invalid("start color"));
        }
        if !valid_color(&self.end_color) {
            return Err(invalid("end color"));
        }
        if !self.width_curve.as_ref().is_none_or(valid_width_curve) {
            return Err(invalid("width curve"));
        }
        if let Some(gradient) = &self.gradient {
            gradient.validate()?;
        }
        if let Some(texture) = &self.texture {
            validate_id(texture)?;
        }
        if !TILE_LENGTH.contains(&self.tile_length) {
            return Err(invalid("tile length"));
        }
        if !SCROLL.contains(&self.scroll) {
            return Err(invalid("scroll"));
        }
        Ok(())
    }

    fn style(&self, width_scale: f32) -> Style<'_> {
        Style {
            widths: [self.start_width, self.end_width].map(|width| width * width_scale),
            colors: [self.start_color, self.end_color],
            width_curve: self.width_curve.as_ref(),
            gradient: self.gradient.as_ref(),
        }
    }

    /// The texture this ribbon shows. It changes only with the settings, so
    /// callers keep it.
    pub fn picture(&self) -> Option<RibbonPicture> {
        self.texture.as_deref().map(|texture| RibbonPicture {
            texture: texture.into(),
            repeats: self.texture_mode == TextureMode::Tile || self.scroll != 0.0,
        })
    }

    /// Where the ribbon gets points between its own, for its curve and
    /// gradient. It changes only with the settings, so callers keep it.
    pub fn cuts(&self) -> Vec<f32> {
        self.style(1.0).cuts()
    }

    /// Seconds between remembered positions: two fewer spaces than points,
    /// so the oldest one reaches past `time` and the tail can be placed at it.
    pub fn spacing(&self) -> f64 {
        f64::from(self.time) / (Self::POINTS - 2) as f64
    }

    /// The width and colour of a point `age` seconds old: the start style at
    /// the object, the end style at the tail.
    pub fn style_at(&self, age: f64) -> (f32, [f32; 4]) {
        self.style(1.0).at(self.share(age))
    }

    /// How far along the trail a point `age` seconds old is, 0 to 1.
    fn share(&self, age: f64) -> f32 {
        (age / f64::from(self.time)).clamp(0.0, 1.0) as f32
    }

    /// The ribbon through where the object was, the newest place first.
    /// Places closer than a thousandth of the width to the one before are
    /// skipped. `cuts` is [`Self::cuts`].
    pub fn ribbon(
        &self,
        places: impl IntoIterator<Item = TrailPlace>,
        cuts: &[f32],
        out: &mut Vec<RibbonPoint>,
    ) {
        self.ribbon_with(places, cuts, &RibbonChange::default(), out);
    }

    /// [`Self::ribbon`] with the width and colour a script changed.
    pub fn ribbon_with(
        &self,
        places: impl IntoIterator<Item = TrailPlace>,
        cuts: &[f32],
        change: &RibbonChange,
        out: &mut Vec<RibbonPoint>,
    ) {
        out.clear();
        let style = self.style(change.width_scale);
        // By the authored widths: a script's scale leaves out no points.
        let near = self.style(1.0).near();
        // Only a ribbon with points between its own needs the shares again, and
        // only one with a texture needs to know how far it went.
        let mut shares = Vec::new();
        let textured = self.texture.is_some();
        // How far the object had travelled at the first place and the last.
        let mut first = 0.0;
        let mut travelled = 0.0;
        for place in places {
            let position = place.position;
            if out
                .last()
                .is_some_and(|last| last.position.distance(position) <= near)
            {
                continue;
            }
            if textured {
                if out.is_empty() {
                    first = place.travelled;
                }
                travelled = place.travelled;
            }
            let share = self.share(place.age);
            if !cuts.is_empty() {
                shares.push(share);
            }
            let (width, color) = style.at(share);
            out.push(RibbonPoint {
                half_width: width * 0.5,
                color,
                // The distance from the head; the texture is laid out below.
                ..RibbonPoint::at(position, (first - travelled) as f32)
            });
        }
        if out.len() < 2 {
            out.clear();
            return;
        }
        let (start, length) = match self.texture_mode {
            TextureMode::Stretch => (0.0, (first - travelled) as f32),
            // Copies are counted from where the trail began, whatever part of
            // it is left, so they stay with the ground.
            TextureMode::Tile => {
                let copies = first / f64::from(self.tile_length);
                ((-copies).rem_euclid(1.0) as f32, self.tile_length)
            }
        };
        let length = if length > 0.0 { length } else { 1.0 };
        if textured {
            for point in out.iter_mut() {
                point.along = start + point.along / length;
            }
        }
        if !cuts.is_empty() {
            style.apply(&shares, cuts, out);
        }
        if self.end_cap == EndCap::Round {
            round_ends(length, self.texture_mode == TextureMode::Stretch, out);
        }
        tint(change.color, out);
    }
}

/// Multiplies the colour of every point.
fn tint(color: [f32; 4], points: &mut [RibbonPoint]) {
    if color == WHITE {
        return;
    }
    for point in points {
        point.color = std::array::from_fn(|channel| point.color[channel] * color[channel]);
    }
}

/// Adds [`CAP_POINTS`] past each end of a ribbon that is not a loop, along the
/// way it goes there, as wide as a circle around the end. An end without width
/// gets none. The texture goes on over them, `length` scene units a copy; one
/// that is stretched covers the ends too.
fn round_ends(length: f32, stretch: bool, points: &mut Vec<RibbonPoint>) {
    let path = |point: &&RibbonPoint| point.part == RibbonPart::Path;
    let (first, last) = (points[0], points[points.len() - 1]);
    let (Some(second), Some(before)) = (
        points[1..].iter().find(path).copied(),
        points[..points.len() - 1].iter().rev().find(path).copied(),
    ) else {
        return;
    };
    let (start, end) = (first.half_width, last.half_width);
    let mut copy = length;
    if stretch {
        copy = length + start + end;
        for point in points.iter_mut() {
            point.along = (start + point.along * length) / copy;
        }
    }
    let cap = |end: RibbonPoint, inside: RibbonPoint, side: f32| {
        let out = (end.position - inside.position).normalize_or_zero();
        (1..=CAP_POINTS).map(move |step| {
            let angle = step as f32 / CAP_POINTS as f32 * std::f32::consts::FRAC_PI_2;
            let past = end.half_width * angle.sin();
            RibbonPoint {
                position: end.position + out * past,
                half_width: end.half_width * angle.cos().max(0.0),
                part: RibbonPart::Cap,
                along: end.along + side * past / copy,
                ..end
            }
        })
    };
    let (first, last) = (points[0], points[points.len() - 1]);
    if end > 0.0 {
        points.extend(cap(last, before, 1.0));
    }
    if start > 0.0 {
        points.splice(..0, cap(first, second, -1.0).rev());
    }
}

/// What a [`RibbonPoint`] is to its ribbon.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RibbonPart {
    /// A point of the path.
    #[default]
    Path,
    /// Where a loop starts and ends: its first point and its last.
    Seam,
    /// Added on the straight between two points of the path, this far from the
    /// one to the other. It does not bend the ribbon at either.
    Between(f32),
    /// Added past an end to round it. It goes the way the end does.
    Cap,
}

/// One point of a ribbon before it is drawn, in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RibbonPoint {
    pub position: Vec3,
    pub half_width: f32,
    /// Multiplies the colour's alpha.
    pub fade: f32,
    pub color: [f32; 4],
    pub part: RibbonPart,
    /// Where the texture is here: 0 at one end of a copy, 1 at the other,
    /// and on from there.
    pub along: f32,
}

/// Somewhere a trail's object has been.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrailPlace {
    pub position: Vec3,
    /// Seconds since.
    pub age: f64,
    /// How far the object had travelled then, in scene units.
    pub travelled: f64,
}

impl RibbonPoint {
    /// Whether it is a point of the path and not one that was added.
    fn of_path(&self) -> bool {
        matches!(self.part, RibbonPart::Path | RibbonPart::Seam)
    }

    /// A white point of the path with no width yet.
    fn at(position: Vec3, along: f32) -> Self {
        Self {
            position,
            half_width: 0.0,
            fade: 1.0,
            color: WHITE,
            part: RibbonPart::Path,
            along,
        }
    }
}

/// Appends one ribbon through `points`, two or more, all of the path and none
/// at the same place as the one before. Each point's tangent runs along its
/// neighbours and stays on the side of the one before, so where the path turns
/// back the ribbon folds over instead of swapping its edges. The first point's
/// width is negative, so no ribbon before it joins it. Particle trails and
/// ribbons without options are drawn with this one.
pub fn push_path(points: &[RibbonPoint], out: &mut Vec<DrawTrailPoint>) {
    let count = points.len();
    if count < 2 {
        return;
    }
    let mut last = Vec3::ZERO;
    for (index, point) in points.iter().enumerate() {
        let before = index.checked_sub(1).map(|before| points[before].position);
        let after = points.get(index + 1).map(|after| after.position);
        last = path_tangent(before, point.position, after, last);
        out.push(drawn(point, index == 0, last));
    }
}

fn drawn(point: &RibbonPoint, first: bool, tangent: Vec3) -> DrawTrailPoint {
    DrawTrailPoint {
        position: point.position.to_array(),
        half_width: if first {
            -point.half_width
        } else {
            point.half_width
        },
        tangent: tangent.to_array(),
        fade: point.fade,
        color: point.color,
    }
}

/// Along the neighbours, on the side of `last`, the tangent before.
fn path_tangent(before: Option<Vec3>, position: Vec3, after: Option<Vec3>, last: Vec3) -> Vec3 {
    let along = match (before, after) {
        (Some(before), Some(after)) => before - after,
        (Some(before), None) => before - position,
        (None, Some(after)) => position - after,
        (None, None) => Vec3::ZERO,
    };
    // Where the path doubles back, the neighbours meet: use the step towards
    // the head instead.
    let tangent = along
        .try_normalize()
        .or_else(|| (before? - position).try_normalize())
        .unwrap_or(last);
    if tangent.dot(last) < 0.0 {
        -tangent
    } else {
        tangent
    }
}

/// Halfway between `into` and `out_of`, the ways in and out of a loop's corner.
/// It never points against either, however sharp the corner, so each edge stays
/// on its side all the way round and a texture meets itself at the seam.
/// `front` looks at the plane the loop lies in.
fn loop_tangent(into: Vec3, out_of: Vec3, front: Vec3) -> Vec3 {
    let halfway = into + out_of;
    if halfway.length_squared() > 1e-8 {
        return halfway.normalize();
    }
    // Straight back: across the path.
    let across = front.cross(into).try_normalize();
    across.unwrap_or_else(|| into.any_orthonormal_vector())
}

/// The tangent `share` of the way along a stretch.
fn turned([from, to]: [Vec3; 2], share: f32) -> Vec3 {
    from.lerp(to, share).normalize_or(to)
}

/// Whether an edge of a stretch between two corners of a loop goes back
/// somewhere, seen from the `front`: where the ribbon is too wide for the two
/// corners to share the stretch. `way` is the tangent along it.
fn turns_back(points: &[RibbonPoint], ends: [Vec3; 2], way: Vec3, front: Vec3) -> bool {
    let front = front.reject_from_normalized(way);
    let front = front.normalize_or(way.any_orthonormal_vector());
    let last = points.len() - 1;
    // How far along the stretch a point's one edge is before the other.
    let ahead = |index: usize| {
        let point = &points[index];
        let tangent = match point.part {
            RibbonPart::Between(share) => turned(ends, share),
            _ => ends[usize::from(index == last)],
        };
        let across = tangent.cross(front).normalize_or_zero();
        across.dot(way) * point.half_width
    };
    let mut before = ahead(0);
    (1..=last).any(|index| {
        let here = ahead(index);
        let length = points[index].position.distance(points[index - 1].position);
        let back = (here - before).abs() > length * 1.0001;
        before = here;
        back
    })
}

/// [`push_path`] for a loop, whose first point and last are its seam. Its
/// stretches meet at a shared point where there is room, and elsewhere each
/// keeps its own way and a join of no length fills the corner. Returns which
/// of `points` each drawn one is, when corners were added.
fn push_loop(points: &[RibbonPoint], out: &mut Vec<DrawTrailPoint>) -> Option<Vec<usize>> {
    let corners: Vec<usize> = (0..points.len())
        .filter(|&index| points[index].of_path())
        .collect();
    let count = corners.len() - 1;
    let corner = |at: usize| points[corners[at]].position;
    let ways: Vec<Vec3> = (0..count)
        .map(|at| (corner(at) - corner(at + 1)).normalize_or(Vec3::X))
        .collect();
    let front = (1..count).fold(Vec3::ZERO, |area, at| {
        area + (corner(at) - corner(0)).cross(corner(at + 1) - corner(0))
    });
    let front = front.normalize_or_zero();
    let shared: Vec<Vec3> = (0..count)
        .map(|at| loop_tangent(ways[(at + count - 1) % count], ways[at], front))
        .collect();
    let mut split = vec![false; count];
    let ends = |split: &[bool], at: usize| {
        [at, (at + 1) % count].map(|end| if split[end] { ways[at] } else { shared[end] })
    };
    // A corner that is split gives the stretch beyond it less to share, so
    // that one is looked at again.
    loop {
        let before = split.clone();
        for at in 0..count {
            let stretch = &points[corners[at]..=corners[at + 1]];
            if turns_back(stretch, ends(&split, at), ways[at], front) {
                (split[at], split[(at + 1) % count]) = (true, true);
            }
        }
        if split == before {
            break;
        }
    }
    let mut sources = split.contains(&true).then(Vec::new);
    let first = out.len();
    let mut push = |index: usize, tangent: Vec3| {
        let start = out.len() == first;
        out.push(drawn(&points[index], start, tangent));
        if let Some(sources) = &mut sources {
            sources.push(index);
        }
    };
    for at in 0..count {
        let ends = ends(&split, at);
        if at == 0 || split[at] {
            push(corners[at], ends[0]);
        }
        let stretch = points.iter().enumerate().take(corners[at + 1]);
        for (index, point) in stretch.skip(corners[at] + 1) {
            if let RibbonPart::Between(share) = point.part {
                push(index, turned(ends, share));
            }
        }
        push(corners[at + 1], ends[1]);
    }
    if split[0] {
        push(corners[count], ways[0]);
    }
    sources
}

/// [`push_path`] for a ribbon with points that are not of the path. Those added
/// between two of the path turn evenly from the one's tangent to the other's.
fn push_ribbon(points: &[RibbonPoint], out: &mut Vec<DrawTrailPoint>) {
    let count = points.len();
    if count < 2 {
        return;
    }
    let first = out.len();
    let mut last = Vec3::ZERO;
    // The path's point before this one, and where it is in `points`.
    let mut before: Option<(usize, Vec3)> = None;
    // Where the path starts, past the points that round its end.
    let start = points.iter().position(RibbonPoint::of_path).unwrap_or(0);
    for (index, point) in points.iter().enumerate() {
        let position = point.position;
        out.push(drawn(point, index == 0, Vec3::ZERO));
        if !point.of_path() {
            continue;
        }
        let after = points[index + 1..]
            .iter()
            .find(|point| point.of_path())
            .map(|point| point.position);
        let back = before.map(|(_, position)| position);
        let tangent = path_tangent(back, position, after, last);
        turn(&mut out[first..], points, before, index, last, tangent);
        last = tangent;
        before = Some((index, position));
    }
    // The points that round the ends go as the path does there.
    let end = before.map_or(start, |(index, _)| index);
    let tangents = [out[first + start].tangent, out[first + end].tangent];
    for point in &mut out[first..first + start] {
        point.tangent = tangents[0];
    }
    for point in &mut out[first + end..] {
        point.tangent = tangents[1];
    }
}

/// Gives the point of the path at `index` its `tangent`, and those added since
/// the one `before` it, whose tangent was `last`, a turn from one to the other.
fn turn(
    out: &mut [DrawTrailPoint],
    points: &[RibbonPoint],
    before: Option<(usize, Vec3)>,
    index: usize,
    last: Vec3,
    tangent: Vec3,
) {
    out[index].tangent = tangent.to_array();
    let Some((start, _)) = before else { return };
    for added in start + 1..index {
        if let RibbonPart::Between(share) = points[added].part {
            out[added].tangent = turned([last, tangent], share).to_array();
        }
    }
}

/// Adds a ribbon to `frame` as a system of its own with no particles: one
/// draw in the blended pass, sorted by its middle point. `scrolled` is how far
/// its picture has moved, in the picture's lengths. Fewer than two points add
/// nothing.
pub fn push_ribbon_system(
    frame: &mut ParticleFrame,
    owner_id: Option<Arc<str>>,
    blend: ParticleBlend,
    picture: Option<(&RibbonPicture, f64)>,
    points: &[RibbonPoint],
) -> bool {
    if points.len() < 2 {
        return false;
    }
    let start = frame.trail_points.len();
    let plain = points.iter().all(|point| point.part == RibbonPart::Path);
    let mut sources = None;
    if points[0].part == RibbonPart::Seam {
        sources = push_loop(points, &mut frame.trail_points);
    } else if plain {
        push_path(points, &mut frame.trail_points);
    } else {
        push_ribbon(points, &mut frame.trail_points);
    }
    let trail_picture = picture.map(|(picture, scrolled)| {
        let first = frame.trail_alongs.len();
        let moved = (-scrolled).rem_euclid(1.0) as f32;
        match &sources {
            Some(sources) => frame
                .trail_alongs
                .extend(sources.iter().map(|&index| points[index].along + moved)),
            None => frame
                .trail_alongs
                .extend(points.iter().map(|point| point.along + moved)),
        }
        TrailPicture {
            first,
            // One that a script moved goes on past its ends too.
            repeats: picture.repeats || moved != 0.0,
        }
    });
    let middle = |points: &mut dyn Iterator<Item = &RibbonPoint>| {
        let (sum, count) = points.fold((Vec3::ZERO, 0), |(sum, count), point| {
            (sum + point.position, count + 1)
        });
        sum / count as f32
    };
    let center = if plain {
        middle(&mut points.iter())
    } else {
        // The middle of the path, whatever points are added to it. The end of
        // a loop is its start again.
        let once = points.len() - usize::from(points[0].part == RibbonPart::Seam);
        middle(&mut points[..once].iter().filter(|point| point.of_path()))
    };
    frame.systems.push(DrawParticleSystem {
        owner_id,
        start: frame.particles.len(),
        count: 0,
        center: center.to_array(),
        texture: picture.map(|(picture, _)| Arc::clone(&picture.texture)),
        blend,
        looks: None,
        sheet: false,
        trail: Some(start..frame.trail_points.len()),
        trail_picture,
    });
    true
}

/// The lines a scene shows while it is edited: each enabled Line Renderer
/// on an enabled object, in object order, at most [`MAX_RIBBONS`], placed
/// with `world(owner)`. Trails draw only in Play. None without a line.
pub fn edit_lines(
    scene: &ComponentScene,
    enabled: impl Fn(usize) -> bool,
    world: impl Fn(usize) -> DMat4,
) -> Option<ParticleFrame> {
    let mut frame = ParticleFrame::default();
    let mut points = Vec::new();
    let mut count = 0;
    for (owner, object) in scene.objects.iter().enumerate() {
        if !object
            .components
            .iter()
            .any(|component| matches!(component.kind, Component::LineRenderer(_)))
            || !enabled(owner)
        {
            continue;
        }
        let pose = world(owner).as_mat4();
        for component in &object.components {
            let Component::LineRenderer(line) = &component.kind else {
                continue;
            };
            if !component.enabled {
                continue;
            }
            if count == MAX_RIBBONS {
                return Some(frame);
            }
            count += 1;
            line.ribbon(&line.points, pose, &line.cuts(), &mut points);
            push_ribbon_system(
                &mut frame,
                Some(object.id.as_str().into()),
                line.blend,
                line.picture().as_ref().map(|picture| (picture, 0.0)),
                &points,
            );
        }
    }
    (!frame.systems.is_empty()).then_some(frame)
}

/// [`edit_lines`] at the authored poses, for a view with no poses of its own.
pub fn authored_lines(scene: &ComponentScene) -> Option<ParticleFrame> {
    let has_lines = scene.objects.iter().any(|object| {
        object
            .components
            .iter()
            .any(|component| matches!(component.kind, Component::LineRenderer(_)))
    });
    if !has_lines {
        return None;
    }
    let hierarchy = ObjectHierarchy::build(&scene.objects).ok()?;
    let local: Vec<_> = scene
        .objects
        .iter()
        .map(|object| object.transform.clone())
        .collect();
    let mut world = Vec::new();
    scene
        .resolve_world_matrices_into(&hierarchy, &local, &mut world)
        .ok()?;
    edit_lines(
        scene,
        |owner| hierarchy.effectively_enabled[owner],
        |owner| world[owner],
    )
}

/// Adds `extra`'s systems after `frame`'s, keeping each system's ranges.
pub fn merged(frame: &ParticleFrame, extra: &ParticleFrame) -> ParticleFrame {
    let mut merged = ParticleFrame {
        particles: frame.particles.clone(),
        systems: frame.systems.clone(),
        looks: frame.looks.clone(),
        trail_points: frame.trail_points.clone(),
        trail_alongs: frame.trail_alongs.clone(),
        meshes: frame.meshes.clone(),
        mesh_systems: frame.mesh_systems.clone(),
        gpu: [&frame.gpu[..], &extra.gpu[..]].concat(),
    };
    let (particles, looks, points, alongs, meshes) = (
        merged.particles.len(),
        merged.looks.len(),
        merged.trail_points.len(),
        merged.trail_alongs.len(),
        merged.meshes.len(),
    );
    merged.particles.extend_from_slice(&extra.particles);
    merged.looks.extend_from_slice(&extra.looks);
    merged.trail_points.extend_from_slice(&extra.trail_points);
    merged.trail_alongs.extend_from_slice(&extra.trail_alongs);
    merged.systems.extend(extra.systems.iter().map(|system| {
        DrawParticleSystem {
            start: system.start + particles,
            looks: system.looks.map(|first| first + looks),
            trail: system
                .trail
                .clone()
                .map(|trail| trail.start + points..trail.end + points),
            trail_picture: system.trail_picture.map(|picture| TrailPicture {
                first: picture.first + alongs,
                ..picture
            }),
            ..system.clone()
        }
    }));
    merged.meshes.extend_from_slice(&extra.meshes);
    merged
        .mesh_systems
        .extend(extra.mesh_systems.iter().map(|system| DrawMeshSystem {
            start: system.start + meshes,
            ..system.clone()
        }));
    merged
}

#[cfg(test)]
mod tests;
