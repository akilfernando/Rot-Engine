//! A Canvas in the world: a flat surface of a size in metres that turns with
//! its object, or toward each camera, instead of filling the screen.
//!
//! The scene side says which canvases a frame has, what each holds and where
//! its object is. [`UiWorldCanvas::surface`] is the one place that turns this
//! and a camera into a rectangle in the world, so drawing and the pointer
//! always agree. The renderer draws the surface, and the host paints what is
//! on it with the same code as a Canvas on screen.
use super::{fit::UiFitPlan, UiCanvas, UiDrawPlan, UiFrame, UiOverride};
use crate::component_scene::{
    Component, ComponentScene, ObjectHierarchy, TransformCameraPose, TransformProjection,
};
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Longest side of a canvas, in metres.
pub const MAX_CANVAS_METRES: f32 = 100.0;
/// Most pixels a metre of canvas may ask for.
pub const MAX_PIXELS_PER_METRE: f32 = 8192.0;
/// Farthest Reach, in metres.
pub const MAX_CANVAS_REACH: f32 = 1000.0;
/// The longest side of a canvas's picture, in pixels. A larger canvas is
/// painted at fewer pixels per metre, so all of it is still drawn.
pub const MAX_CANVAS_PIXELS: u32 = 2048;

/// Whether a canvas turns toward the camera that draws it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiFaceCamera {
    /// It turns with its object.
    #[default]
    Off,
    /// It stays upright and turns around the world's up axis.
    Upright,
    /// It lies flat to the picture, as a particle does.
    Full,
}

/// The settings of a Canvas whose Space is World.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiWorldCanvas {
    /// Width and height in metres, before the object's scale.
    pub size: [f32; 2],
    /// How sharp the picture is. It does not change the layout.
    pub pixels_per_metre: f32,
    #[serde(skip_serializing_if = "is_off")]
    pub face_camera: UiFaceCamera,
    /// The back shows the canvas mirrored; off, it shows nothing.
    #[serde(skip_serializing_if = "super::is_false")]
    pub double_sided: bool,
    /// How far from the camera the pointer reaches it, in metres. At 0 it
    /// takes no pointer.
    pub reach: f32,
    /// Bit `n`: a solid collider on layer `n` in front keeps the pointer off.
    #[serde(skip_serializing_if = "blocked_by_all")]
    pub blocked_by: u32,
}

fn is_off(value: &UiFaceCamera) -> bool {
    *value == UiFaceCamera::Off
}

fn blocked_by_all(value: &u32) -> bool {
    *value == u32::MAX
}

impl Default for UiWorldCanvas {
    fn default() -> Self {
        Self {
            size: [1.6, 0.9],
            pixels_per_metre: 400.0,
            face_camera: UiFaceCamera::Off,
            double_sided: false,
            reach: 5.0,
            blocked_by: u32::MAX,
        }
    }
}

/// The camera a canvas is seen by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiWorldView {
    pub eye: DVec3,
    pub forward: DVec3,
    pub right: DVec3,
    pub up: DVec3,
    pub perspective: bool,
}

impl UiWorldView {
    /// From a camera's eye, view direction and up vector.
    pub fn new(eye: DVec3, forward: DVec3, up: DVec3, perspective: bool) -> Option<Self> {
        let forward = forward.try_normalize()?;
        let right = forward.cross(up).try_normalize()?;
        eye.is_finite().then(|| Self {
            eye,
            forward,
            right,
            up: right.cross(forward),
            perspective,
        })
    }

    pub fn from_pose(pose: &TransformCameraPose) -> Option<Self> {
        let vector = |value: [f32; 3]| DVec3::from_array(value.map(f64::from));
        Self::new(
            vector(pose.eye),
            vector(pose.forward),
            vector(pose.up),
            matches!(pose.projection, TransformProjection::Perspective { .. }),
        )
    }
}

/// A canvas as one camera sees it: its centre, and from there to the middle
/// of its right side and of its top side. The two need not be square to each
/// other under an object whose parents are stretched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiWorldSurface {
    pub center: DVec3,
    pub right: DVec3,
    pub up: DVec3,
}

/// Where a ray meets a canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiWorldHit {
    /// Along the ray, in metres.
    pub distance: f64,
    /// 0 to 1 across the canvas from its left, and down it from its top;
    /// outside that when the ray passes beside it.
    pub at: [f64; 2],
    /// The ray came from the side the canvas reads from.
    pub front: bool,
}

impl UiWorldHit {
    pub fn inside(&self) -> bool {
        self.at.iter().all(|value| (0.0..=1.0).contains(value))
    }
}

impl UiWorldSurface {
    /// Out of the side it reads from.
    pub fn normal(&self) -> DVec3 {
        self.right.cross(self.up)
    }

    /// Whether a camera is on the side it reads from.
    pub fn faces(&self, view: &UiWorldView) -> bool {
        let toward = if view.perspective {
            view.eye - self.center
        } else {
            -view.forward
        };
        self.normal().dot(toward) > 0.0
    }

