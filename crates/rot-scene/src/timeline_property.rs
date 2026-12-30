//! Property tracks: a Timeline keying one number, whole number, toggle or
//! colour field of one component. A track names its component by ID and its
//! field by the name the component catalog and `scene_components_edit` use.
//!
//! The fields come from `rot_assets::runtime_fields`, the table of fields a
//! game can set while it runs: every entry that is not text can be keyed, and
//! a track writes where the entry says the script setter writes.
use std::collections::BTreeMap;
use std::sync::OnceLock;

use rot_assets::runtime_fields::{self, RuntimeField, ValueKind, WriteLands};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::component_scene::{
    CameraView, Component, ComponentInstance, ComponentScene, TransformLens,
};
use crate::timeline::{
    curve_problem, CurveHandles, TimelineEase, MAX_TIMELINE_KEYS, MAX_TIMELINE_TRACKS,
};
use crate::SceneError;
use crate::{AreaShape, LightKind};

/// Longest field name a track may hold, in bytes.
pub const MAX_PROPERTY_FIELD: usize = 128;

/// The fields a track can key, in the table's order: every field a game can
/// set while it runs that holds a number, whole number, toggle or colour.
pub fn keyable_fields() -> impl Iterator<Item = &'static RuntimeField> {
    runtime_fields::RUNTIME_FIELDS
        .iter()
        .filter(|entry| entry.kind != ValueKind::Text)
}

/// A keyed value: a toggle, a number (whole numbers too), or a colour of
/// three or four channels as the field stores it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TimelineValue {
    Toggle(bool),
    Number(f32),
    Rgb([f32; 3]),
    Rgba([f32; 4]),
}

impl TimelineValue {
    fn finite(&self) -> bool {
        match self {
            Self::Toggle(_) => true,
            Self::Number(value) => value.is_finite(),
            Self::Rgb(channels) => channels.iter().all(|value| value.is_finite()),
            Self::Rgba(channels) => channels.iter().all(|value| value.is_finite()),
        }
    }

    pub(crate) fn fits(&self, kind: FieldKind) -> bool {
        matches!(
            (self, kind),
            (Self::Toggle(_), FieldKind::Toggle)
                | (Self::Number(_), FieldKind::Number | FieldKind::Whole)
                | (Self::Rgb(_), FieldKind::Rgb)
                | (Self::Rgba(_), FieldKind::Rgba)
        )
    }

    fn to_json(&self) -> Value {
        match self {
            Self::Toggle(value) => Value::Bool(*value),
            Self::Number(value) => serde_json::json!(value),
            Self::Rgb(channels) => serde_json::json!(channels),
            Self::Rgba(channels) => serde_json::json!(channels),
        }
    }

    fn from_json(value: &Value, kind: FieldKind) -> Option<Self> {
        let number = |value: &Value| value.as_f64().map(|value| value as f32);
        let channels = |count: usize| -> Option<Vec<f32>> {
            let list = value.as_array().filter(|list| list.len() == count)?;
            list.iter().map(number).collect()
        };
        Some(match kind {
            FieldKind::Toggle => Self::Toggle(value.as_bool()?),
            FieldKind::Number | FieldKind::Whole => Self::Number(number(value)?),
            FieldKind::Rgb => Self::Rgb(channels(3)?.try_into().ok()?),
            FieldKind::Rgba => Self::Rgba(channels(4)?.try_into().ok()?),
        })
    }
}

/// A value at a moment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelinePropertyKey {
    pub time: f32,
    pub value: TimelineValue,
    /// Shapes the stretch from this key to the next. Toggles and whole
    /// numbers always step.
    #[serde(default, skip_serializing_if = "is_linear")]
    pub ease: TimelineEase,
    /// The handles when the ease is `curve`; written only then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<CurveHandles>,
}

fn is_linear(ease: &TimelineEase) -> bool {
    *ease == TimelineEase::Linear
}

/// The keys for one field of one component.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelinePropertyTrack {
    /// ID of the object holding the component.
    pub target: String,
    /// ID of the component, which picks one of several of a kind.
    pub component: String,
    /// The field's catalog name, such as `intensity`; a nested field is
    /// written with a dot, as `view.vertical_fov_degrees`.
    pub field: String,
    pub keys: Vec<TimelinePropertyKey>,
}

/// What a keyable field holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Number,
    Whole,
    Toggle,
    Rgb,
    Rgba,
}

/// A keyable field: its kind and the range values are held to (each
/// channel's, for a colour).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyableField {
    pub kind: FieldKind,
    pub range: Option<(f32, f32)>,
}

