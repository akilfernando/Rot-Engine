//! Transient translation gestures and the window-owned geometry/light clipboard.
//! Authored transactions stay in Session; no pointer frame enters undo history.
#[cfg(test)]
use crate::strings::Text;
use eframe::egui;
use rot_scene::Transform;
#[cfg(test)]
use rot_scene::{Ambient, Light, Lighting, Object, OpaqueMaterial, Scene, Session};
#[cfg(test)]
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
#[cfg(test)]
use transform_gizmo_egui::math::{DMat4, DVec3, Transform as GizmoTransform};
use transform_gizmo_egui::{
    math::{DMat3, DQuat},
    prelude::*,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tool {
    #[default]
    Translate,
    Rotate,
    Scale,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Pivot {
    Individual,
    #[default]
    Center,
    Active,
}
fn rotation(t: &Transform) -> DQuat {
    let [x, y, z] = t.rotation.map(f64::from);
    DQuat::from_rotation_z(z) * DQuat::from_rotation_y(y) * DQuat::from_rotation_x(x)
}
pub(super) fn nearby_euler(q: DQuat, original: [f32; 3]) -> [f64; 3] {
    let old = Transform {
        rotation: original,
        ..Default::default()
    };
    if q.dot(rotation(&old)).abs() >= 1.0 - 1e-12 {
        return original.map(f64::from);
    }
    let m = DMat3::from_quat(q.normalize());
    let y = (-m.x_axis.z).clamp(-1.0, 1.0).asin();
    let (x, z) = if y.cos().abs() > 1e-7 {
        (m.y_axis.z.atan2(m.z_axis.z), m.x_axis.y.atan2(m.x_axis.x))
    } else {
        let x = f64::from(original[0]);
        (x, (-m.y_axis.x).atan2(m.y_axis.y) + y.signum() * x)
    };
    let close = |v: f64, reference: f32| {
        v + std::f64::consts::TAU * ((f64::from(reference) - v) / std::f64::consts::TAU).round()
    };
    [
        [x, y, z],
        [
            x + std::f64::consts::PI,
            std::f64::consts::PI - y,
            z + std::f64::consts::PI,
        ],
    ]
    .into_iter()
    .map(|angles| std::array::from_fn(|i| close(angles[i], original[i])))
    .min_by(|a: &[f64; 3], b: &[f64; 3]| {
        let cost = |v: [f64; 3]| {
            v.into_iter()
                .zip(original)
                .map(|(a, b)| (a - f64::from(b)).powi(2))
                .sum::<f64>()
        };
        cost(*a).total_cmp(&cost(*b))
    })
    .unwrap_or(original.map(f64::from))
}
// Resolve the whole bounded selection before any transform/draft mutation.
// An absent or repeated target must never become a partial mixed transaction.
#[cfg(test)]
fn selected_transforms<'a>(scene: &'a Scene, ids: &[String]) -> Result<Vec<&'a Transform>, String> {
    if ids.len() > rot_scene::MAX_OBJECTS {
        return Err("Selection exceeds256 authoring targets.".into());
    }
    let mut seen = BTreeSet::new();
    ids.iter()
        .map(|id| {
            if rot_scene::validate_id(id).is_err() {
                return Err("Selection contains an invalid target ID.".into());
            }
            if !seen.insert(id.as_str()) {
                return Err("Selection repeats an authoring target.".into());
            }
            scene.target_transform(id).ok_or_else(|| {
                format!("Selected target {id} disappeared; the operation was preserved.")
            })
        })
        .collect()
}
#[cfg(test)]
fn reject_light_scale(scene: &Scene, ids: &[String]) -> Result<(), String> {
    if let Some(id) = ids.iter().find(|id| scene.lighting.light(id).is_some()) {
        let name = scene.target_display_name(id).unwrap_or(id);
        return Err(format!(
            "Light {name} cannot be scaled; use intensity or point range."
        ));
    }
    Ok(())
}