    /// Where a ray meets the canvas's plane in front of its start.
    /// `direction` has length 1.
    pub fn meet(&self, origin: DVec3, direction: DVec3) -> Option<UiWorldHit> {
        let normal = self.normal();
        let slope = normal.dot(direction);
        let distance = normal.dot(self.center - origin) / slope;
        if !distance.is_finite() || distance < 0.0 {
            return None;
        }
        let offset = origin + direction * distance - self.center;
        // `right` and `up` may lean, so solve for both together.
        let (rr, ru, uu) = (
            self.right.dot(self.right),
            self.right.dot(self.up),
            self.up.dot(self.up),
        );
        let (r, u) = (offset.dot(self.right), offset.dot(self.up));
        let scale = rr * uu - ru * ru;
        let across = (r * uu - u * ru) / scale;
        let along = (u * rr - r * ru) / scale;
        (across.is_finite() && along.is_finite()).then_some(UiWorldHit {
            distance,
            at: [(across + 1.0) * 0.5, (1.0 - along) * 0.5],
            front: slope < 0.0,
        })
    }
}

impl UiWorldCanvas {
    pub(crate) fn is_valid(&self) -> bool {
        self.size
            .iter()
            .all(|side| (0.01..=MAX_CANVAS_METRES).contains(side))
            && (1.0..=MAX_PIXELS_PER_METRE).contains(&self.pixels_per_metre)
            && (0.0..=MAX_CANVAS_REACH).contains(&self.reach)
    }

    /// The size of its picture: its size in metres times its pixels per
    /// metre, made smaller as a whole when a side is over
    /// [`MAX_CANVAS_PIXELS`].
    pub fn pixels(&self) -> [u32; 2] {
        let wanted = self.size.map(|side| side * self.pixels_per_metre);
        let shrink = (MAX_CANVAS_PIXELS as f32 / wanted[0].max(wanted[1])).min(1.0);
        wanted.map(|side| ((side * shrink).round() as u32).clamp(1, MAX_CANVAS_PIXELS))
    }

    /// Whether [`Self::pixels`] is smaller than asked for.
    pub fn pixels_limited(&self) -> bool {
        self.size
            .iter()
            .any(|side| side * self.pixels_per_metre > MAX_CANVAS_PIXELS as f32)
    }

    /// Where the canvas is for one camera, from its object's world matrix.
    /// None when it has no area or its object is not at a finite place.
    pub fn surface(&self, object: &DMat4, view: &UiWorldView) -> Option<UiWorldSurface> {
        let half = self.size.map(|side| f64::from(side) * 0.5);
        let (x, y) = (object.x_axis.truncate(), object.y_axis.truncate());
        let (right, up) = match self.face_camera {
            UiFaceCamera::Off => (x, y),
            UiFaceCamera::Full => (view.right * x.length(), view.up * y.length()),
            UiFaceCamera::Upright => {
                // Straight up or down there is no heading; the picture's
                // right is always level enough to stand in for one.
                let right = view
                    .forward
                    .cross(DVec3::Y)
                    .try_normalize()
                    .unwrap_or(view.right);
                (right * x.length(), DVec3::Y * y.length())
            }
        };
        let surface = UiWorldSurface {
            center: object.w_axis.truncate(),
            right: right * half[0],
            up: up * half[1],
        };
        let area = surface.normal().length();
        (surface.center.is_finite() && area.is_finite() && area > 1e-12).then_some(surface)
    }
}

/// Finds what stands between the camera and a canvas, for the pointer.
pub trait UiRayBlocker: std::fmt::Debug + Send + Sync {
    /// Whether a solid collider on one of `layers` meets the ray before
    /// `distance`. A collider that holds the ray's start does not count, so
    /// a first-person player's own body never does.
    fn blocks(&self, origin: DVec3, direction: DVec3, distance: f64, layers: u32) -> bool;
}

/// One canvas of a [`UiWorldPlan`].
#[derive(Clone, Debug)]
pub struct UiWorldEntry {
    /// The canvas object's ID.
    pub object: String,
    /// Its index in the scene that supplied the plan.
    pub owner_index: usize,
    pub sort_order: i32,
    pub settings: UiWorldCanvas,
    /// What is on it: one layer, as a Canvas on screen has.
    pub plan: Arc<UiDrawPlan>,
    pub fit: Option<Arc<UiFitPlan>>,
    /// `plan` both ways, when the canvas is mirrored for a language that
    /// reads from right to left.
    pub mirror: Option<Arc<super::mirror::UiMirror>>,
}

/// Every enabled Canvas in the world, built with the draw plan.
#[derive(Clone, Debug)]
pub struct UiWorldPlan {
    pub canvases: Vec<UiWorldEntry>,
}