impl KeyableField {
    /// The value held to the field's range, a whole number rounded.
    pub fn clamp(&self, value: TimelineValue) -> TimelineValue {
        let clamp = |value: f32| match self.range {
            Some((min, max)) => value.clamp(min, max),
            None => value,
        };
        match value {
            TimelineValue::Number(value) if self.kind == FieldKind::Whole => {
                TimelineValue::Number(clamp(value.round()))
            }
            TimelineValue::Number(value) => TimelineValue::Number(clamp(value)),
            TimelineValue::Rgb(channels) => TimelineValue::Rgb(channels.map(clamp)),
            TimelineValue::Rgba(channels) => TimelineValue::Rgba(channels.map(clamp)),
            toggle @ TimelineValue::Toggle(_) => toggle,
        }
    }
}

/// Why a field cannot be keyed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotKeyable {
    /// The component kind has no field by that name.
    Unknown,
    /// The field holds something other than a number, whole number, toggle
    /// or colour; the catalog's name for what it holds.
    Kind(String),
    /// The field cannot change while the game runs: no script setter and no
    /// track writes it.
    NotPlayed,
}

impl std::fmt::Display for NotKeyable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown => f.write_str("the component has no such field"),
            Self::Kind(kind) => write!(
                f,
                "it holds {kind}; only numbers, whole numbers, toggles and colours can be keyed"
            ),
            Self::NotPlayed => f.write_str("it cannot change during Play"),
        }
    }
}

fn catalog() -> &'static Value {
    static CATALOG: OnceLock<Value> = OnceLock::new();
    CATALOG.get_or_init(crate::component_catalog::catalog)
}

/// A field's catalog entry: the component kind's fields, then each part of
/// a dotted name.
fn catalog_entry(component_type: &str, field: &str) -> Option<&'static Value> {
    let mut entry = catalog().get(component_type)?;
    for part in field.split('.') {
        entry = entry.get(part)?;
    }
    entry.get("kind").is_some().then_some(entry)
}

/// The first `min..max` in a catalog range text, such as "0..16" or "Each
/// channel 0..1".
#[cfg(test)]
fn numeric_range(text: &str) -> Option<(f32, f32)> {
    let bytes = text.as_bytes();
    let number_char = |byte: u8| byte.is_ascii_digit() || byte == b'.' || byte == b'-';
    let mut search = 0;
    while let Some(found) = text[search..].find("..") {
        let at = search + found;
        let mut start = at;
        while start > 0 && number_char(bytes[start - 1]) {
            start -= 1;
        }
        let mut end = at + 2;
        while end < bytes.len() && number_char(bytes[end]) {
            end += 1;
        }
        let min = text[start..at].parse::<f32>();
        let max = text[at + 2..end].trim_end_matches('.').parse::<f32>();
        if let (Ok(min), Ok(max)) = (min, max) {
            if min <= max {
                return Some((min, max));
            }
        }
        search = at + 2;
    }
    None
}

/// Whether a field of a component kind can be keyed, and how: the runtime
/// field table says which, the component catalog whether a colour has three
/// channels or four.
pub fn keyable(component_type: &str, field: &str) -> Result<KeyableField, NotKeyable> {
    let catalog_kind = match catalog_entry(component_type, field) {
        Some(found) => Some(found["kind"].as_str().unwrap_or_default()),
        // A Rect Transform's position and size have no catalog entry.
        None if rect_placement(component_type, field) => None,
        None => return Err(NotKeyable::Unknown),
    };
    if let Some(other) = catalog_kind
        .filter(|kind| !matches!(*kind, "number" | "integer" | "boolean" | "RGB" | "RGBA"))
    {
        return Err(NotKeyable::Kind(other.to_owned()));
    }
    let entry =
        runtime_fields::runtime_field(component_type, field).ok_or(NotKeyable::NotPlayed)?;
    let kind = match entry.kind {
        ValueKind::Number => FieldKind::Number,
        ValueKind::Whole => FieldKind::Whole,
        ValueKind::Toggle => FieldKind::Toggle,
        ValueKind::Color if catalog_kind == Some("RGBA") => FieldKind::Rgba,
        ValueKind::Color => FieldKind::Rgb,
        ValueKind::Text => return Err(NotKeyable::Kind("string".into())),
    };
    let range = entry.range.map(|(low, high)| (low as f32, high as f32));
    Ok(KeyableField { kind, range })
}

/// Whether a field is one of a Rect Transform's position and size numbers,
/// which its file stores as anchors and offsets.
fn rect_placement(component_type: &str, field: &str) -> bool {
    component_type == "ui_rect" && runtime_fields::RECT_PLACEMENT.contains(&field)
}

/// The runtime field entry of a keyable field.
pub fn entry(component_type: &str, field: &str) -> Option<&'static RuntimeField> {
    runtime_fields::runtime_field(component_type, field)
        .filter(|entry| entry.kind != ValueKind::Text)
}