#[cfg(test)]
fn proxy_for(
    session: &Session,
    ids: &[String],
    pivot: Pivot,
    local: bool,
) -> Result<GizmoTransform, String> {
    let poses = session.scene().resolve_poses().map_err(|e| e.to_string())?;
    let normalized = session
        .scene()
        .normalize_assembly_selection(ids)
        .map_err(|e| e.to_string())?;
    let transforms = normalized
        .iter()
        .map(|id| &poses.transforms[id])
        .collect::<Vec<_>>();
    let mut center = DVec3::ZERO;
    for transform in &transforms {
        center += DVec3::from_array(transform.translation.map(f64::from));
    }
    let active = transforms
        .last()
        .ok_or("Select geometry or a light first.")?;
    center /= normalized.len() as f64;
    let position = if pivot == Pivot::Active {
        DVec3::from_array(active.translation.map(f64::from))
    } else {
        center
    };
    Ok(GizmoTransform::from_scale_rotation_translation(
        DVec3::ONE,
        if local {
            rotation(active)
        } else {
            DQuat::IDENTITY
        },
        position,
    ))
}
#[cfg(test)]
#[derive(Clone)]
pub(super) struct Gesture {
    revision: u64,
    start: Vec<(String, Transform)>,
    candidate: Vec<(String, Transform)>,
    tool: Tool,
    pivot: Pivot,
    local: bool,
    proxy: GizmoTransform,
    current_proxy: GizmoTransform,
}
#[cfg(test)]
impl Gesture {
    #[cfg(test)]
    fn begin(session: &Session, ids: &[String]) -> Result<Self, String> {
        Self::begin_translation(session, ids)
    }
    fn begin_translation(session: &Session, ids: &[String]) -> Result<Self, String> {
        Self::configured(session, ids, Tool::Translate, Pivot::Center, false)
    }
    fn configured(
        session: &Session,
        ids: &[String],
        tool: Tool,
        pivot: Pivot,
        local: bool,
    ) -> Result<Self, String> {
        selected_transforms(session.scene(), ids)?;
        let normalized = session
            .scene()
            .normalize_assembly_selection(ids)
            .map_err(|e| e.to_string())?;
        let ids = normalized.as_slice();
        let poses = session.scene().resolve_poses().map_err(|e| e.to_string())?;
        let transforms = ids.iter().map(|id| &poses.transforms[id]);
        if tool == Tool::Scale {
            reject_light_scale(session.scene(), ids)?;
        }
        let start: Vec<_> = ids
            .iter()
            .zip(transforms)
            .map(|(id, transform)| (id.clone(), transform.clone()))
            .collect();
        let proxy = proxy_for(session, ids, pivot, local)?;
        Ok(Self {
            revision: session.scene().revision,
            candidate: start.clone(),
            start,
            tool,
            pivot,
            local,
            proxy,
            current_proxy: proxy,
        })
    }
    fn transform(&mut self, scene: &Scene, proxy: GizmoTransform) -> Result<(), String> {
        let p = DVec3::from(self.proxy.translation);
        let translation = DVec3::from(proxy.translation) - p;
        let q_start = DQuat::from(self.proxy.rotation).normalize();
        let q_new = DQuat::from(proxy.rotation).normalize();
        let delta = (q_new * q_start.inverse()).normalize();
        let local_delta = (q_start.inverse() * q_new).normalize();
        let scale = DVec3::from(proxy.scale);
        if !scale.is_finite() || scale.min_element() <= 0.0 {
            return Err("Scale must remain positive and finite; gesture cancelled.".into());
        }
        let individual_local_scale =
            self.tool == Tool::Scale && self.local && self.pivot == Pivot::Individual;
        if self.tool == Tool::Scale
            && !individual_local_scale
            && (scale.x - scale.y).abs().max((scale.x - scale.z).abs()) > 1e-7
        {
            return Err(
                "Group scaling is uniform; use Local + Individual origins for nonuniform scale."
                    .into(),
            );
        }
        let unchanged_rotation = delta.dot(DQuat::IDENTITY).abs() >= 1.0 - 1e-12;
        let requests = self
            .start
            .iter()
            .map(|(id, original)| {
                let mut next = rot_scene::TransformRequest {
                    translation: original.translation.map(f64::from),
                    rotation: original.rotation.map(f64::from),
                    scale: original.scale.map(f64::from),
                };
                let position = DVec3::from_array(original.translation.map(f64::from));
                match self.tool {
                    Tool::Translate => {
                        if translation != DVec3::ZERO {
                            next.translation = (position + translation).to_array();
                        }
                    }
                    Tool::Rotate => {
                        if !unchanged_rotation {
                            let next_q = if self.local && self.pivot == Pivot::Individual {
                                rotation(original) * local_delta
                            } else {
                                delta * rotation(original)
                            };
                            next.rotation = nearby_euler(next_q, original.rotation);
                            if self.pivot != Pivot::Individual {
                                next.translation = (p + delta * (position - p)).to_array();
                            }
                        }
                    }
                    Tool::Scale => {
                        if scale != DVec3::ONE {
                            next.scale = (DVec3::from_array(original.scale.map(f64::from)) * scale)
                                .to_array();
                            if self.pivot != Pivot::Individual {
                                next.translation = (p + (position - p) * scale.x).to_array();
                            }
                        }
                    }
                }
                Ok((id.clone(), next))
            })
            .collect::<Result<Vec<_>, String>>()?;
        scene
            .admit_world_transform_requests(&requests)
            .map_err(|e| e.to_string())?;
        let candidate = requests
            .into_iter()
            .map(|(id, t)| {
                let t = Transform {
                    translation: t.translation.map(|v| v as f32),
                    rotation: t.rotation.map(|v| v as f32),
                    scale: t.scale.map(|v| v as f32),
                };
                t.validate().map_err(|e| e.to_string())?;
                Ok((id, t))
            })
            .collect::<Result<Vec<_>, String>>()?;
        scene
            .local_edits_for_world(&candidate)
            .map_err(|e| e.to_string())?;
        self.candidate = candidate;
        self.current_proxy = proxy;
        Ok(())
    }
    fn commit(self, session: &mut Session) -> Result<u64, String> {
        session
            .edit_world_transforms(self.revision, &self.candidate)
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[derive(Clone, serde::Serialize)]
struct Clipboard {
    version: u32,
    source_root: Option<PathBuf>,
    document_generation: u64,
    objects: Vec<Object>,
    materials: BTreeMap<String, OpaqueMaterial>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    lights: BTreeMap<String, Light>,
    /// Version3 preserves interleaved geometry/light order and its active target.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    target_order: Vec<String>,
}

#[cfg(test)]
impl Clipboard {
    fn validate(&self) -> Result<(), String> {
        let count = self.objects.len() + self.lights.len();
        if !matches!(self.version, 2 | 3)
            || count == 0
            || count > rot_scene::MAX_OBJECTS
            || self.materials.len() > rot_scene::MAX_MATERIALS
            || (self.version == 2 && (!self.lights.is_empty() || !self.target_order.is_empty()))
            || (self.version == 3 && self.lights.is_empty())
        {
            return Err(
                "Unsupported or oversized geometry/light clipboard; copy the selection again."
                    .into(),
            );
        }
        if serde_json::to_vec(self).map_err(|e| e.to_string())?.len() > 256 * 1024 {
            return Err(
                "Copied geometry/lights/materials exceed the 256 KiB clipboard bound.".into(),
            );
        }
        let referenced: BTreeSet<_> = self
            .objects
            .iter()
            .filter_map(|o| o.material.as_ref())
            .collect();
        if referenced != self.materials.keys().collect() {
            return Err(
                "Clipboard material definitions do not match its object references; copy again."
                    .into(),
            );
        }
        Scene {
            hierarchy: Default::default(),
            // Ambient is never copied. This temporary scene validates the whole
            // incoming membership, shared IDs and disabled-inclusive light caps.
            lighting: if self.lights.is_empty() {
                Lighting::Legacy
            } else {
                Lighting::Authored {
                    ambient: Ambient::default(),
                    lights: self.lights.clone(),
                }
            },
            display: rot_scene::DisplayProfile::LegacySdr,
            background: None,
            sky: None,
            sky_image: None,
            fog: None,
            post_process: None,
            screen_color: None,
            player_view: None,
            animations: Default::default(),
            reflection_probes: Vec::new(),
            light_probes: Vec::new(),
            id: "clipboard".into(),
            revision: 0,
            objects: self.objects.clone(),
            materials: self.materials.clone(),
            shadow_distance: None,
            wind: None,
        }
        .validate()
        .map_err(|e| e.to_string())?;
        if self.version == 3 {
            let targets: BTreeSet<_> = self
                .objects
                .iter()
                .map(|object| object.id.as_str())
                .chain(self.lights.keys().map(String::as_str))
                .collect();
            let order: BTreeSet<_> = self.target_order.iter().map(String::as_str).collect();
            if self.target_order.len() != count || targets != order {
                return Err("Couldn't paste. Copy the objects again.".into());
            }
        }
        Ok(())
    }
    fn target_ids(&self) -> Vec<&str> {
        if self.version == 2 {
            self.objects
                .iter()
                .map(|object| object.id.as_str())
                .collect()
        } else {
            self.target_order.iter().map(String::as_str).collect()
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum AngleUnit {
    #[default]
    Radians,
    Degrees,
}
#[cfg(test)]
impl AngleUnit {
    pub fn display(self, radians: f32) -> f32 {
        match self {
            Self::Radians => radians,
            Self::Degrees => radians.to_degrees(),
        }
    }
    pub fn radians(self, value: f32) -> f32 {
        match self {
            Self::Radians => value,
            Self::Degrees => value.to_radians(),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Radians => "Rotation (radians · recovered draft)",
            Self::Degrees => "Rotation (degrees)",
        }
    }
}
/// A scrubbed component, rounded to a thousandth so drags do not leave float noise.
#[cfg(test)]
fn format_component(value: f64) -> String {
    (((value * 1000.0).round() / 1000.0) as f32).to_string()
}
// Format only canonical syncs or an active preview, never all scene objects per idle frame.
#[cfg(test)]
fn precision_components<'a>(
    transforms: impl Iterator<Item = &'a Transform>,
    unit: AngleUnit,
) -> ([String; 9], [bool; 9]) {
    let mut values = transforms.map(|transform| {
        let mut values = [0.0_f32; 9];
        values[..3].copy_from_slice(&transform.translation);
        values[3..6].copy_from_slice(&transform.rotation);
        values[6..].copy_from_slice(&transform.scale);
        values
    });
    let first = values.next();
    let mut mixed = [false; 9];
    for value in values {
        for i in 0..9 {
            mixed[i] |= first.is_some_and(|first| first[i] != value[i]);
        }
    }
    let text = std::array::from_fn(|i| {
        if mixed[i] {
            String::new()
        } else {
            first
                .map(|value| {
                    if (3..6).contains(&i) {
                        unit.display(value[i]).to_string()
                    } else {
                        value[i].to_string()
                    }
                })
                .unwrap_or_default()
        }
    });
    (text, mixed)
}
#[cfg(test)]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DraftSnapshot {
    precision: [String; 9],
    mixed: [bool; 9],
    edited: [bool; 9],
    revision: Option<u64>,
    delta: [String; 3],
    #[serde(default)]
    rotation_unit: AngleUnit,
}
#[cfg(test)]
pub(super) struct Manipulation {
    pub ids: Vec<String>,
    pub local: bool,
    pub tool: Tool,
    pub pivot: Pivot,
    pub snap_degrees: f32,
    pub snap_scale: f32,
    precision: [String; 9],
    mixed: [bool; 9],
    edited: [bool; 9],
    precision_revision: Option<u64>,
    precision_had_focus: bool,
    rotation_unit: AngleUnit,
    pub snap: bool,
    pub snap_distance: f32,
    pub delta: [String; 3],
    gizmo: Gizmo,
    gesture: Option<Gesture>,
    clipboard: Option<Clipboard>,
    last_paste_created_lights: Vec<String>,
    suppress_pointer: bool,
    draft_generation: u64,
}
#[cfg(test)]
impl Default for Manipulation {
    fn default() -> Self {
        Self {
            ids: Vec::new(),
            local: false,
            tool: Tool::Translate,
            pivot: Pivot::Center,
            snap_degrees: 15.0,
            snap_scale: 0.1,
            precision: std::array::from_fn(|_| String::new()),
            mixed: [false; 9],
            edited: [false; 9],
            precision_revision: None,
            precision_had_focus: false,
            rotation_unit: AngleUnit::Degrees,
            snap: false,
            snap_distance: 0.5,
            delta: std::array::from_fn(|_| "0".into()),
            gizmo: Gizmo::default(),
            gesture: None,
            clipboard: None,
            last_paste_created_lights: Vec::new(),
            suppress_pointer: false,
            draft_generation: 0,
        }
    }
}
#[cfg(test)]
impl Manipulation {
    pub fn draft_generation(&self) -> u64 {
        self.draft_generation
    }
    pub fn draft_changed(&mut self) {
        self.draft_generation = self.draft_generation.wrapping_add(1);
    }
    pub fn snapshot_drafts(&self) -> DraftSnapshot {
        DraftSnapshot {
            precision: self.precision.clone(),
            mixed: self.mixed,
            edited: self.edited,
            revision: self.precision_revision,
            delta: self.delta.clone(),
            rotation_unit: self.rotation_unit,
        }
    }
    pub fn restore_drafts(&mut self, scene: &Scene, draft: DraftSnapshot) -> Result<(), String> {
        let transforms = selected_transforms(scene, &self.ids)?;
        let (baseline, mixed) = precision_components(transforms.into_iter(), draft.rotation_unit);
        if draft
            .precision
            .iter()
            .chain(draft.delta.iter())
            .any(|text| text.chars().count() > 1024)
            || draft.mixed != mixed
            || draft.revision
                != draft
                    .edited
                    .iter()
                    .any(|edited| *edited)
                    .then_some(scene.revision)
            || (self.ids.is_empty() && draft.edited.iter().any(|edited| *edited))
            || draft
                .precision
                .iter()
                .enumerate()
                .any(|(i, text)| !draft.edited[i] && text != &baseline[i])
        {
            return Err("Couldn't restore the checkpoint. Its drafts are not valid.".into());
        }
        self.rotation_unit = draft.rotation_unit;
        self.precision_had_focus = false;
        self.mixed = mixed;
        self.precision = draft.precision;
        self.edited = draft.edited;
        self.precision_revision = draft.revision;
        self.delta = draft.delta;
        if !self.precision_pending() {
            self.reset_precision(scene)?;
        }
        self.draft_changed();
        Ok(())
    }
    pub fn precision_pending(&self) -> bool {
        self.edited.iter().any(|v| *v)
    }
    pub fn reset_precision(&mut self, scene: &Scene) -> Result<(), String> {
        self.reset_precision_unit(scene, AngleUnit::Degrees)
    }
    fn reset_precision_unit(&mut self, scene: &Scene, unit: AngleUnit) -> Result<(), String> {
        let transforms = selected_transforms(scene, &self.ids)?;
        let (precision, mixed) = precision_components(transforms.into_iter(), unit);
        self.rotation_unit = unit;
        self.draft_changed();
        self.edited = [false; 9];
        self.precision_revision = None;
        self.precision_had_focus = false;
        self.precision = precision;
        self.mixed = mixed;
        Ok(())
    }
    pub fn scale_allowed(&self, scene: &Scene) -> bool {
        selected_transforms(scene, &self.ids).is_ok()
            && reject_light_scale(scene, &self.ids).is_ok()
    }
    fn preview_precision(&self) -> Option<([String; 9], [bool; 9])> {
        self.gesture.as_ref().map(|gesture| {
            precision_components(
                gesture.candidate.iter().map(|(_, transform)| transform),
                AngleUnit::Degrees,
            )
        })
    }
    pub fn apply_precision(&mut self, session: &mut Session) -> Result<(), String> {
        let selected = selected_transforms(session.scene(), &self.ids)?;
        if self.edited[6..].iter().any(|edited| *edited) {
            reject_light_scale(session.scene(), &self.ids)?;
        }
        if !self.precision_pending() {
            return Ok(());
        }
        let requests = if !session.scene().hierarchy.is_empty() {
            let requests = self
                .ids
                .iter()
                .zip(&selected)
                .map(|(id, t)| {
                    let mut requested = rot_scene::TransformRequest {
                        translation: t.translation.map(f64::from),
                        rotation: t.rotation.map(f64::from),
                        scale: t.scale.map(f64::from),
                    };
                    for (i, text) in self
                        .precision
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| self.edited[*i])
                    {
                        let current = match i {
                            0..3 => t.translation[i],
                            3..6 => self.rotation_unit.display(t.rotation[i - 3]),
                            _ => t.scale[i - 6],
                        };
                        let value = crate::ui_kit::eval_number(text, Some(f64::from(current)))
                            .ok_or_else(|| {
                                "Enter finite transform values; the draft is preserved.".to_owned()
                            })?;
                        if i < 3 {
                            requested.translation[i] = value;
                        } else if i < 6 {
                            let axis = i - 3;
                            if value != f64::from(self.rotation_unit.display(t.rotation[axis])) {
                                requested.rotation[axis] = match self.rotation_unit {
                                    AngleUnit::Radians => value,
                                    AngleUnit::Degrees => value.to_radians(),
                                };
                            }
                        } else {
                            requested.scale[i - 6] = value;
                        }
                    }
                    Ok((id.clone(), requested))
                })
                .collect::<Result<Vec<_>, String>>()?;
            Some(requests)
        } else {
            None
        };
        let edits: Vec<_> = self
            .ids
            .iter()
            .zip(selected)
            .map(|(id, original)| {
                let mut next = original.clone();
                for (i, text) in self.precision.iter().enumerate() {
                    if self.edited[i] {
                        // `+=1` and friends apply to each target's own value.
                        let current = match i {
                            0..3 => original.translation[i],
                            3..6 => self.rotation_unit.display(original.rotation[i - 3]),
                            _ => original.scale[i - 6],
                        };
                        let value = crate::ui_kit::eval_number(text, Some(f64::from(current)))
                            .map(|value| value as f32)
                            .filter(|value| value.is_finite())
                            .ok_or_else(|| {
                                "Enter finite transform values; the draft is preserved.".to_string()
                            })?;
                        if i < 3 {
                            next.translation[i] = value;
                        } else if i < 6 {
                            let axis = i - 3;
                            if value != self.rotation_unit.display(next.rotation[axis]) {
                                next.rotation[axis] = self.rotation_unit.radians(value);
                            }
                        } else {
                            next.scale[i - 6] = value;
                        }
                    }
                }
                Ok((id.clone(), next))
            })
            .collect::<Result<_, String>>()?;
        if let Some(requests) = requests {
            session
                .scene()
                .admit_transform_storage(&requests, &edits)
                .map_err(|e| e.to_string())?;
        }
        session
            .edit_transforms(
                self.precision_revision
                    .ok_or("Missing precision draft revision.")?,
                &edits,
            )
            .map_err(|e| e.to_string())?;
        self.reset_precision(session.scene())?;
        Ok(())
    }
    pub fn precision_ui(
        &mut self,
        ui: &mut egui::Ui,
        session: &mut Session,
        auto_commit: bool,
    ) -> Result<bool, String> {
        selected_transforms(session.scene(), &self.ids)?;
        let scale_allowed = reject_light_scale(session.scene(), &self.ids).is_ok();
        let mut preview = self.preview_precision();
        let previewing = preview.is_some();
        let mixed = preview
            .as_ref()
            .map(|(_, mixed)| *mixed)
            .unwrap_or(self.mixed);
        let unit = if previewing {
            AngleUnit::Degrees
        } else {
            self.rotation_unit
        };
        let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.is_none());
        let escape_pressed =
            ui.input(|i| i.key_pressed(egui::Key::Escape) && i.modifiers.is_none());
        let mut focused_field = None;
        let mut field_has_focus = false;
        if mixed.iter().any(|mixed| *mixed) {
            ui.label(Text::MixedValues.plain())
                .on_hover_text(Text::ManipulationAppliesToThisComponent.plain());
        }
        let mut scrub_released = false;
        for (row, label) in ["Position", unit.label(), "Scale"].into_iter().enumerate() {
            let editable = !previewing && ui.is_enabled() && (row != 2 || scale_allowed);
            // Rotation scrubs a degree per pixel; position and scale a hundredth.
            let step = if row == 1 { 1.0 } else { 0.01 };
            crate::ui_kit::vector_row(ui, label, |ui, axis, width| {
                let i = row * 3 + axis;
                let text = if let Some((text, _)) = &mut preview {
                    &mut text[i]
                } else {
                    &mut self.precision[i]
                };
                let cell =
                    crate::ui_kit::axis_cell(ui, axis, text, mixed[i], width, editable, step);
                if cell.scrub.delta != 0.0 && !mixed[i] {
                    if let Some(value) = crate::ui_kit::eval_number(text, None) {
                        *text = format_component(value + cell.scrub.delta);
                        self.draft_changed();
                        self.edited[i] = true;
                        self.precision_revision
                            .get_or_insert(session.scene().revision);
                    }
                }
                scrub_released |= cell.scrub.released && self.edited[i];
                let response = cell.field.on_hover_ui(|ui| {
                    let value = preview
                        .as_ref()
                        .map(|(text, _)| text[i].as_str())
                        .unwrap_or(&self.precision[i]);
                    if !value.is_empty() && value.chars().count() <= 128 {
                        ui.label(value);
                    }
                });
                if response.has_focus() || response.lost_focus() {
                    focused_field = Some(response.id);
                }
                field_has_focus |= response.has_focus();
                if response.changed() && !previewing {
                    self.draft_changed();
                    self.edited[i] = true;
                    self.precision_revision
                        .get_or_insert(session.scene().revision);
                }
            });
            if row == 2 && !scale_allowed {
                ui.small(Text::ManipulationLightsKeepUnitScale.plain());
            }
        }
        if previewing {
            ui.small(Text::ManipulationDragPreviewReleaseTo.plain());
            return Ok(false);
        }
        let mut apply = (focused_field.is_some() && enter_pressed) || scrub_released;
        apply |=
            auto_commit && self.precision_had_focus && !field_has_focus && self.precision_pending();
        self.precision_had_focus = field_has_focus;
        let mut cancel = focused_field.is_some() && escape_pressed;
        if self.precision_pending() {
            ui.horizontal_wrapped(|ui| {
                apply |= ui
                    .add_enabled(
                        self.precision_pending(),
                        egui::Button::new(Text::ApplyTransformComponents.plain()),
                    )
                    .clicked();
                cancel |= ui
                    .add_enabled(
                        self.precision_pending(),
                        egui::Button::new(Text::RevertTransformComponents.plain()),
                    )
                    .clicked();
            });
        }
        if cancel {
            self.reset_precision(session.scene())?;
            return Ok(false);
        }
        if apply {
            if let Err(error) = self.apply_precision(session) {
                // TextEdit surrenders focus on Enter. Keep keyboard editing
                // available when validation leaves the raw draft pending.
                if let Some(field) = focused_field.filter(|_| enter_pressed) {
                    ui.memory_mut(|memory| memory.request_focus(field));
                }
                return Err(error);
            }
            return Ok(true);
        }
        Ok(false)
    }
    pub fn active(&self) -> bool {
        self.gesture.is_some()
    }
    pub fn cancel(&mut self) {
        self.suppress_pointer |= self.gesture.is_some();
        self.gesture = None;
        self.gizmo = Gizmo::default();
    }
    pub fn reconcile(&mut self, scene: &Scene) {
        self.ids.retain(|id| scene.target_transform(id).is_some());
    }
    pub fn select(&mut self, id: Option<String>, additive: bool) {
        if !additive {
            self.ids.clear();
        }
        if let Some(id) = id {
            if additive && self.ids.contains(&id) {
                self.ids.retain(|old| old != &id);
            } else {
                self.ids.push(id);
            }
        }
    }
    pub fn select_only(&mut self, id: Option<String>) {
        self.select(id, false);
    }
    pub fn selected(&self) -> Option<String> {
        self.ids.last().cloned()
    }
    pub fn copy(
        &mut self,
        session: &Session,
        root: Option<&Path>,
        document_generation: u64,
    ) -> Result<(), String> {
        session.scene().require_flat().map_err(|_| {
            "Couldn't copy. Groups with nested objects aren't supported yet.".to_string()
        })?;
        selected_transforms(session.scene(), &self.ids)?;
        let mut objects = Vec::new();
        let mut lights = BTreeMap::new();
        for id in &self.ids {
            if let Some(object) = session
                .scene()
                .objects
                .iter()
                .find(|object| &object.id == id)
            {
                objects.push(object.clone());
            } else if let Some(light) = session.scene().lighting.light(id) {
                lights.insert(id.clone(), light.clone());
            } else {
                return Err("Selected target disappeared; Copy was not changed.".into());
            }
        }
        if objects.is_empty() && lights.is_empty() {
            return Err("Select geometry or lights before Copy.".into());
        }
        let mut materials = BTreeMap::new();
        for id in objects.iter().filter_map(|object| object.material.as_ref()) {
            let value = session.scene().materials.get(id).ok_or_else(|| {
                format!("Object references missing material {id}; repair it before Copy.")
            })?;
            materials.insert(id.clone(), value.clone());
        }
        let clipboard = Clipboard {
            version: if lights.is_empty() { 2 } else { 3 },
            source_root: root.map(Path::to_path_buf),
            document_generation,
            objects,
            materials,
            target_order: if lights.is_empty() {
                Vec::new()
            } else {
                self.ids.clone()
            },
            lights,
        };
        clipboard.validate()?;
        self.clipboard = Some(clipboard);
        Ok(())
    }
    pub fn fresh_ids(session: &Session, count: usize) -> Result<Vec<String>, String> {
        session
            .allocate_object_ids(count)
            .map_err(|e| e.to_string())
    }
    /// Receipt from the last successful Paste, including any explicit Sun created
    /// by Legacy promotion. Read only in the caller's successful Paste branch;
    /// a failed operation preserves this receipt along with the entire model.
    pub fn paste_created_lights(&self) -> &[String] {
        &self.last_paste_created_lights
    }
    pub fn paste(
        &mut self,
        session: &mut Session,
        root: Option<&Path>,
        document_generation: u64,
    ) -> Result<(), String> {
        let clipboard = self
            .clipboard
            .as_ref()
            .ok_or("Copy geometry or lights in this editor window before Paste.")?;
        clipboard.validate()?;
        let fresh_materials: Vec<_> = clipboard
            .materials
            .keys()
            .filter(|id| {
                clipboard.document_generation != document_generation
                    || !session.scene().materials.contains_key(*id)
            })
            .collect();
        let fresh_ids = session
            .allocate_material_ids(fresh_materials.len())
            .map_err(|e| e.to_string())?;
        let remap: BTreeMap<_, _> = fresh_materials
            .into_iter()
            .cloned()
            .zip(fresh_ids)
            .collect();
        let imported: BTreeMap<_, _> = remap
            .iter()
            .map(|(old, new)| (new.clone(), clipboard.materials[old].clone()))
            .collect();
        // Same-document pastes share live definitions, including edits made since
        // Copy. Other incarnations import snapshots even beside the same catalog.
        let external_textures = clipboard.materials.iter().any(|(id, stored)| {
            let effective = if remap.contains_key(id) {
                stored
            } else {
                &session.scene().materials[id]
            };
            effective.base_color_texture.is_some()
        });
        if (clipboard.objects.iter().any(|o| o.mesh.is_some()) || external_textures)
            && (clipboard.source_root.is_none()
                || root.is_none()
                || clipboard.source_root.as_deref() != root)
        {
            return Err("Couldn't paste. The assets are from another project.".into());
        }
        let source_ids = clipboard.target_ids();
        // One allocation reserves all incoming target IDs together, including
        // reversible history across both kinds. ID prefixes have no kind meaning.
        let ids = Self::fresh_ids(session, source_ids.len())?;
        let target_remap: BTreeMap<_, _> = source_ids.into_iter().zip(ids.iter()).collect();
        let mut objects = clipboard.objects.clone();
        for object in &mut objects {
            object.id = (*target_remap[object.id.as_str()]).clone();
            if let Some(replacement) = object.material.as_ref().and_then(|old| remap.get(old)) {
                object.material = Some(replacement.clone());
            }
        }
        let lights = clipboard
            .lights
            .iter()
            .map(|(id, light)| ((*target_remap[id.as_str()]).clone(), light.clone()))
            .collect();
        let receipt = session
            .create_many_with_materials_and_lights(
                session.scene().revision,
                objects,
                imported,
                lights,
            )
            .map_err(|e| e.to_string())?;
        self.last_paste_created_lights = receipt.created_ids;
        self.ids = ids;
        Ok(())
    }
    pub fn apply_delta(&self, session: &mut Session) -> Result<(), String> {
        let mut gesture = Gesture::begin_translation(session, &self.ids)?;
        let mut proxy = gesture.proxy;
        let mut delta = [0.0_f64; 3];
        for (axis, text) in self.delta.iter().enumerate() {
            delta[axis] = text
                .trim()
                .parse::<f64>()
                .map_err(|_| "Enter finite translation offsets.".to_string())?;
            if !delta[axis].is_finite() {
                return Err("Enter finite translation offsets.".into());
            }
        }
        proxy.translation = (DVec3::from(proxy.translation) + DVec3::from_array(delta)).into();
        gesture.transform(session.scene(), proxy)?;
        gesture.commit(session)?;
        Ok(())
    }
    pub fn transient_scene(&self, scene: &Scene) -> Option<Scene> {
        let gesture = self.gesture.as_ref()?;
        if gesture.revision != scene.revision {
            return None;
        }
        let ids = gesture
            .candidate
            .iter()
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        selected_transforms(scene, &ids).ok()?;
        scene.preview_world_transforms(&gesture.candidate).ok()
    }
    /// Returns true when the overlay owns the pointer (including a release).
    #[cfg(test)]
    pub fn draw(
        &mut self,
        ui: &mut egui::Ui,
        viewport: &rot_render::ViewportInteraction,
        session: &mut Session,
    ) -> Result<bool, String> {
        self.draw_with_pointer_block(ui, viewport, session, false)
    }

    pub fn draw_with_pointer_block(
        &mut self,
        ui: &mut egui::Ui,
        viewport: &rot_render::ViewportInteraction,
        session: &mut Session,
        pointer_blocked: bool,
    ) -> Result<bool, String> {
        if self.ids.is_empty() {
            self.cancel();
            return Ok(false);
        }
        if let Err(error) = selected_transforms(session.scene(), &self.ids) {
            self.cancel();
            return Err(error);
        }
        if self.tool == Tool::Scale {
            if let Err(error) = reject_light_scale(session.scene(), &self.ids) {
                self.cancel();
                return Err(error);
            }
        }
        let cancelled = ui.input(|i| !i.focused || i.key_pressed(egui::Key::Escape))
            || self
                .gesture
                .as_ref()
                .is_some_and(|g| g.revision != session.scene().revision);
        if cancelled && self.active() {
            self.cancel();
            ui.ctx().request_repaint();
        }
        let blocked = !ui.input(|i| i.focused) || self.suppress_pointer;
        if self.suppress_pointer
            && !ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary))
        {
            self.suppress_pointer = false;
        }
        let proxy = match &self.gesture {
            Some(gesture) => gesture.current_proxy,
            None => proxy_for(session, &self.ids, self.pivot, self.local)?,
        };
        let targets = [proxy];
        self.gizmo.update_config(GizmoConfig {
            view_matrix: DMat4::from_cols_array_2d(&viewport.view.map(|row| row.map(f64::from)))
                .into(),
            projection_matrix: DMat4::from_cols_array_2d(
                &viewport.gizmo_projection.map(|row| row.map(f64::from)),
            )
            .into(),
            viewport: viewport.rect,
            pixels_per_point: ui.ctx().pixels_per_point(),
            modes: match self.tool {
                Tool::Translate => GizmoMode::all_translate(),
                Tool::Rotate => GizmoMode::all_rotate(),
                Tool::Scale => {
                    if self.local && self.pivot == Pivot::Individual {
                        GizmoMode::all_scale()
                    } else {
                        GizmoMode::ScaleUniform.into()
                    }
                }
            },
            orientation: if self.local {
                GizmoOrientation::Local
            } else {
                GizmoOrientation::Global
            },
            snapping: self.snap,
            snap_distance: self.snap_distance,
            snap_angle: self.snap_degrees.to_radians(),
            snap_scale: self.snap_scale,
            ..Default::default()
        });
        let before_active = self.active();
        let (cursor, pressed, down) = ui.input(|input| {
            (
                input.pointer.hover_pos().unwrap_or_default(),
                input.pointer.button_pressed(egui::PointerButton::Primary),
                input.pointer.button_down(egui::PointerButton::Primary),
            )
        });
        let hovered = !blocked
            && !pointer_blocked
            && viewport.response.hovered()
            && viewport.rect.contains(cursor);
        // The viewport already owns pointer routing. Registering another widget
        // at the cursor steals ordinary object clicks, even far from a handle.
        let result = self.gizmo.update(
            GizmoInteraction {
                hovered,
                drag_started: hovered && pressed,
                dragging: !blocked && (down || pressed),
                cursor_pos: (cursor.x, cursor.y),
            },
            &targets,
        );
        // Latch a real handle press even if the toolkit emits no transform yet.
        // Treat coalesced press/release as an initial update, then release below.
        // Retain that ownership through release, so a zero-motion handle click
        // never selects an object or empty space behind the handle.
        if !blocked && hovered && pressed && self.gizmo.is_focused() && self.gesture.is_none() {
            self.gesture = Some(Gesture::configured(
                session, &self.ids, self.tool, self.pivot, self.local,
            )?);
        }
        if let Some((_, values)) = result {
            if let Some(gesture) = &mut self.gesture {
                if let Err(error) = gesture.transform(session.scene(), values[0]) {
                    self.cancel();
                    return Err(error);
                }
            }
        }
        paint_gizmo(ui, viewport.rect, &self.gizmo);
        if blocked {
            return Ok(true);
        }
        if self.active() && !ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary)) {
            let gesture = self.gesture.take().unwrap();
            let result = gesture.commit(session);
            self.gizmo = Gizmo::default();
            ui.ctx().request_repaint();
            result?;
            return Ok(true);
        }
        if self.active() {
            ui.ctx().request_repaint();
        }
        Ok(before_active || self.active())
    }
}