impl UiWorldPlan {
    pub(super) fn new(
        scene: &ComponentScene,
        layers: Vec<(&UiCanvas, UiDrawPlan)>,
    ) -> Option<Arc<Self>> {
        let canvases: Vec<_> = layers
            .into_iter()
            .filter_map(|(canvas, plan)| {
                let settings = canvas.world.clone()?;
                let layer = plan.layers.first()?;
                let (object, owner_index) = (layer.canvas.clone(), layer.order);
                let plan = Arc::new(plan);
                Some(UiWorldEntry {
                    object,
                    owner_index,
                    sort_order: canvas.sort_order,
                    settings,
                    fit: UiFitPlan::new(scene, &plan),
                    mirror: super::mirror::UiMirror::new(&plan),
                    plan,
                })
            })
            .collect();
        (!canvases.is_empty()).then(|| Arc::new(Self { canvases }))
    }

    /// This frame's canvases. `effective` is each object's enabled state
    /// now; none uses the authored one.
    pub(crate) fn frame(
        self: &Arc<Self>,
        world: &[DMat4],
        effective: Option<&[bool]>,
        overrides: &Arc<BTreeMap<String, UiOverride>>,
    ) -> Arc<UiWorldFrame> {
        let objects = self
            .canvases
            .iter()
            .map(|canvas| {
                let shown = effective
                    .is_none_or(|mask| mask.get(canvas.owner_index).copied().unwrap_or_default());
                world
                    .get(canvas.owner_index)
                    .copied()
                    .filter(|matrix| shown && matrix.is_finite())
            })
            .collect();
        Arc::new(UiWorldFrame {
            plan: Arc::clone(self),
            objects,
            overrides: Arc::clone(overrides),
            strings: Arc::default(),
            language: Arc::default(),
            right_to_left: false,
            prompts: Arc::default(),
            blocker: None,
        })
    }
}

/// The canvases of a frame, where their objects are and what they show.
#[derive(Clone, Debug)]
pub struct UiWorldFrame {
    pub plan: Arc<UiWorldPlan>,
    /// Each canvas's object in the world; none while it is disabled.
    pub objects: Arc<[Option<DMat4>]>,
    pub overrides: Arc<BTreeMap<String, UiOverride>>,
    pub strings: Arc<BTreeMap<String, String>>,
    pub language: Arc<str>,
    /// The language reads from right to left.
    pub right_to_left: bool,
    pub prompts: Arc<crate::input::ActionPrompts>,
    /// The colliders near a canvas the pointer may reach; none outside Play.
    pub blocker: Option<Arc<dyn UiRayBlocker>>,
}

impl UiWorldFrame {
    /// The canvases of a scene that is being edited, from its objects' world
    /// matrices. None in a scene without one.
    pub fn authored(
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        world: &[DMat4],
    ) -> Option<Arc<Self>> {
        let any = scene.objects.iter().any(|object| {
            object.components.iter().any(|component| {
                matches!(&component.kind, Component::UiCanvas(canvas) if canvas.world.is_some())
            })
        });
        let plan = any.then(|| UiDrawPlan::plans(scene, hierarchy).1)??;
        Some(plan.frame(world, None, &Arc::default()))
    }

    /// Place the canvases of one object again, after it was moved.
    pub fn move_object(&mut self, owner_index: usize, place: &mut dyn FnMut(&mut DMat4)) {
        for (index, canvas) in self.plan.canvases.iter().enumerate() {
            if canvas.owner_index == owner_index {
                if let Some(object) = &mut Arc::make_mut(&mut self.objects)[index] {
                    place(object);
                }
            }
        }
    }

    /// What is on one canvas, as a frame of its own that fills it.
    pub fn ui(&self, canvas: usize) -> UiFrame {
        let entry = &self.plan.canvases[canvas];
        let plan = entry
            .mirror
            .as_ref()
            .map_or(&entry.plan, |mirror| mirror.plan(self.right_to_left));
        UiFrame {
            plan: Arc::clone(plan),
            overrides: Arc::clone(&self.overrides),
            strings: Arc::clone(&self.strings),
            language: Arc::clone(&self.language),
            prompts: Arc::clone(&self.prompts),
            direction: super::mirror::UiDirection {
                right_to_left: self.right_to_left,
                mirror: entry.mirror.clone(),
            },
        }
    }

    /// Each canvas that is drawn, with its object's world matrix.
    pub fn shown(&self) -> impl Iterator<Item = (usize, &UiWorldEntry, &DMat4)> {
        self.plan
            .canvases
            .iter()
            .zip(self.objects.iter())
            .enumerate()
            .filter_map(|(index, (canvas, object))| Some((index, canvas, object.as_ref()?)))
    }

    /// Whether a canvas has a control or a scrolling group.
    pub fn takes_pointer(&self) -> bool {
        self.plan
            .canvases
            .iter()
            .any(|canvas| canvas.takes_pointer())
    }
}

impl UiWorldEntry {
    /// Whether the pointer can do something here: it has a control or a
    /// scrolling group, and a Reach.
    pub fn takes_pointer(&self) -> bool {
        self.settings.reach > 0.0
            && (self.plan.has_buttons
                || self
                    .plan
                    .layers
                    .iter()
                    .any(|layer| layer.rows.iter().any(|row| row.scroll.is_some())))
    }
}

#[cfg(test)]
#[path = "game_ui_world_tests.rs"]
mod tests;