/// Every field of a component kind with its catalog name and whether it can
/// be keyed: the catalog's fields in its order, each followed by the nested
/// fields it describes (a camera view's, and its clip's), then the fields a
/// script can set that the catalog does not list, such as `enabled` and a
/// Rect Transform's numbers. `id` and `type` are left out.
pub fn fields(component_type: &str) -> Vec<(String, Result<KeyableField, NotKeyable>)> {
    let mut fields = Vec::new();
    let push = |name: String, fields: &mut Vec<_>| {
        let result = keyable(component_type, &name);
        fields.push((name, result));
    };
    if let Some(entries) = catalog().get(component_type).and_then(Value::as_object) {
        for (name, entry) in entries {
            if matches!(name.as_str(), "id" | "enabled" | "type") {
                continue;
            }
            push(name.clone(), &mut fields);
            let Some(nested) = entry.as_object() else {
                continue;
            };
            for (part, value) in nested {
                if value.get("kind").is_some() {
                    push(format!("{name}.{part}"), &mut fields);
                } else if let Some(deeper) = value.as_object() {
                    // A group of fields, such as a view's clip planes.
                    for (inner, value) in deeper {
                        if value.get("kind").is_some() {
                            push(format!("{name}.{part}.{inner}"), &mut fields);
                        }
                    }
                }
            }
        }
    }
    for entry in runtime_fields::fields_of(component_type) {
        if !fields.iter().any(|(name, _)| name == entry.field) {
            push(entry.field.to_owned(), &mut fields);
        }
    }
    fields
}

/// The catalog's name for a component's kind, as its `type` is written.
pub fn component_type(component: &Component) -> &'static str {
    match component {
        Component::AudioSource(_) => "audio_source",
        Component::AudioListener => "audio_listener",
        Component::KeepAcrossScenes => "keep_across_scenes",
        Component::ParticleSystem(_) => "particle_system",
        Component::SpriteRenderer(_) => "sprite_renderer",
        Component::Tilemap(_) => "tilemap",
        Component::Water(_) => "water",
        Component::Decal(_) => "decal",
        Component::LensFlare(_) => "lens_flare",
        Component::Light2d(_) => "light_2d",
        Component::LineRenderer(_) => "line_renderer",
        Component::TrailRenderer(_) => "trail_renderer",
        Component::ReflectionProbe(_) => "reflection_probe",
        Component::LightProbe(_) => "light_probe",
        Component::LightProbeVolume(_) => "light_probe_volume",
        Component::UiCanvas(_) => "ui_canvas",
        Component::UiRect(_) => "ui_rect",
        Component::UiText(_) => "ui_text",
        Component::UiImage(_) => "ui_image",
        Component::UiButton(_) => "ui_button",
        Component::UiSlider(_) => "ui_slider",
        Component::UiInputField(_) => "ui_input_field",
        Component::UiToggle(_) => "ui_toggle",
        Component::UiDropdown(_) => "ui_dropdown",
        Component::UiOnScreenControl(_) => "ui_on_screen_control",
        Component::UiLayout(_) => "ui_layout",
        Component::NavAgent(_) => "nav_agent",
        Component::NavLink(_) => "nav_link",
        Component::NavArea(_) => "nav_area",
        Component::NavObstacle(_) => "nav_obstacle",
        Component::AiController(_) => "ai_controller",
        Component::BehaviorTree(_) => "behavior_tree",
        Component::NetSync(_) => "net_sync",
        Component::Timeline(_) => "timeline",
        Component::Foliage(_) => "foliage",
        Component::TwoBoneIk(_) => "two_bone_ik",
        Component::LookAt(_) => "look_at",
        Component::Vehicle(_) => "vehicle",
        Component::AudioReverbZone(_) => "audio_reverb_zone",
        Component::PostProcessVolume(_) => "post_process_volume",
        Component::CameraArea(_) => "camera_area",
        Component::ForceVolume(_) => "force_volume",
        Component::WindZone(_) => "wind_zone",
        Component::Breakable(_) => "breakable",
        Component::AnimationPlayer(_) => "animation_player",
        Component::Path(_) => "path",
        Component::PathMesh(_) => "path_mesh",
        Component::TargetGroup(_) => "target_group",
        Component::WorldPart(_) => "world_part",
        Component::Camera { .. } => "camera",
        Component::Animator { .. } => "animator",
        Component::Script { .. } => "script",
        Component::MeshRenderer { .. } => "mesh_renderer",
        Component::Light { .. } => "light",
        Component::Collider { .. } => "collider",
        Component::RigidBody { .. } => "rigid_body",
        Component::Joint { .. } => "joint",
        Component::CharacterController { .. } => "character_controller",
        Component::Skin { .. } => "skin",
    }
}