pub(super) fn paint_gizmo(ui: &egui::Ui, rect: egui::Rect, gizmo: &Gizmo) {
    let draw = gizmo.draw();
    let vertices = draw
        .vertices
        .into_iter()
        .zip(draw.colors)
        .map(|(pos, [r, g, b, a])| egui::epaint::Vertex {
            pos: pos.into(),
            uv: egui::Pos2::ZERO,
            color: egui::Rgba::from_rgba_premultiplied(r, g, b, a).into(),
        })
        .collect();
    ui.painter().with_clip_rect(rect).add(egui::Mesh {
        indices: draw.indices,
        vertices,
        ..Default::default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};

    #[test]
    fn hierarchy_gizmo_moves_in_world_and_normalizes_ancestor_selection() {
        let mut scene = Scene::empty("gizmo-assembly");
        let mut object = Object::cube("box", None);
        object.transform.translation = [1., 0., 0.];
        scene.objects.push(object);
        let mut session = Session::new(scene).unwrap();
        session.create_group(0, "assembly", None).unwrap();
        session.reparent(1, "box", Some("assembly")).unwrap();
        session
            .edit(
                2,
                "assembly",
                &Transform {
                    translation: [3., 0., 0.],
                    rotation: [0., 0., std::f32::consts::FRAC_PI_2],
                    ..Default::default()
                },
            )
            .unwrap();
        let mut gesture = Gesture::begin(&session, &["box".into()]).unwrap();
        let p = DVec3::from(gesture.proxy.translation);
        assert!(
            (p - DVec3::new(3., 1., 0.)).length() < 1e-6,
            "gizmo must start at resolved world pose: {p}"
        );
        let mut moved = gesture.proxy;
        moved.translation = (p + DVec3::new(2., 0., 0.)).into();
        gesture.transform(session.scene(), moved).unwrap();
        let before = session.snapshot_bytes().unwrap();
        gesture.commit(&mut session).unwrap();
        let world = session.scene().resolve_poses().unwrap().transforms["box"].translation;
        assert!((DVec3::from_array(world.map(f64::from)) - DVec3::new(5., 1., 0.)).length() < 2e-6);
        session.undo(session.scene().revision).unwrap();
        assert_ne!(
            session.snapshot_bytes().unwrap(),
            before,
            "Undo revision remains monotonic"
        );
        let gesture = Gesture::begin(&session, &["assembly".into(), "box".into()]).unwrap();
        assert_eq!(
            gesture.start.len(),
            1,
            "ancestor selection must transform child once"
        );
        session
            .edit(
                session.scene().revision,
                "assembly",
                &Transform {
                    translation: [9999., 0., 0.],
                    ..Default::default()
                },
            )
            .unwrap();
        for ids in [vec!["box".into()], vec!["assembly".into(), "box".into()]] {
            let mut gesture = Gesture::begin(&session, &ids).unwrap();
            let before = session.snapshot_bytes().unwrap();
            let candidate = gesture.candidate.clone();
            let current_proxy = gesture.current_proxy;
            let mut moved = gesture.proxy;
            moved.translation.x += 1e-8;
            assert!(
                gesture.transform(session.scene(), moved).is_err(),
                "original f64 world closure must reject outward motion"
            );
            assert_eq!(gesture.candidate, candidate);
            assert_eq!(gesture.current_proxy, current_proxy);
            assert_eq!(session.snapshot_bytes().unwrap(), before);
            gesture.transform(session.scene(), gesture.proxy).unwrap();
            moved.translation.x -= 1e-8 + 1.0;
            gesture.transform(session.scene(), moved).unwrap();
        }
        let mut m = Manipulation::default();
        m.select_only(Some("box".into()));
        m.delta[0] = "0.00000001".into();
        let before = session.snapshot_bytes().unwrap();
        assert!(
            m.apply_delta(&mut session).is_err(),
            "offsets must admit the original world request"
        );
        assert_eq!(session.snapshot_bytes().unwrap(), before);
        m.reset_precision(session.scene()).unwrap();
        m.precision[0] = "1.00000001".into();
        m.edited[0] = true;
        m.precision_revision = Some(session.scene().revision);
        let before = session.snapshot_bytes().unwrap();
        assert!(
            m.apply_precision(&mut session).is_err(),
            "native raw precision must not round an out-of-domain world request back inside"
        );
        assert_eq!(session.snapshot_bytes().unwrap(), before);
        session
            .edit(
                session.scene().revision,
                "box",
                &Transform {
                    translation: [-1., 0., 0.],
                    ..Default::default()
                },
            )
            .unwrap();
        session
            .edit(
                session.scene().revision,
                "assembly",
                &Transform {
                    translation: [-9999., 0., 0.],
                    ..Default::default()
                },
            )
            .unwrap();
        for ids in [vec!["box".into()], vec!["assembly".into(), "box".into()]] {
            let mut gesture = Gesture::begin(&session, &ids).unwrap();
            let candidate = gesture.candidate.clone();
            let current_proxy = gesture.current_proxy;
            let before = session.snapshot_bytes().unwrap();
            let mut moved = gesture.proxy;
            moved.translation.x -= 1e-8;
            assert!(gesture.transform(session.scene(), moved).is_err());
            assert_eq!(gesture.candidate, candidate);
            assert_eq!(gesture.current_proxy, current_proxy);
            assert_eq!(session.snapshot_bytes().unwrap(), before);
            gesture.transform(session.scene(), gesture.proxy).unwrap();
            moved.translation.x += 1e-8 + 1.;
            gesture.transform(session.scene(), moved).unwrap();
        }
        session
            .edit(session.scene().revision, "assembly", &Transform::default())
            .unwrap();
        session
            .edit(
                session.scene().revision,
                "box",
                &Transform {
                    translation: [-9999., 0., 0.],
                    ..Default::default()
                },
            )
            .unwrap();
        let before = session.snapshot_bytes().unwrap();
        let mut gesture = Gesture::begin(&session, &["assembly".into(), "box".into()]).unwrap();
        assert_eq!(gesture.start.len(), 1);
        let candidate = gesture.candidate.clone();
        let current_proxy = gesture.current_proxy;
        let mut moved = gesture.proxy;
        moved.translation.x = 9999.0001;
        assert!(
            gesture.transform(session.scene(), moved).is_err(),
            "original cancellation-sensitive descendant must survive world narrowing"
        );
        assert_eq!(gesture.candidate, candidate);
        assert_eq!(gesture.current_proxy, current_proxy);
        assert_eq!(session.snapshot_bytes().unwrap(), before);
        gesture.transform(session.scene(), gesture.proxy).unwrap();
        moved.translation.x = 9999.;
        gesture.transform(session.scene(), moved).unwrap();
        let mut m = Manipulation::default();
        m.select_only(Some("assembly".into()));
        m.delta[0] = "9999.0001".into();
        assert!(m.apply_delta(&mut session).is_err());
        assert_eq!(session.snapshot_bytes().unwrap(), before);
        m.reset_precision(session.scene()).unwrap();
        m.precision[0] = "9999.0001".into();
        m.edited[0] = true;
        m.precision_revision = Some(session.scene().revision);
        assert!(m.apply_precision(&mut session).is_err());
        assert_eq!(session.snapshot_bytes().unwrap(), before);

        // A light-only cancellation must also reject; the geometry remains at
        // zero so its own relative translation tolerance cannot mask this risk.
        let mut scene = Scene::empty("light-fidelity");
        scene.objects.push(Object::cube("box", None));
        scene.lighting = rot_scene::Lighting::authored_default("sun");
        let rot_scene::Lighting::Authored { lights, .. } = &mut scene.lighting else {
            unreachable!()
        };
        let mut point = rot_scene::Light::point(None);
        point.transform.translation = [-9999., 0., 0.];
        lights.insert("point".into(), point);
        let mut session = Session::new(scene).unwrap();
        session.create_group(0, "assembly", None).unwrap();
        session.reparent(1, "box", Some("assembly")).unwrap();
        session.reparent(2, "point", Some("assembly")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("light.json");
        session.save(&path).unwrap();
        let before = session.snapshot_bytes().unwrap();
        let mut gesture = Gesture::begin(&session, &["assembly".into(), "box".into()]).unwrap();
        let candidate = gesture.candidate.clone();
        let current_proxy = gesture.current_proxy;
        let mut moved = gesture.proxy;
        moved.translation.x = 9999.0001;
        let gesture_refused = gesture.transform(session.scene(), moved).is_err();
        assert_eq!(gesture.candidate, candidate);
        assert_eq!(gesture.current_proxy, current_proxy);
        let mut m = Manipulation::default();
        m.select_only(Some("assembly".into()));
        m.delta[0] = "9999.0001".into();
        let offset_refused = m.apply_delta(&mut session).is_err();
        m.reset_precision(session.scene()).unwrap();
        m.precision[0] = "9999.0001".into();
        m.edited[0] = true;
        m.precision_revision = Some(session.scene().revision);
        let precision_refused = m.apply_precision(&mut session).is_err();
        assert!(
            gesture_refused && offset_refused && precision_refused,
            "light fidelity refusals: gesture={gesture_refused}, offset={offset_refused}, precision={precision_refused}"
        );
        assert_eq!(session.snapshot_bytes().unwrap(), before);
        assert!(!session.is_dirty());
        assert_eq!(session.path(), Some(path.as_path()));
        gesture.transform(session.scene(), gesture.proxy).unwrap();
        moved.translation.x = 9999.;
        gesture.transform(session.scene(), moved).unwrap();
    }

    fn assert_orientation(actual: [f32; 3], expected: DQuat) {
        let t = Transform {
            rotation: actual,
            ..Default::default()
        };
        assert!(
            rotation(&t).dot(expected.normalize()).abs() > 1.0 - 2e-10,
            "orientation mismatch {actual:?}"
        );
    }
    // Unique geometry risks: pivot/group vs individual-local rotation, exact
    // representable scale and equivalent Euler branches must not silently shear.
    #[test]
    fn rotation_scale_pivots_and_euler_equivalence_preserve_exact_components() {
        let mut scene = Scene::demo();
        scene.objects.remove(1);
        scene.objects[0].transform.rotation = [0.2, 0.3, 0.4];
        scene.objects[1].transform.rotation = [-0.4, 0.7, 0.2];
        let session = Session::new(scene.clone()).unwrap();
        let ids = vec!["left".into(), "right".into()];
        let delta = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        for pivot in [Pivot::Center, Pivot::Active, Pivot::Individual] {
            let mut g = Gesture::configured(&session, &ids, Tool::Rotate, pivot, false).unwrap();
            let mut proxy = g.proxy;
            proxy.rotation = (delta * DQuat::from(proxy.rotation)).into();
            g.transform(session.scene(), proxy).unwrap();
            let p = DVec3::from(g.proxy.translation);
            for ((_, actual), original) in g.candidate.iter().zip(&scene.objects) {
                assert_orientation(actual.rotation, delta * rotation(&original.transform));
                assert_eq!(actual.scale, original.transform.scale);
                let old = DVec3::from_array(original.transform.translation.map(f64::from));
                let expected = if pivot == Pivot::Individual {
                    old
                } else {
                    p + delta * (old - p)
                };
                assert!(
                    (DVec3::from_array(actual.translation.map(f64::from)) - expected).length()
                        < 1e-6
                );
            }
            let mut scale = Gesture::configured(&session, &ids, Tool::Scale, pivot, false).unwrap();
            let mut proxy = scale.proxy;
            proxy.scale = DVec3::splat(2.0).into();
            scale.transform(session.scene(), proxy).unwrap();
            let p = DVec3::from(scale.proxy.translation);
            for ((_, actual), original) in scale.candidate.iter().zip(&scene.objects) {
                assert_eq!(actual.rotation, original.transform.rotation);
                assert_eq!(actual.scale, original.transform.scale.map(|v| v * 2.0));
                let old = DVec3::from_array(original.transform.translation.map(f64::from));
                let expected = if pivot == Pivot::Individual {
                    old
                } else {
                    p + (old - p) * 2.0
                };
                assert!(
                    (DVec3::from_array(actual.translation.map(f64::from)) - expected).length()
                        < 1e-6
                );
            }
        }
        let mut g =
            Gesture::configured(&session, &ids, Tool::Rotate, Pivot::Individual, true).unwrap();
        let local_delta = DQuat::from_rotation_x(0.8);
        let mut proxy = g.proxy;
        proxy.rotation = (DQuat::from(proxy.rotation) * local_delta).into();
        g.transform(session.scene(), proxy).unwrap();
        for ((_, actual), original) in g.candidate.iter().zip(&scene.objects) {
            assert_eq!(actual.translation, original.transform.translation);
            assert_orientation(actual.rotation, rotation(&original.transform) * local_delta);
        }
        let mut scale =
            Gesture::configured(&session, &ids, Tool::Scale, Pivot::Individual, true).unwrap();
        let mut proxy = scale.proxy;
        proxy.scale = DVec3::new(2.0, 3.0, 0.5).into();
        scale.transform(session.scene(), proxy).unwrap();
        for ((_, actual), original) in scale.candidate.iter().zip(&scene.objects) {
            assert_eq!(actual.translation, original.transform.translation);
            assert_eq!(actual.rotation, original.transform.rotation);
            assert_eq!(actual.scale, [2.0, 3.0, 0.5]);
        }
        let before = scale.candidate.clone();
        proxy.scale = DVec3::ZERO.into();
        assert!(scale.transform(session.scene(), proxy).is_err());
        assert_eq!(scale.candidate, before);
        let mut unsupported =
            Gesture::configured(&session, &ids, Tool::Scale, Pivot::Center, false).unwrap();
        let mut proxy = unsupported.proxy;
        proxy.scale = DVec3::new(1.0, 2.0, 1.0).into();
        assert!(unsupported.transform(session.scene(), proxy).is_err());
        for tool in [Tool::Rotate, Tool::Scale] {
            let mut g = Gesture::configured(&session, &ids, tool, Pivot::Center, true).unwrap();
            g.transform(session.scene(), g.proxy).unwrap();
            assert_eq!(g.start, g.candidate);
        }
        for y in [
            std::f32::consts::FRAC_PI_2,
            -std::f32::consts::FRAC_PI_2,
            std::f32::consts::FRAC_PI_2 + 1e-4,
            0.3,
        ] {
            let original = [6.5, y, -12.9];
            let t = Transform {
                rotation: original,
                ..Default::default()
            };
            let q = rotation(&t);
            assert_eq!(
                nearby_euler(-q, original).map(|v| v as f32),
                original,
                "equivalent quaternion signs preserve stored Euler bits"
            );
            let next = (DQuat::from_rotation_z(0.01) * q).normalize();
            assert_orientation(nearby_euler(next, original).map(|v| v as f32), next);
        }
    }

    #[test]
    fn degree_precision_preserves_untouched_bits_and_legacy_radian_drafts() {
        let mut scene = Scene::demo();
        scene.objects[0].transform.rotation = [0.2, 0.3, 0.4];
        let mut session = Session::new(scene).unwrap();
        let mut m = Manipulation {
            ids: vec!["left".into()],
            ..Default::default()
        };
        m.reset_precision(session.scene()).unwrap();
        assert_eq!(m.precision[3], 0.2_f32.to_degrees().to_string());
        let original = session.scene().objects[0].transform.clone();
        m.edited[3] = true;
        m.precision_revision = Some(0);
        m.apply_precision(&mut session).unwrap();
        assert_eq!(
            session.undo_len(),
            0,
            "same displayed angle is a bit-exact no-op"
        );
        m.precision[4] = "90".into();
        m.edited[4] = true;
        m.precision_revision = Some(0);
        m.apply_precision(&mut session).unwrap();
        let after = &session.scene().objects[0].transform;
        assert_eq!(
            after.rotation,
            [
                original.rotation[0],
                std::f32::consts::FRAC_PI_2,
                original.rotation[2]
            ]
        );
        assert_eq!(session.undo_len(), 1);
        m.reset_precision_unit(session.scene(), AngleUnit::Radians)
            .unwrap();
        let mut old = serde_json::to_value(m.snapshot_drafts()).unwrap();
        old.as_object_mut().unwrap().remove("rotation_unit");
        old["precision"][3] = "-".into();
        old["edited"][3] = true.into();
        old["revision"] = session.scene().revision.into();
        m.restore_drafts(session.scene(), serde_json::from_value(old).unwrap())
            .unwrap();
        assert_eq!(m.precision[3], "-");
        assert!(m.rotation_unit.label().contains("radians"));
        assert!(m.apply_precision(&mut session).is_err());
        m.precision[3] = "1".into();
        m.apply_precision(&mut session).unwrap();
        assert_eq!(session.scene().objects[0].transform.rotation[0], 1.0);
        assert_eq!(m.rotation_unit, AngleUnit::Degrees);
    }

    // Unique authoring risk: mixed fields replace only explicit components,
    // and invalid/stale precision drafts remain recoverable rather than partial.
    #[test]
    fn mixed_precision_changes_only_edited_axes_with_one_undo() {
        let mut scene = Scene::demo();
        scene.objects[0].transform.rotation = [0.2, 0.3, 0.4];
        scene.objects[2].transform.scale = [2.0, 3.0, 4.0];
        let mut session = Session::new(scene.clone()).unwrap();
        let mut m = Manipulation {
            ids: vec!["left".into(), "right".into()],
            ..Default::default()
        };
        m.reset_precision(session.scene()).unwrap();
        assert!(m.mixed[0]);
        assert!(m.precision[0].is_empty());
        m.precision[0] = "7".into();
        m.edited[0] = true;
        m.precision_revision = Some(0);
        m.apply_precision(&mut session).unwrap();
        assert_eq!(session.undo_len(), 1);
        assert!(!m.precision_pending());
        for id in &m.ids {
            let before = &scene
                .objects
                .iter()
                .find(|o| &o.id == id)
                .unwrap()
                .transform;
            let actual = &session
                .scene()
                .objects
                .iter()
                .find(|o| &o.id == id)
                .unwrap()
                .transform;
            assert_eq!(
                actual.translation,
                [7.0, before.translation[1], before.translation[2]]
            );
            assert_eq!(actual.rotation, before.rotation);
            assert_eq!(actual.scale, before.scale);
        }
        session.undo(1).unwrap();
        m.reset_precision(session.scene()).unwrap();
        m.precision[6] = "-1".into();
        m.edited[6] = true;
        m.precision_revision = Some(session.scene().revision);
        let before = session.scene().clone();
        assert!(m.apply_precision(&mut session).is_err());
        assert_eq!(session.scene(), &before);
        assert!(m.precision_pending());
        assert_eq!(m.precision[6], "-1");
        m.precision[6] = "2".into();
        session
            .rename(session.scene().revision, "left", Some("Other edit".into()))
            .unwrap();
        let before = session.scene().clone();
        assert!(m.apply_precision(&mut session).is_err());
        assert_eq!(session.scene(), &before);
        m.reset_precision(session.scene()).unwrap();
        assert!(!m.precision_pending());
        let ctx = egui::Context::default();
        m.precision[0] = "9".into();
        m.edited[0] = true;
        m.precision_revision = Some(session.scene().revision);
        m.precision_had_focus = true;
        let mut applied = false;
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                ..Default::default()
            },
            |ui| applied = m.precision_ui(ui, &mut session, true).unwrap(),
        );
        output.textures_delta.clear();
        assert!(applied);
        assert!(!m.precision_pending());
        m.precision[0] = "-".into();
        m.edited[0] = true;
        m.precision_revision = Some(session.scene().revision);
        m.precision_had_focus = true;
        let before = session.scene().clone();
        let mut error = false;
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                ..Default::default()
            },
            |ui| error = m.precision_ui(ui, &mut session, true).is_err(),
        );
        output.textures_delta.clear();
        assert!(error);
        assert_eq!(session.scene(), &before);
        assert_eq!(m.precision[0], "-");
        m.precision_had_focus = true;
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                ..Default::default()
            },
            |ui| assert!(!m.precision_ui(ui, &mut session, false).unwrap()),
        );
        output.textures_delta.clear();
        assert!(
            m.precision_pending(),
            "modal focus loss preserves the draft instead of committing or discarding it"
        );
    }

    #[test]
    fn rejected_precision_enter_keeps_keyboard_cancellation_available() {
        let mut session = Session::new(Scene::demo()).unwrap();
        let mut manipulation = Manipulation {
            ids: vec!["left".into()],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut frame = |events| {
            let mut result = Ok(false);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(440.0, 500.0))),
                    events,
                    ..Default::default()
                },
                |ui| result = manipulation.precision_ui(ui, &mut session, true),
            );
            output.textures_delta.clear();
            result
        };
        frame(vec![]).unwrap();
        frame(vec![key(egui::Key::Tab)]).unwrap();
        frame(vec![]).unwrap();
        let field = ctx
            .memory(|memory| memory.focused())
            .expect("Tab focuses a field");
        frame(vec![egui::Event::Text("-".into())]).unwrap();
        assert!(frame(vec![key(egui::Key::Enter)]).is_err());
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(field));
        frame(vec![key(egui::Key::Escape)]).unwrap();
        assert!(!manipulation.precision_pending());
        assert_eq!(session.undo_len(), 0);
    }

    // Unique new boundary: mixed geometry/light transforms share one transaction,
    // while unsupported Scale/Copy and malformed recovery cannot become partial.
    #[test]
    fn light_and_mixed_precision_gestures_preserve_live_preview_and_raw_recovery() {
        use rot_scene::{Light, Lighting};
        let mut scene = Scene::demo();
        scene.lighting = Lighting::authored_default("sun");
        let Lighting::Authored { lights, .. } = &mut scene.lighting else {
            unreachable!()
        };
        let mut point = Light::point(Some("Fill".into()));
        point.transform.translation = [2., 3., 4.];
        lights.insert("point".into(), point);
        let mut session = Session::new(scene).unwrap();
        let ids = vec!["left".into(), "sun".into(), "point".into()];
        let mut m = Manipulation {
            ids: ids.clone(),
            ..Default::default()
        };
        m.reset_precision(session.scene()).unwrap();
        assert!(!m.scale_allowed(session.scene()));
        let before = session.scene().clone();
        let mut gesture =
            Gesture::configured(&session, &ids, Tool::Translate, Pivot::Center, false).unwrap();
        let mut proxy = gesture.proxy;
        proxy.translation = (DVec3::from(proxy.translation) + DVec3::new(0.5, -0.25, 1.)).into();
        gesture.transform(session.scene(), proxy).unwrap();
        m.gesture = Some(gesture);
        // Same-revision live properties are intentional here: a transform-only
        // preview must clone current lighting, not replace it with an old map.
        let mut live = before.clone();
        let Lighting::Authored { ambient, lights } = &mut live.lighting else {
            unreachable!()
        };
        ambient.color = [0.3, 0.4, 0.5];
        lights.get_mut("point").unwrap().color = [0.1, 0.2, 0.3];
        let preview = m.transient_scene(&live).unwrap();
        assert_eq!(
            preview.objects.len(),
            before.objects.len(),
            "lights must not become geometry"
        );
        for id in &ids {
            let old = before.target_transform(id).unwrap();
            let next = preview.target_transform(id).unwrap();
            assert_eq!(
                next.translation,
                [
                    old.translation[0] + 0.5,
                    old.translation[1] - 0.25,
                    old.translation[2] + 1.
                ]
            );
            assert_eq!(next.scale, old.scale);
        }
        assert_eq!(
            preview.lighting.light("point").unwrap().color,
            [0.1, 0.2, 0.3]
        );
        let Lighting::Authored { ambient, .. } = &preview.lighting else {
            unreachable!()
        };
        assert_eq!(ambient.color, [0.3, 0.4, 0.5]);
        assert_eq!(session.scene(), &before);
        let Lighting::Authored { lights, .. } = &mut live.lighting else {
            unreachable!()
        };
        lights.remove("point");
        assert!(
            m.transient_scene(&live).is_none(),
            "missing target cancels the whole preview"
        );
        m.gesture.take().unwrap().commit(&mut session).unwrap();
        assert_eq!(session.undo_len(), 1);
        for id in ["sun", "point"] {
            assert_eq!(session.scene().target_transform(id).unwrap().scale, [1.; 3]);
        }
        let mut rotation =
            Gesture::configured(&session, &ids, Tool::Rotate, Pivot::Individual, true).unwrap();
        let mut proxy = rotation.proxy;
        proxy.rotation = (DQuat::from(proxy.rotation) * DQuat::from_rotation_y(0.25)).into();
        rotation.transform(session.scene(), proxy).unwrap();
        for (id, next) in &rotation.candidate {
            assert_eq!(
                next.translation,
                session.scene().target_transform(id).unwrap().translation
            );
            assert_eq!(
                next.scale,
                session.scene().target_transform(id).unwrap().scale
            );
        }
        rotation.commit(&mut session).unwrap();
        assert_eq!(session.undo_len(), 2);
        assert!(
            Gesture::configured(&session, &ids, Tool::Scale, Pivot::Individual, true)
                .err()
                .unwrap()
                .contains("cannot be scaled")
        );
        m.reset_precision(session.scene()).unwrap();
        m.precision[0] = "9999".into();
        m.edited[0] = true;
        m.precision[6] = "1".into();
        m.edited[6] = true;
        m.precision_revision = Some(session.scene().revision);
        let before = session.scene().clone();
        let undo = session.undo_len();
        assert!(m
            .apply_precision(&mut session)
            .unwrap_err()
            .contains("cannot be scaled"));
        assert_eq!(session.scene(), &before);
        assert_eq!(session.undo_len(), undo);
        assert_eq!(m.precision[0], "9999");
        assert_eq!(m.precision[6], "1");
        m.reset_precision(session.scene()).unwrap();
        m.precision[3] = "not-a-number".into();
        m.edited[3] = true;
        m.precision_revision = Some(session.scene().revision);
        let checkpoint = serde_json::to_value(m.snapshot_drafts()).unwrap();
        m.restore_drafts(
            session.scene(),
            serde_json::from_value(checkpoint.clone()).unwrap(),
        )
        .unwrap();
        assert_eq!(m.precision[3], "not-a-number");
        assert!(m.apply_precision(&mut session).is_err());
        assert_eq!(session.scene(), &before);
        for invalid in [
            vec!["left".into(), "sun".into(), "sun".into()],
            vec!["left".into(), "missing".into()],
        ] {
            m.ids = invalid;
            assert!(m.reset_precision(session.scene()).is_err());
            assert!(m
                .restore_drafts(
                    session.scene(),
                    serde_json::from_value(checkpoint.clone()).unwrap()
                )
                .is_err());
            assert_eq!(
                serde_json::to_value(m.snapshot_drafts()).unwrap(),
                checkpoint,
                "failed recovery keeps raw state"
            );
            assert!(m.apply_delta(&mut session).is_err());
            assert!(Gesture::begin(&session, &m.ids).is_err());
            assert_eq!(session.scene(), &before);
        }
        m.ids = ids.clone();
        m.ids.push("deleted".into());
        m.reconcile(session.scene());
        assert_eq!(m.ids, ids);
        m.reset_precision(session.scene()).unwrap();
        m.delta = ["2".into(), "0".into(), "0".into()];
        m.apply_delta(&mut session).unwrap();
        for id in &m.ids {
            assert_eq!(
                session.scene().target_transform(id).unwrap().translation[0],
                before.target_transform(id).unwrap().translation[0] + 2.
            );
        }
    }

    // Unique boundary: copied membership/mesh origins and group precision edits
    // must stay atomic, preserve untouched components and use fresh identities.
    #[test]
    fn selection_clipboard_and_delta_are_group_transactions() {
        let mut session = Session::new(Scene::demo()).unwrap();
        let mut m = Manipulation::default();
        m.select(Some("left".into()), false);
        m.select(Some("right".into()), true);
        assert_eq!(m.ids, ["left", "right"]);
        m.copy(&session, None, 1).unwrap();
        let before = session.scene().clone();
        m.paste(&mut session, None, 1).unwrap();
        assert_eq!(session.scene().objects.len(), 5);
        assert!(m
            .ids
            .iter()
            .all(|id| !before.objects.iter().any(|o| &o.id == id)));
        assert_eq!(session.undo_len(), 1);
        let copies = m.ids.clone();
        m.delta = ["1.25".into(), "0".into(), "-2".into()];
        m.apply_delta(&mut session).unwrap();
        assert_eq!(session.undo_len(), 2);
        for (id, original) in copies.iter().zip([&before.objects[0], &before.objects[2]]) {
            let actual = session
                .scene()
                .objects
                .iter()
                .find(|o| &o.id == id)
                .unwrap();
            assert_eq!(actual.transform.rotation, original.transform.rotation);
            assert_eq!(actual.transform.scale, original.transform.scale);
            assert_eq!(
                actual.transform.translation,
                [
                    original.transform.translation[0] + 1.25,
                    original.transform.translation[1],
                    original.transform.translation[2] - 2.0
                ]
            );
        }
        let revision = session.scene().revision;
        m.delta[0] = "NaN".into();
        assert!(m.apply_delta(&mut session).is_err());
        assert_eq!(session.scene().revision, revision);
        session.undo(revision).unwrap();
        session.undo(revision + 1).unwrap();
        assert_eq!(session.scene().objects, before.objects);
        m.paste(&mut session, None, 1).unwrap();
        assert!(
            m.ids.iter().all(|id| !copies.contains(id)),
            "redo identities remain reserved"
        );
        session
            .set_mesh(session.scene().revision, &m.ids[0], Some("owned".into()))
            .unwrap();
        m.copy(&session, Some(Path::new("/first")), 1).unwrap();
        let before = session.scene().clone();
        assert!(m
            .paste(&mut session, Some(Path::new("/second")), 1)
            .is_err());
        assert_eq!(session.scene(), &before);
        m.copy(&session, None, 1).unwrap();
        assert!(
            m.paste(&mut session, None, 1).is_err(),
            "unknown mesh origins cannot bind silently"
        );
        // Material identities are scoped to a document incarnation, even when
        // both documents use the same catalog root and the same material ID.
        let mut source_scene = Scene::demo();
        source_scene.objects.truncate(2);
        for object in &mut source_scene.objects {
            object.material = Some("paint".into());
        }
        let copied = OpaqueMaterial {
            tint: [0.2, 0.4, 0.8],
            ..Default::default()
        };
        source_scene
            .materials
            .insert("paint".into(), copied.clone());
        let mut source = Session::new(source_scene).unwrap();
        let mut clipboard = Manipulation {
            ids: vec!["left".into(), "center".into()],
            ..Default::default()
        };
        let root = Some(Path::new("/shared"));
        clipboard.copy(&source, root, 10).unwrap();
        let edited = OpaqueMaterial {
            tint: [0.8, 0.4, 0.2],
            ..Default::default()
        };
        source.set_material(0, "paint", edited.clone()).unwrap();
        clipboard.paste(&mut source, root, 10).unwrap();
        assert_eq!(source.scene().materials.len(), 1);
        assert_eq!(source.scene().materials["paint"], edited);
        assert!(clipboard.ids.iter().all(|id| {
            source
                .scene()
                .objects
                .iter()
                .any(|o| &o.id == id && o.material.as_deref() == Some("paint"))
        }));
        let mut destination_scene = Scene::empty("another-document");
        destination_scene
            .materials
            .insert("paint".into(), OpaqueMaterial::default());
        let mut destination = Session::new(destination_scene).unwrap();
        clipboard.paste(&mut destination, root, 11).unwrap();
        let imported = destination.scene().objects[0].material.clone().unwrap();
        assert_ne!(imported, "paint");
        assert_eq!(
            destination.scene().objects[1].material.as_deref(),
            Some(imported.as_str())
        );
        assert_eq!(destination.scene().materials[&imported], copied);
        assert_eq!(
            destination.scene().materials["paint"],
            OpaqueMaterial::default()
        );
        assert_eq!(destination.undo_len(), 1);
        destination.undo(1).unwrap();
        assert!(destination.scene().objects.is_empty());
        assert!(!destination.scene().materials.contains_key(&imported));
        destination.redo(2).unwrap();
        assert_eq!(destination.scene().materials[&imported], copied);
        // Removing the original same-document definition never silently binds
        // the stored snapshot to another historical identity on the next paste.
        let owners: Vec<_> = source
            .scene()
            .objects
            .iter()
            .map(|o| o.id.clone())
            .collect();
        for id in owners {
            source
                .assign_material(source.scene().revision, &id, None)
                .unwrap();
        }
        source
            .remove_material(source.scene().revision, "paint")
            .unwrap();
        clipboard.paste(&mut source, root, 10).unwrap();
        let restored_id = source
            .scene()
            .objects
            .iter()
            .find(|o| o.id == clipboard.ids[0])
            .unwrap()
            .material
            .clone()
            .unwrap();
        assert_ne!(restored_id, "paint");
        assert_eq!(source.scene().materials[&restored_id], copied);
        let mut full_scene = Scene::empty("full");
        full_scene.objects = (0..rot_scene::MAX_OBJECTS)
            .map(|n| Object::cube(format!("full-{n}"), None))
            .collect();
        let mut full = Session::new(full_scene).unwrap();
        let before = full.snapshot_bytes().unwrap();
        let selection = clipboard.ids.clone();
        let stored = serde_json::to_vec(clipboard.clipboard.as_ref().unwrap()).unwrap();
        assert!(clipboard.paste(&mut full, root, 20).is_err());
        assert_eq!(full.snapshot_bytes().unwrap(), before);
        assert_eq!(clipboard.ids, selection);
        assert_eq!(
            serde_json::to_vec(clipboard.clipboard.as_ref().unwrap()).unwrap(),
            stored
        );
        clipboard.clipboard.as_mut().unwrap().version = 1;
        assert!(clipboard.paste(&mut full, root, 20).is_err());
        clipboard.clipboard.as_mut().unwrap().version = 2;
        // Texture references require catalog-root confinement even without meshes.
        source
            .set_material(
                source.scene().revision,
                &restored_id,
                OpaqueMaterial {
                    base_color_texture: Some("missing-but-authored-texture".into()),
                    ..copied
                },
            )
            .unwrap();
        clipboard.copy(&source, root, 10).unwrap();
        assert!(clipboard
            .paste(&mut destination, Some(Path::new("/other")), 11)
            .is_err());
        clipboard.copy(&source, None, 10).unwrap();
        assert!(clipboard.paste(&mut destination, None, 11).is_err());

        // Light/mixed clipboard ownership: preserve interleaved selection and
        // active target, but never copy ambient or manufacture runtime geometry.
        let mut scene = Scene::demo();
        scene.objects.truncate(1);
        let mut point = Light::point(Some("Copied point".into()));
        point.enabled = false;
        point.color = [0.2, 0.4, 0.8];
        scene.lighting = Lighting::Authored {
            ambient: Ambient {
                color: [0.3, 0.4, 0.5],
                intensity: 0.07,
            },
            lights: BTreeMap::from([
                (
                    "source-sun".into(),
                    Light::directional(Some("Copied sun".into())),
                ),
                ("source-point".into(), point.clone()),
            ]),
        };
        let source = Session::new(scene).unwrap();
        let mut mixed = Manipulation {
            ids: vec!["source-point".into(), "left".into(), "source-sun".into()],
            ..Default::default()
        };
        mixed.copy(&source, Some(Path::new("/source")), 1).unwrap();
        assert_eq!(mixed.clipboard.as_ref().unwrap().version, 3);
        let stored = serde_json::to_value(mixed.clipboard.as_ref().unwrap()).unwrap();
        let source_bytes = source.snapshot_bytes().unwrap();
        let oversized_root = PathBuf::from("x".repeat(256 * 1024));
        assert!(mixed.copy(&source, Some(&oversized_root), 1).is_err());
        assert_eq!(
            serde_json::to_value(mixed.clipboard.as_ref().unwrap()).unwrap(),
            stored
        );
        for invalid in [
            vec!["source-point".into(), "source-point".into()],
            vec!["left".into(), "missing".into()],
        ] {
            mixed.ids = invalid.clone();
            assert!(mixed.copy(&source, None, 1).is_err());
            assert_eq!(mixed.ids, invalid);
            assert_eq!(
                serde_json::to_value(mixed.clipboard.as_ref().unwrap()).unwrap(),
                stored
            );
            assert_eq!(source.snapshot_bytes().unwrap(), source_bytes);
        }
        let mut destination = Session::new(Scene::empty("mixed-target")).unwrap();
        mixed
            .paste(&mut destination, Some(Path::new("/other")), 2)
            .unwrap();
        assert_eq!(destination.scene().objects.len(), 1);
        assert_eq!(destination.scene().lighting.light_count(), 2);
        assert_eq!(mixed.ids.len(), 3);
        assert_eq!(
            destination.scene().lighting.light(&mixed.ids[0]),
            Some(&point)
        );
        assert_eq!(destination.scene().objects[0].id, mixed.ids[1]);
        assert!(destination.scene().lighting.light(&mixed.ids[2]).is_some());
        assert_eq!(mixed.selected(), Some(mixed.ids[2].clone()));
        assert_eq!(
            mixed.paste_created_lights().len(),
            2,
            "incoming Sun avoids a second promoted Sun"
        );
        let Lighting::Authored { ambient, .. } = &destination.scene().lighting else {
            unreachable!()
        };
        assert_eq!(
            ambient,
            &Ambient::default(),
            "source ambient is never copied"
        );
        assert_eq!(destination.undo_len(), 1);
        let first_ids = mixed.ids.clone();
        destination.undo(1).unwrap();
        assert!(destination.scene().lighting.is_legacy());
        mixed.paste(&mut destination, None, 2).unwrap();
        assert!(
            mixed.ids.iter().all(|id| !first_ids.contains(id)),
            "all mixed redo identities stay reserved"
        );
        let mut existing_sun = Session::new(Scene::authored_empty("existing-sun")).unwrap();
        let before = existing_sun.snapshot_bytes().unwrap();
        let selection = mixed.ids.clone();
        assert!(mixed.paste(&mut existing_sun, None, 2).is_err());
        assert_eq!(existing_sun.snapshot_bytes().unwrap(), before);
        assert_eq!(
            mixed.ids, selection,
            "Sun capacity rejects the whole mixed group"
        );

        // A point-only paste promotes Legacy explicitly; selection contains the
        // incoming point while the receipt exposes the additional counted Sun.
        mixed.ids = vec!["source-point".into()];
        mixed.copy(&source, None, 1).unwrap();
        let mut legacy = Session::new(Scene::empty("point-only")).unwrap();
        mixed.paste(&mut legacy, None, 3).unwrap();
        assert!(legacy.scene().objects.is_empty());
        assert_eq!(mixed.ids.len(), 1);
        assert_eq!(mixed.paste_created_lights().len(), 2);
        assert_eq!(legacy.scene().lighting.light_count(), 2);
        assert!(mixed.paste_created_lights().iter().all(|id| legacy
            .scene()
            .lighting
            .light(id)
            .is_some()));
        let mut full_lights = Scene::authored_empty("full-lights");
        let Lighting::Authored { lights, .. } = &mut full_lights.lighting else {
            unreachable!()
        };
        for index in 0..rot_scene::MAX_POINT_LIGHTS {
            let mut disabled = Light::point(None);
            disabled.enabled = false;
            lights.insert(format!("disabled-{index}"), disabled);
        }
        let mut nearly_full = Scene::empty("promotion-overflow");
        nearly_full.objects = (0..rot_scene::MAX_OBJECTS - 1)
            .map(|index| Object::cube(format!("geometry-{index}"), None))
            .collect();
        let previous_receipt = mixed.paste_created_lights().to_vec();
        let previous_selection = mixed.ids.clone();
        let stored = serde_json::to_value(mixed.clipboard.as_ref().unwrap()).unwrap();
        for scene in [full_lights, nearly_full] {
            let mut full = Session::new(scene).unwrap();
            let before = full.snapshot_bytes().unwrap();
            assert!(mixed.paste(&mut full, None, 4).is_err());
            assert_eq!(full.snapshot_bytes().unwrap(), before);
            assert_eq!(mixed.ids, previous_selection);
            assert_eq!(mixed.paste_created_lights(), previous_receipt.as_slice());
            assert_eq!(
                serde_json::to_value(mixed.clipboard.as_ref().unwrap()).unwrap(),
                stored
            );
        }
        // A corrupt selection order or cross-kind ID must not apply a valid
        // subset, even if fresh destination IDs would hide that source defect.
        mixed.clipboard.as_mut().unwrap().target_order[0] = "missing".into();
        let before = legacy.snapshot_bytes().unwrap();
        assert!(mixed.paste(&mut legacy, None, 3).is_err());
        assert_eq!(legacy.snapshot_bytes().unwrap(), before);
        assert_eq!(mixed.ids, previous_selection);
        mixed.ids = vec!["left".into(), "source-point".into()];
        mixed.copy(&source, None, 1).unwrap();
        let clipboard = mixed.clipboard.as_mut().unwrap();
        clipboard.objects[0].id = "source-point".into();
        assert!(mixed.paste(&mut legacy, None, 3).is_err());
        assert_eq!(legacy.snapshot_bytes().unwrap(), before);
        // Geometry-only payloads keep their prior version2 shape and never
        // promote a Legacy destination merely because their source had lights.
        mixed.ids = vec!["left".into()];
        mixed.copy(&source, None, 1).unwrap();
        let geometry = serde_json::to_value(mixed.clipboard.as_ref().unwrap()).unwrap();
        assert_eq!(geometry["version"], 2);
        assert!(geometry.get("lights").is_none() && geometry.get("target_order").is_none());
        let mut geometry_only = Session::new(Scene::empty("geometry-only")).unwrap();
        mixed.paste(&mut geometry_only, None, 5).unwrap();
        assert!(geometry_only.scene().lighting.is_legacy());
        assert!(mixed.paste_created_lights().is_empty());
    }

    // Unique UI boundary: the real toolkit's result stream previews only until
    // release, then commits exactly one authored group; Escape/focus loss cancel.
    #[test]
    fn real_off_axis_gizmo_commits_once_and_cancels_without_history() {
        for orthographic in [false, true] {
            let rect = Rect::from_min_max(Pos2::new(173.0, 91.0), Pos2::new(973.0, 691.0));
            let yaw = 0.65_f64;
            let pitch = 0.45_f64;
            let eye = DVec3::new(
                yaw.sin() * pitch.cos(),
                pitch.sin(),
                yaw.cos() * pitch.cos(),
            ) * 8.0;
            let view = DMat4::look_at_rh(eye, DVec3::ZERO, DVec3::Y);
            let projection = if orthographic {
                DMat4::orthographic_rh_gl(-5.0, 5.0, -3.75, 3.75, 0.008, 800.0)
            } else {
                DMat4::perspective_rh_gl(45_f64.to_radians(), 800.0 / 600.0, 0.008, 800.0)
            };
            let median = DVec3::new(2.0, 1.0, -1.0);
            let scale =
                (projection * view * median.extend(1.0)).w / projection.x_axis.x / 800.0 * 2.0;
            let project = |world: DVec3| {
                let ndc = (projection * view).project_point3(world);
                Pos2::new(
                    rect.center().x + (ndc.x * 400.0) as f32,
                    rect.center().y - (ndc.y * 300.0) as f32,
                )
            };
            let start = project(median + DVec3::X * scale * 40.0);
            let end = project(median + DVec3::X * scale * 65.0);
            let mut scene = Scene::demo();
            scene.objects.truncate(2);
            scene.objects[0].transform.translation = [2.0, 1.0, 0.0];
            scene.objects[0].transform.rotation = [0.0, 0.7, 0.0];
            scene.objects[1].transform.translation = [2.0, 1.0, -2.0];
            let ctx = egui::Context::default();
            let viewport_enabled = std::cell::Cell::new(true);
            let frame = |m: &mut Manipulation,
                         session: &mut Session,
                         events: Vec<Event>,
                         focused| {
                let mut outcome = Ok(false);
                let mut viewport_clicked = false;
                let mut output = ctx.run_ui(
                    RawInput {
                        focused,
                        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(1200.0, 800.0))),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        if m.active() {
                            let before = serde_json::to_value(m.snapshot_drafts()).unwrap();
                            let generation = m.draft_generation();
                            let mut inspector = ui.new_child(egui::UiBuilder::new().max_rect(
                                Rect::from_min_max(Pos2::new(990.0, 0.0), Pos2::new(1200.0, 800.0)),
                            ));
                            assert!(!m.precision_ui(&mut inspector, session, true).unwrap());
                            assert_eq!(
                                serde_json::to_value(m.snapshot_drafts()).unwrap(),
                                before,
                                "live inspector must not mutate recovery drafts"
                            );
                            assert_eq!(m.draft_generation(), generation);
                        }
                        let response = ui
                            .add_enabled_ui(viewport_enabled.get(), |ui| {
                                ui.interact(
                                    rect,
                                    ui.scope_id().with("viewport"),
                                    egui::Sense::click_and_drag(),
                                )
                            })
                            .inner;
                        viewport_clicked = response.clicked();
                        outcome = m.draw(
                            ui,
                            &rot_render::ViewportInteraction {
                                player_content: None,
                                receipt: Default::default(),
                                rect,
                                response,
                                picked: None,
                                box_selection: None,
                                fit_attempted: false,
                                fit_error: None,
                                view: view.to_cols_array_2d().map(|row| row.map(|v| v as f32)),
                                projection: projection
                                    .to_cols_array_2d()
                                    .map(|row| row.map(|v| v as f32)),
                                gizmo_projection: projection
                                    .to_cols_array_2d()
                                    .map(|row| row.map(|v| v as f32)),
                            },
                            session,
                        );
                    },
                );
                output.textures_delta.clear();
                assert!(
                    !output.shapes.is_empty(),
                    "selected gizmo remains visible even when input is blocked"
                );
                (viewport_clicked, outcome.unwrap())
            };
            let mut session = Session::new(scene.clone()).unwrap();
            let mut m = Manipulation {
                local: true,
                ids: scene.objects.iter().map(|o| o.id.clone()).collect(),
                ..Default::default()
            };
            let pointer = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            // A selected gizmo must not create an invisible cursor widget that
            // steals ordinary object/empty-space clicks from the viewport.
            let off_handle = rect.min + egui::vec2(24.0, 24.0);
            for _ in 0..2 {
                frame(
                    &mut m,
                    &mut session,
                    vec![Event::PointerMoved(off_handle)],
                    true,
                );
                frame(
                    &mut m,
                    &mut session,
                    vec![Event::PointerMoved(off_handle)],
                    true,
                );
                frame(&mut m, &mut session, vec![pointer(off_handle, true)], true);
                let (clicked, owned) =
                    frame(&mut m, &mut session, vec![pointer(off_handle, false)], true);
                assert!(
                    clicked,
                    "off-handle viewport click must reach object selection"
                );
                assert!(!owned, "only a real handle may own a viewport click");
                assert!(!m.active());
                assert_eq!(session.scene(), &scene);
                assert_eq!(session.undo_len(), 0);
            }
            m.reset_precision(session.scene()).unwrap();
            // A zero-motion handle press owns release without touching history.
            frame(&mut m, &mut session, vec![Event::PointerMoved(start)], true);
            frame(&mut m, &mut session, vec![Event::PointerMoved(start)], true);
            let (_, owned) = frame(&mut m, &mut session, vec![pointer(start, true)], true);
            assert!(owned && m.active());
            let (_, owned) = frame(&mut m, &mut session, vec![pointer(start, false)], true);
            assert!(owned && !m.active());
            assert_eq!(session.undo_len(), 0);
            assert!(m.preview_precision().is_none());
            // Fast input may coalesce press and release into one egui frame.
            let (_, owned) = frame(
                &mut m,
                &mut session,
                vec![pointer(start, true), pointer(start, false)],
                true,
            );
            assert!(
                owned && !m.active(),
                "coalesced handle click must consume release"
            );
            assert_eq!(session.undo_len(), 0);
            frame(
                &mut m,
                &mut session,
                vec![Event::PointerMoved(off_handle)],
                true,
            );
            frame(
                &mut m,
                &mut session,
                vec![Event::PointerMoved(off_handle)],
                true,
            );
            let (clicked, owned) = frame(
                &mut m,
                &mut session,
                vec![pointer(off_handle, true), pointer(off_handle, false)],
                true,
            );
            assert!(
                clicked && !owned,
                "coalesced off-handle click must still select"
            );
            viewport_enabled.set(false);
            frame(&mut m, &mut session, vec![Event::PointerMoved(start)], true);
            frame(&mut m, &mut session, vec![Event::PointerMoved(start)], true);
            frame(&mut m, &mut session, vec![pointer(start, true)], true);
            assert!(
                !m.active(),
                "disabled viewport cannot authorize a handle press"
            );
            frame(&mut m, &mut session, vec![pointer(start, false)], true);
            viewport_enabled.set(true);
            frame(&mut m, &mut session, vec![Event::PointerMoved(start)], true);
            frame(&mut m, &mut session, vec![pointer(start, true)], true);
            assert!(m.active());
            frame(&mut m, &mut session, vec![Event::PointerMoved(end)], true);
            let (display, mixed) = m.preview_precision().unwrap();
            let candidate = &m.gesture.as_ref().unwrap().candidate[0].1;
            assert_eq!(display[0], candidate.translation[0].to_string());
            assert_ne!(
                display[0], m.precision[0],
                "existing inspector fields must show candidate, not authored baseline"
            );
            assert!(
                mixed[2] && display[2].is_empty(),
                "mixed selection stays mixed during drag"
            );
            assert_eq!(session.scene(), &scene);
            assert_eq!(session.undo_len(), 0);
            frame(&mut m, &mut session, vec![pointer(end, false)], true);
            assert!(!m.active());
            assert!(m.preview_precision().is_none());
            assert_eq!(
                session.scene().objects[0].transform.translation[0].to_string(),
                display[0]
            );
            assert_eq!(session.undo_len(), 1);
            let delta = session.scene().objects[0].transform.translation[0]
                - scene.objects[0].transform.translation[0];
            assert!((delta - (scale * 25.0) as f32).abs() < 1e-3);
            assert!(
                (session.scene().objects[1].transform.translation[0]
                    - scene.objects[1].transform.translation[0]
                    - delta)
                    .abs()
                    < 1e-5
            );
            session.undo(1).unwrap();
            for cancel in [false, true] {
                frame(&mut m, &mut session, vec![Event::PointerMoved(start)], true);
                frame(&mut m, &mut session, vec![Event::PointerMoved(start)], true);
                frame(&mut m, &mut session, vec![pointer(start, true)], true);
                assert!(m.active());
                frame(&mut m, &mut session, vec![Event::PointerMoved(end)], true);
                let events = if cancel {
                    vec![Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }]
                } else {
                    vec![]
                };
                frame(&mut m, &mut session, events, cancel);
                assert!(!m.active());
                assert!(
                    m.preview_precision().is_none(),
                    "cancel returns inspector to authored values"
                );
                assert_eq!(session.scene().objects, scene.objects);
                assert_eq!(session.undo_len(), 0);
                frame(&mut m, &mut session, vec![pointer(end, false)], true);
            }
            let snap_end = project(median + DVec3::X * scale * 120.0);
            m.snap = true;
            m.snap_distance = 0.5;
            frame(&mut m, &mut session, vec![Event::PointerMoved(start)], true);
            frame(&mut m, &mut session, vec![Event::PointerMoved(start)], true);
            frame(&mut m, &mut session, vec![pointer(start, true)], true);
            frame(
                &mut m,
                &mut session,
                vec![Event::PointerMoved(snap_end)],
                true,
            );
            frame(&mut m, &mut session, vec![pointer(snap_end, false)], true);
            let snapped = session.scene().objects[0].transform.translation[0]
                - scene.objects[0].transform.translation[0];
            assert!(snapped.abs() > 0.1);
            assert!((snapped / 0.5 - (snapped / 0.5).round()).abs() < 1e-4);
            session.undo(session.scene().revision).unwrap();
            for tool in [Tool::Rotate, Tool::Scale] {
                m.tool = tool;
                m.local = false;
                m.pivot = Pivot::Center;
                let center = project(median);
                let ring_start = center + egui::vec2(82.0, 0.0);
                let ring_end = if tool == Tool::Rotate {
                    center + egui::vec2(0.0, 82.0)
                } else {
                    center + egui::vec2(123.0, 0.0)
                };
                frame(
                    &mut m,
                    &mut session,
                    vec![Event::PointerMoved(ring_start)],
                    true,
                );
                frame(
                    &mut m,
                    &mut session,
                    vec![Event::PointerMoved(ring_start)],
                    true,
                );
                frame(&mut m, &mut session, vec![pointer(ring_start, true)], true);
                assert!(
                    m.active(),
                    "{tool:?} ring must start a real toolkit gesture"
                );
                frame(
                    &mut m,
                    &mut session,
                    vec![Event::PointerMoved(ring_end)],
                    true,
                );
                assert_eq!(
                    session.scene().objects,
                    scene.objects,
                    "tool preview must not mutate authored objects"
                );
                frame(&mut m, &mut session, vec![pointer(ring_end, false)], true);
                assert_eq!(session.undo_len(), 1);
                let actual = &session.scene().objects[0].transform;
                if tool == Tool::Rotate {
                    assert_ne!(actual.rotation, scene.objects[0].transform.rotation);
                    assert_eq!(actual.scale, scene.objects[0].transform.scale);
                } else {
                    assert_eq!(actual.rotation, scene.objects[0].transform.rotation);
                    assert!((actual.scale[0] - 1.5).abs() < 1e-4);
                }
                session.undo(session.scene().revision).unwrap();
            }
            // A stale revision cannot apply a captured candidate over another edit.
            let mut gesture = Gesture::begin(&session, &m.ids).unwrap();
            gesture.candidate[0].1.translation[0] += 1.0;
            session
                .rename(session.scene().revision, "left", Some("Changed".into()))
                .unwrap();
            assert!(gesture.commit(&mut session).is_err());
        }
    }
}