/// Whether the component holds the field now. A camera's field of view is
/// there only while its view is a Transform Perspective, its size only while
/// it is a Transform Orthographic and its clip planes only on a Transform
/// view; a light has its range unless it is directional, its spot angle only
/// as a spot light, and its width and height or its radius only as an area
/// light of that shape.
pub fn holds(component: &Component, field: &str) -> bool {
    match (component, field) {
        (Component::Camera { view, .. }, "view.vertical_fov_degrees") => {
            matches!(view, CameraView::Transform(TransformLens::Perspective(_)))
        }
        (Component::Camera { view, .. }, "view.vertical_size") => {
            matches!(view, CameraView::Transform(TransformLens::Orthographic(_)))
        }
        (Component::Camera { view, .. }, "view.clip.near" | "view.clip.far") => {
            matches!(view, CameraView::Transform(_))
        }
        (Component::Camera { view, .. }, "view.path.position") => {
            matches!(view, CameraView::Transform(lens) if lens.path().is_some())
        }
        (Component::Light { kind, .. }, "kind.range") => {
            !matches!(kind, LightKind::Directional { .. })
        }
        (Component::Light { kind, .. }, "light_shafts") => kind.takes_light_shafts(),
        (Component::Light { kind, .. }, "kind.outer_degrees") => {
            matches!(kind, LightKind::Spot { .. })
        }
        (Component::Light { kind, .. }, "kind.shape.width" | "kind.shape.height") => {
            matches!(
                kind,
                LightKind::Area {
                    shape: AreaShape::Rectangle { .. },
                    ..
                }
            )
        }
        (Component::Light { kind, .. }, "kind.shape.radius") => {
            matches!(
                kind,
                LightKind::Area {
                    shape: AreaShape::Disc { .. },
                    ..
                }
            )
        }
        _ => true,
    }
}

/// A Rect Transform placement field: whether it is a size, and its axis.
fn placement_axis(field: &str) -> Option<(bool, usize)> {
    Some(match field {
        "position.x" => (false, 0),
        "position.y" => (false, 1),
        "size.x" => (true, 0),
        "size.y" => (true, 1),
        _ => return None,
    })
}

/// The field's present value on a component: what the file holds, or the
/// catalog's default when the file leaves it out. A Rect Transform's
/// position and size come from its anchors and offsets.
pub fn read_field(component: &ComponentInstance, field: &str) -> Option<TimelineValue> {
    let kind = keyable(component_type(&component.kind), field).ok()?;
    if !holds(&component.kind, field) {
        return None;
    }
    if let (Component::UiRect(rect), Some((size, axis))) = (&component.kind, placement_axis(field))
    {
        let shown = if size { rect.size() } else { rect.position() };
        return Some(TimelineValue::Number(shown[axis]));
    }
    let wire = serde_json::to_value(component).ok()?;
    let mut at = &wire;
    for part in field.split('.') {
        at = match at.get(part) {
            Some(next) => next,
            None => {
                let entry = catalog_entry(component_type(&component.kind), field)?;
                return TimelineValue::from_json(entry.get("default")?, kind.kind);
            }
        };
    }
    TimelineValue::from_json(at, kind.kind)
}

/// Set the field on a component, held to its range. Refused when the field
/// cannot be keyed, the value is the wrong kind, or the result is invalid.
pub fn write_field(
    component: &mut ComponentInstance,
    field: &str,
    value: &TimelineValue,
) -> Result<(), SceneError> {
    let invalid =
        |message: String| SceneError::Invalid(format!("{} {field}: {message}", component.id));
    let kind = keyable(component_type(&component.kind), field)
        .map_err(|reason| invalid(reason.to_string()))?;
    if !value.fits(kind.kind) || !value.finite() {
        return Err(invalid("the value is the wrong kind".into()));
    }
    if !holds(&component.kind, field) {
        return Err(invalid("the component does not hold this field now".into()));
    }
    let held = kind.clamp(value.clone());
    if let (Component::UiRect(rect), Some((size, axis)), TimelineValue::Number(number)) =
        (&mut component.kind, placement_axis(field), &held)
    {
        let (mut position, mut extent) = (rect.position(), rect.size());
        if size {
            extent[axis] = *number;
        } else {
            position[axis] = *number;
        }
        *rect = rect.placed(position, extent);
        return Ok(());
    }
    let type_name = component_type(&component.kind);
    let mut wire = serde_json::to_value(&*component).map_err(SceneError::Format)?;
    let mut at = &mut wire;
    let parts: Vec<&str> = field.split('.').collect();
    for (depth, part) in parts[..parts.len() - 1].iter().enumerate() {
        let object = at
            .as_object_mut()
            .ok_or_else(|| invalid("the component does not hold this field now".into()))?;
        // A part the file leaves out, such as a perspective view's clip,
        // starts from the catalog's defaults.
        if !object.contains_key(*part) {
            let path = parts[..=depth].join(".");
            let defaults = catalog_defaults(type_name, &path)
                .ok_or_else(|| invalid("the component does not hold this field now".into()))?;
            object.insert((*part).to_owned(), defaults);
        }
        at = object.get_mut(*part).expect("present or inserted");
    }
    let last = parts[parts.len() - 1];
    let object = at
        .as_object_mut()
        .ok_or_else(|| invalid("the component does not hold this field now".into()))?;
    object.insert(last.to_owned(), held.to_json());
    *component = serde_json::from_value(wire).map_err(SceneError::Format)?;
    settle(&mut component.kind, field);
    Ok(())
}

/// An object of the catalog's defaults for the fields under a nested name,
/// such as a camera view's `clip`; `None` when the catalog has none there.
fn catalog_defaults(component_type: &str, path: &str) -> Option<Value> {
    let mut entry = catalog().get(component_type)?;
    for part in path.split('.') {
        entry = entry.get(part)?;
    }
    let defaults: serde_json::Map<String, Value> = entry
        .as_object()?
        .iter()
        .filter_map(|(name, child)| {
            let default = child.get("default").filter(|value| !value.is_null())?;
            Some((name.clone(), default.clone()))
        })
        .collect();
    (!defaults.is_empty()).then_some(Value::Object(defaults))
}

/// Keep a component valid after one of its fields was written, as Play
/// holds it: a spot's inner angle below its outer one, a far clip plane
/// beyond the near one.
fn settle(component: &mut Component, field: &str) {
    match component {
        Component::Light {
            kind:
                LightKind::Spot {
                    inner_degrees,
                    outer_degrees,
                    ..
                },
            ..
        } if field == "kind.outer_degrees" => {
            *inner_degrees = inner_degrees.min(*outer_degrees * 0.99);
        }
        Component::Camera {
            view: CameraView::Transform(lens),
            ..
        } if field.starts_with("view.clip.") => match lens {
            TransformLens::Perspective(lens) => {
                if let Some(clip) = &mut lens.clip {
                    clip.far = clip.far.map(|far| far.max(clip.near * 1.001));
                }
            }
            TransformLens::Orthographic(lens) => {
                lens.clip.far = lens.clip.far.max(lens.clip.near * 1.001);
            }
        },
        _ => {}
    }
}

/// Why a property track does nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropertyProblem {
    ObjectMissing,
    ComponentMissing,
    /// The component cannot be keyed on this field, or does not hold it now.
    Field(NotKeyable),
    /// The component does not hold the field in its present form.
    FieldAbsent,
    /// A key's value is not the kind the field holds.
    WrongValue,
}

impl std::fmt::Display for PropertyProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ObjectMissing => f.write_str("its object is missing"),
            Self::ComponentMissing => f.write_str("its component is missing from the object"),
            Self::Field(reason) => write!(f, "the field cannot be keyed: {reason}"),
            Self::FieldAbsent => f.write_str("the component does not hold this field now"),
            Self::WrongValue => f.write_str("a key holds the wrong kind of value"),
        }
    }
}

/// A property track found in a scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedProperty {
    /// Index of the object holding the component.
    pub owner: usize,
    /// Index of the component on that object.
    pub component: usize,
    pub component_type: &'static str,
    pub field: KeyableField,
}

impl TimelinePropertyTrack {
    /// Find the track's component and field in a scene, given the index of
    /// each object ID.
    pub fn resolve(
        &self,
        scene: &ComponentScene,
        index_of: impl Fn(&str) -> Option<usize>,
    ) -> Result<ResolvedProperty, PropertyProblem> {
        self.resolve_among(&scene.objects, index_of(&self.target))
    }

    /// As `resolve`, looking for the object among `objects` one by one.
    pub fn resolve_in(
        &self,
        objects: &[crate::component_scene::ObjectNode],
    ) -> Result<ResolvedProperty, PropertyProblem> {
        let owner = objects.iter().position(|object| object.id == self.target);
        self.resolve_among(objects, owner)
    }

    fn resolve_among(
        &self,
        objects: &[crate::component_scene::ObjectNode],
        owner: Option<usize>,
    ) -> Result<ResolvedProperty, PropertyProblem> {
        let owner = owner.ok_or(PropertyProblem::ObjectMissing)?;
        let object = objects.get(owner).ok_or(PropertyProblem::ObjectMissing)?;
        let (component, instance) = object
            .components
            .iter()
            .enumerate()
            .find(|(_, instance)| instance.id == self.component)
            .ok_or(PropertyProblem::ComponentMissing)?;
        let component_type = component_type(&instance.kind);
        let field = keyable(component_type, &self.field).map_err(PropertyProblem::Field)?;
        if !holds(&instance.kind, &self.field) {
            return Err(PropertyProblem::FieldAbsent);
        }
        if !self.keys.iter().all(|key| key.value.fits(field.kind)) {
            return Err(PropertyProblem::WrongValue);
        }
        Ok(ResolvedProperty {
            owner,
            component,
            component_type,
            field,
        })
    }

    /// The value at a time, held to the field's range: the first key's
    /// before it, the last key's after it, and between two keys each number
    /// or channel on its way from one to the other by the first key's ease.
    /// Toggles and whole numbers hold until the next key. `None` without
    /// keys or for a value of the wrong kind.
    pub fn sample(&self, time: f32, field: KeyableField) -> Option<TimelineValue> {
        let next = self.keys.partition_point(|key| key.time <= time);
        let value = match next.checked_sub(1).map(|index| &self.keys[index]) {
            None => self.keys.first()?.value.clone(),
            Some(from) => match self.keys.get(next) {
                None => from.value.clone(),
                Some(to) => {
                    let fraction = (time - from.time) / (to.time - from.time);
                    let amount = match field.kind {
                        FieldKind::Toggle | FieldKind::Whole => TimelineEase::Step.shape(fraction),
                        _ => from.ease.shape_with(from.curve, fraction),
                    };
                    let mix = |a: f32, b: f32| a + (b - a) * amount;
                    match (&from.value, &to.value) {
                        (TimelineValue::Number(a), TimelineValue::Number(b)) => {
                            TimelineValue::Number(mix(*a, *b))
                        }
                        (TimelineValue::Rgb(a), TimelineValue::Rgb(b)) => {
                            TimelineValue::Rgb(std::array::from_fn(|i| mix(a[i], b[i])))
                        }
                        (TimelineValue::Rgba(a), TimelineValue::Rgba(b)) => {
                            TimelineValue::Rgba(std::array::from_fn(|i| mix(a[i], b[i])))
                        }
                        (value @ TimelineValue::Toggle(_), TimelineValue::Toggle(_)) => {
                            value.clone()
                        }
                        _ => return None,
                    }
                }
            },
        };
        value.fits(field.kind).then(|| field.clamp(value))
    }

    /// Check what does not depend on the scene: the field name, the keys'
    /// count, order and values.
    pub(crate) fn validate(&self, duration: f32, number: usize) -> Result<(), String> {
        let field_ok = !self.field.is_empty()
            && self.field.len() <= MAX_PROPERTY_FIELD
            && self.field.split('.').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            });
        if !field_ok {
            return Err(format!(
                "property track {number} field must be 1..={MAX_PROPERTY_FIELD} bytes of lowercase names joined by dots"
            ));
        }
        if self.keys.is_empty() || self.keys.len() > MAX_TIMELINE_KEYS {
            return Err(format!(
                "property track {number} needs 1..={MAX_TIMELINE_KEYS} keys"
            ));
        }
        let mut previous: Option<f32> = None;
        for key in &self.keys {
            if !(0.0..=duration).contains(&key.time)
                || previous.is_some_and(|earlier| key.time <= earlier)
            {
                return Err(format!(
                    "property track {number} key times must rise within 0..=duration"
                ));
            }
            previous = Some(key.time);
            if !key.value.finite() {
                return Err(format!(
                    "property track {number} key at {} must hold a finite value",
                    key.time
                ));
            }
            if let Some(problem) = curve_problem(key.ease, key.curve.as_ref()) {
                return Err(format!(
                    "property track {number} key at {} {problem}",
                    key.time
                ));
            }
            if std::mem::discriminant(&key.value) != std::mem::discriminant(&self.keys[0].value)
                && !matches!(
                    (&key.value, &self.keys[0].value),
                    (TimelineValue::Number(_), TimelineValue::Number(_))
                )
            {
                return Err(format!(
                    "property track {number} keys must all hold the same kind of value"
                ));
            }
        }
        Ok(())
    }
}

/// Check a Timeline's property tracks: at most `MAX_TIMELINE_TRACKS`, one
/// per component field, each valid on its own. A track naming something the
/// scene does not have is allowed: it shows as broken and does nothing.
pub(crate) fn validate_tracks(
    tracks: &[TimelinePropertyTrack],
    duration: f32,
) -> Result<(), String> {
    if tracks.len() > MAX_TIMELINE_TRACKS {
        return Err(format!(
            "has more than {MAX_TIMELINE_TRACKS} property tracks"
        ));
    }
    for (index, track) in tracks.iter().enumerate() {
        let number = index + 1;
        track.validate(duration, number)?;
        if tracks[..index]
            .iter()
            .any(|earlier| earlier.component == track.component && earlier.field == track.field)
        {
            return Err(format!(
                "has two property tracks for {} {}",
                track.component, track.field
            ));
        }
    }
    Ok(())
}

/// The property tracks of a Timeline that find their component and field
/// in the scene, each with what it found. A broken track is left out.
pub fn resolve_all(
    scene: &ComponentScene,
    timeline: &crate::timeline::Timeline,
) -> Vec<(TimelinePropertyTrack, ResolvedProperty)> {
    if timeline.property_tracks.is_empty() {
        return Vec::new();
    }
    let indices: std::collections::HashMap<&str, usize> = scene
        .objects
        .iter()
        .enumerate()
        .map(|(index, object)| (object.id.as_str(), index))
        .collect();
    timeline
        .property_tracks
        .iter()
        .filter_map(|track| {
            let found = track.resolve(scene, |id| indices.get(id).copied()).ok()?;
            Some((track.clone(), found))
        })
        .collect()
}

/// Whether a field's writes change what is drawn: the light, mesh, camera
/// lens and Game UI overrides. The stopped preview draws these; the pane
/// shows the others' values beside their tracks.
pub fn drawn(lands: WriteLands) -> bool {
    matches!(
        lands,
        WriteLands::LightOverride
            | WriteLands::FlareOverride
            | WriteLands::Light2dOverride
            | WriteLands::MeshOverride
            | WriteLands::CameraFov
            | WriteLands::CameraLens
            | WriteLands::UiOverride
    )
}

/// The overrides a field that changes what is drawn is written to: the ones
/// a script's setter stages in Play, or the ones the stopped preview draws.
pub struct DrawnWrites<'a> {
    pub lights: &'a mut BTreeMap<String, crate::LightRuntimeOverride>,
    pub flares: &'a mut BTreeMap<String, crate::lens_flare::FlareRuntimeOverride>,
    pub lights_2d: &'a mut BTreeMap<String, crate::light_2d::Light2dRuntimeOverride>,
    pub meshes: &'a mut BTreeMap<String, crate::MeshRuntimeOverride>,
    pub fovs: &'a mut BTreeMap<String, f32>,
    pub lenses: &'a mut BTreeMap<String, crate::CameraLensOverride>,
    pub ui: &'a mut BTreeMap<String, crate::game_ui::UiOverride>,
}

impl DrawnWrites<'_> {
    /// Write a keyed value of `component` as the field's setter does.
    /// `shown` is the component's Game UI override from earlier ticks, for
    /// the other axis of a Rect Transform's position or size. Returns
    /// whether the field lands here.
    pub fn write(
        &mut self,
        entry: &RuntimeField,
        component: &ComponentInstance,
        value: &TimelineValue,
        shown: Option<&crate::game_ui::UiOverride>,
    ) -> bool {
        let id = || component.id.clone();
        match (entry.lands, entry.field, value) {
            (WriteLands::LightOverride, field, value) => {
                let light = self.lights.entry(id()).or_default();
                match (field, value) {
                    ("intensity", TimelineValue::Number(value)) => light.intensity = Some(*value),
                    ("color", TimelineValue::Rgb(color)) => light.color = Some(*color),
                    ("enabled", TimelineValue::Toggle(on)) => light.enabled = Some(*on),
                    ("light_shafts", TimelineValue::Toggle(on)) => light.light_shafts = Some(*on),
                    ("kind.range", TimelineValue::Number(range)) => light.range = Some(*range),
                    ("kind.outer_degrees", TimelineValue::Number(angle)) => {
                        light.spot_angle = Some(*angle);
                    }
                    ("kind.shape.width", TimelineValue::Number(width)) => {
                        light.width = Some(*width);
                    }
                    ("kind.shape.height", TimelineValue::Number(height)) => {
                        light.height = Some(*height);
                    }
                    ("kind.shape.radius", TimelineValue::Number(radius)) => {
                        light.radius = Some(*radius);
                    }
                    _ => {}
                }
            }
            (WriteLands::FlareOverride, field, value) => {
                let flare = self.flares.entry(id()).or_default();
                match (field, value) {
                    ("intensity", TimelineValue::Number(value)) => flare.intensity = Some(*value),
                    ("enabled", TimelineValue::Toggle(on)) => flare.enabled = Some(*on),
                    _ => {}
                }
            }
            (WriteLands::Light2dOverride, field, value) => {
                let light = self.lights_2d.entry(id()).or_default();
                match (field, value) {
                    ("intensity", TimelineValue::Number(value)) => light.intensity = Some(*value),
                    ("outer_radius", TimelineValue::Number(value)) => {
                        light.outer_radius = Some(*value);
                    }
                    ("color", TimelineValue::Rgb(value)) => light.color = Some(*value),
                    ("enabled", TimelineValue::Toggle(on)) => light.enabled = Some(*on),
                    _ => {}
                }
            }
            (WriteLands::MeshOverride, field, value) => {
                let mesh = self.meshes.entry(id()).or_default();
                match (field, value) {
                    ("tint", TimelineValue::Rgba(tint)) => mesh.tint = Some(*tint),
                    ("enabled", TimelineValue::Toggle(on)) => mesh.enabled = Some(*on),
                    _ => {}
                }
            }
            (WriteLands::CameraFov, _, TimelineValue::Number(fov)) => {
                self.fovs.insert(id(), *fov);
            }
            (WriteLands::CameraLens, field, TimelineValue::Number(number)) => {
                let lens = self.lenses.entry(id()).or_default();
                match field {
                    "view.clip.near" => lens.near = Some(*number),
                    "view.clip.far" => lens.far = Some(*number),
                    "view.vertical_size" => lens.size = Some(*number),
                    "view.path.position" => lens.path_position = Some(*number),
                    _ => {}
                }
            }
            (WriteLands::UiOverride, field, value) => {
                let ui = self.ui.entry(id()).or_default();
                match (&component.kind, field, value) {
                    (_, "color", TimelineValue::Rgba(color)) => ui.color = Some(*color),
                    (_, "fill", TimelineValue::Number(fill)) => ui.fill = Some(*fill),
                    (_, "interactable", TimelineValue::Toggle(on)) => {
                        ui.interactable = Some(*on);
                    }
                    (_, "rich_text", TimelineValue::Toggle(on)) => ui.rich_text = Some(*on),
                    (_, "clip_children", TimelineValue::Toggle(on)) => {
                        ui.clip_children = Some(*on);
                    }
                    (Component::UiSlider(slider), "value", TimelineValue::Number(value)) => {
                        ui.value = Some(slider.clamp(*value));
                    }
                    (_, "is_on", TimelineValue::Toggle(on)) => {
                        ui.value = Some(f32::from(u8::from(*on)));
                    }
                    (_, "opacity", TimelineValue::Number(opacity)) => ui.opacity = Some(*opacity),
                    (Component::UiRect(rect), field, TimelineValue::Number(number)) => {
                        let Some((size, axis)) = placement_axis(field) else {
                            return true;
                        };
                        let (staged, earlier, authored) = if size {
                            (ui.size, shown.and_then(|ui| ui.size), rect.size())
                        } else {
                            (
                                ui.anchored,
                                shown.and_then(|ui| ui.anchored),
                                rect.position(),
                            )
                        };
                        let mut pair = staged.or(earlier).unwrap_or(authored);
                        pair[axis] = *number;
                        if size {
                            ui.size = Some(pair);
                        } else {
                            ui.anchored = Some(pair);
                        }
                    }
                    _ => {}
                }
            }
            _ => return false,
        }
        true
    }
}

/// What property tracks show at a time, as the overrides Play writes for
/// them: the fields that change what is drawn. A track whose object is off
/// in `enabled` writes nothing, as in Play.
pub fn preview_overrides(
    scene: &ComponentScene,
    tracks: &[(TimelinePropertyTrack, ResolvedProperty)],
    time: f32,
    enabled: &[bool],
) -> crate::RuntimeVisualOverrides {
    let mut overrides = crate::RuntimeVisualOverrides::default();
    let mut ui = BTreeMap::new();
    let mut drawn = DrawnWrites {
        lights: &mut overrides.lights,
        flares: &mut overrides.flares,
        lights_2d: &mut overrides.lights_2d,
        meshes: &mut overrides.meshes,
        fovs: &mut overrides.camera_fovs,
        lenses: &mut overrides.camera_lenses,
        ui: &mut ui,
    };
    for (track, found) in tracks {
        if !enabled.get(found.owner).copied().unwrap_or(true) {
            continue;
        }
        let Some(value) = track.sample(time, found.field) else {
            continue;
        };
        let Some(instance) = scene
            .objects
            .get(found.owner)
            .and_then(|object| object.components.get(found.component))
        else {
            continue;
        };
        if let Some(entry) = entry(found.component_type, &track.field) {
            drawn.write(entry, instance, &value, None);
        }
    }
    if !ui.is_empty() {
        overrides.ui = std::sync::Arc::new(ui);
    }
    overrides
}

#[cfg(test)]
#[path = "timeline_property_tests.rs"]
mod tests;
