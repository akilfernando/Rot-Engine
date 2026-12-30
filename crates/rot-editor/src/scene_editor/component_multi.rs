//! Mixed values are a view of the selection. Only explicit edits are applied.
use super::component_inspector::{
    component_label, geometry_choices, geometry_name, rigid_body_type_label, ColliderKind,
    TransformEdit,
};
use super::component_workspace::component_declared_properties::{Metadata, References};
use super::component_workspace::{asset_panel::Browser, component_particles};
use super::{component_field, component_menu};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::audio_mixer::AudioMixerSettings;
use rot_scene::component_scene::{
    Component, ComponentInstance, Geometry, ObjectNode, RigidBodyType,
};
use rot_scene::{CastShadows, ColliderRole, ColliderShape, OpaqueMaterial, SceneError, Transform};
use std::{collections::BTreeMap, convert::identity, ops::RangeInclusive};

#[path = "component_multi_audio.rs"]
mod audio;
#[path = "component_multi_camera.rs"]
mod camera;
#[path = "component_multi_flare.rs"]
mod flare;
#[path = "component_multi_ui.rs"]
mod game_ui;
#[path = "component_multi_kinds.rs"]
mod kinds;
#[path = "component_multi_light.rs"]
mod light;
#[path = "component_multi_light_2d.rs"]
mod light_2d;
#[path = "component_multi_lock.rs"]
mod lock;
#[path = "component_multi_script.rs"]
mod script;

struct Field<T> {
    common: Option<T>,
    edit: Option<T>,
}

impl<T: PartialEq> Field<T> {
    fn new(value: T) -> Self {
        Self {
            common: Some(value),
            edit: None,
        }
    }

    fn observe(&mut self, value: &T) {
        if self.common.as_ref() != Some(value) {
            self.common = None;
        }
    }

    fn current(&self) -> Option<&T> {
        self.edit.as_ref().or(self.common.as_ref())
    }

    fn set(&mut self, value: T) {
        self.edit = (self.common.as_ref() != Some(&value)).then_some(value);
    }

    fn write(&self, value: &mut T)
    where
        T: Clone,
    {
        if let Some(edit) = &self.edit {
            value.clone_from(edit);
        }
    }

    fn combo(
        &mut self,
        ui: &mut egui::Ui,
        label: Text,
        name: impl Fn(&T) -> String,
        choices: impl IntoIterator<Item = T>,
    ) {
        self.combo_hint(ui, label, label, name, choices);
    }

    /// A dropdown with `hint` as its tip; mixed values read "Mixed".
    fn combo_hint(
        &mut self,
        ui: &mut egui::Ui,
        label: Text,
        hint: Text,
        name: impl Fn(&T) -> String,
        choices: impl IntoIterator<Item = T>,
    ) {
        ui_kit::property_row(ui, label.plain(), |ui| {
            let mut change = None;
            let value = self
                .current()
                .map_or_else(|| Text::ComponentMixed.plain().to_owned(), &name);
            let response = egui::ComboBox::from_id_salt(label.plain())
                .width(ui.available_width())
                .truncate()
                .selected_text(&value)
                .show_ui(ui, |ui| {
                    for choice in choices {
                        if ui
                            .selectable_label(self.current() == Some(&choice), name(&choice))
                            .clicked()
                        {
                            change = Some(choice);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text(hint.plain());
            #[cfg(test)]
            component_field::remember_test_field(ui, label, response.id);
            response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(
                    egui::Role::ComboBox,
                    response.enabled(),
                    label.plain(),
                );
                info.current_text_value = Some(value.clone());
                info
            });
            if let Some(value) = change {
                self.set(value);
                component_field::note(ui, label);
            }
        });
    }
}

impl Field<bool> {
    fn checkbox(
        &mut self,
        ui: &mut egui::Ui,
        label: impl Into<egui::WidgetText>,
    ) -> egui::Response {
        let current = self.current().copied();
        let mut checked = current.unwrap_or(false);
        let label = label.into();
        let text = label.text().to_owned();
        // One Inspector row: the search shows or hides it by its text.
        let response = ui_kit::filter::row(ui, &text, |ui| {
            ui.add(egui::Checkbox::new(&mut checked, label).indeterminate(current.is_none()))
        });
        if response.changed() {
            self.set(checked);
        }
        response
    }

    /// A labelled check box with `hint` as its tip; one change is one edit.
    fn tick(&mut self, ui: &mut egui::Ui, label: Text, hint: Text) -> bool {
        let response = self.checkbox(ui, label.plain()).on_hover_text(hint.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, label, response.id);
        if response.changed() {
            component_field::note(ui, label);
        }
        response.changed()
    }
}

impl Field<[f32; 4]> {
    /// A colour button with `hint` as its tip; mixed colours say so.
    fn color(&mut self, ui: &mut egui::Ui, label: Text, hint: Text) {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
            let mut color = self.current().copied().unwrap_or([1.0; 4]);
            let picker = ui
                .color_edit_button_rgba_unmultiplied(&mut color)
                .labelled_by(row)
                .on_hover_text(hint.plain());
            #[cfg(test)]
            component_field::remember_test_field(ui, label, picker.id);
            if picker.changed() {
                self.set(color);
                component_field::note(ui, label);
            }
            if self.current().is_none() {
                ui.label(Text::ComponentMixed.plain());
            }
        });
    }
}

/// Observe `value` in a field only some objects have: the first object
/// with it sets the field.
fn observe_some(slot: &mut Option<Number>, value: f32, range: RangeInclusive<f32>) {
    match slot {
        Some(number) => number.observe(value),
        None => *slot = Some(Number::new(value).within(range)),
    }
}

struct Number {
    common: Option<f64>,
    baseline: String,
    text: String,
    scrub_value: Option<f64>,
    /// What the field accepts; a refusal names it.
    range: Option<RangeInclusive<f64>>,
    /// Accepts whole numbers only.
    whole: bool,
    /// Stored as `f32`: ranges are checked at that precision, as Enter does
    /// in a single-object field.
    single: bool,
}

fn format_scrub(value: f64) -> String {
    let rounded = (value * 10_000.0).round() / 10_000.0;
    let normalized = if rounded == 0.0 { 0.0 } else { rounded };
    (normalized as f32).to_string()
}

fn parse_relative_scrub(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix("+=") {
        ui_kit::eval_number(rest, None)
    } else if let Some(rest) = trimmed.strip_prefix("-=") {
        ui_kit::eval_number(rest, None).map(|value| -value)
    } else {
        None
    }
}

impl Number {
    fn new(value: f32) -> Self {
        let mut number = Self::shown(f64::from(value), value.to_string());
        number.single = true;
        number
    }

    fn new_f64(value: f64) -> Self {
        Self::shown(value, value.to_string())
    }

    fn shown(value: f64, text: String) -> Self {
        Self {
            common: Some(value),
            baseline: text.clone(),
            text,
            scrub_value: None,
            range: None,
            whole: false,
            single: false,
        }
    }

    /// A whole number in `range`, such as a priority or a sorting order.
    fn new_whole(value: i32, range: RangeInclusive<i32>) -> Self {
        let mut number = Self::shown(f64::from(value), value.to_string());
        number.range = Some(f64::from(*range.start())..=f64::from(*range.end()));
        number.whole = true;
        number
    }

    fn write_whole(&self, value: i32, name: &str) -> Result<i32, SceneError> {
        // In range and whole, so the cast is exact.
        self.write_named(f64::from(value), name)
            .map(|number| number as i32)
    }

    /// Accept only values in `range`, as the single-object field does.
    fn within(mut self, range: RangeInclusive<f32>) -> Self {
        self.range = Some(f64::from(*range.start())..=f64::from(*range.end()));
        self
    }

    fn observe(&mut self, value: f32) {
        self.observe_f64(f64::from(value));
    }

    fn observe_f64(&mut self, value: f64) {
        if self.common != Some(value) {
            self.common = None;
            self.baseline.clear();
            self.text.clear();
            self.scrub_value = None;
        }
    }

    fn dirty(&self) -> bool {
        self.text != self.baseline
    }

    fn scrub(&mut self, delta: f64, range: Option<&RangeInclusive<f64>>) {
        if delta == 0.0 {
            return;
        }
        let trimmed = self.text.trim();
        let relative = self.common.is_none()
            && (trimmed.is_empty() || trimmed.starts_with("+=") || trimmed.starts_with("-="));
        if relative {
            let base = self
                .scrub_value
                .unwrap_or_else(|| parse_relative_scrub(trimmed).unwrap_or(0.0));
            let next = base + delta;
            self.scrub_value = Some(next);
            self.text = if next.abs() < 1e-6 {
                String::new()
            } else if next > 0.0 {
                format!("+={}", format_scrub(next))
            } else {
                format!("-={}", format_scrub(-next))
            };
        } else if let Some(base) = self
            .scrub_value
            .or_else(|| ui_kit::eval_number(&self.text, self.common))
            .or(self.common)
        {
            let mut next = base + delta;
            if let Some(range) = range.or(self.range.as_ref()) {
                next = next.clamp(*range.start(), *range.end());
            }
            if next.is_finite() {
                self.scrub_value = Some(next);
                self.text = if self.whole {
                    format_scrub(next.round())
                } else {
                    format_scrub(next)
                };
            }
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, label: Text, width: f32) -> bool {
        self.show_named(ui, label.plain(), label, width).0
    }

    /// A value the field refuses: one it cannot read, or an absolute value
    /// outside its range. A relative edit of mixed values is checked per
    /// object when it is written.
    fn refuses(&self, text: &str) -> bool {
        if self.common.is_none() && parse_relative_scrub(text).is_some() {
            return false;
        }
        match ui_kit::eval_number(text, self.common) {
            None => true,
            Some(value) => !self.accepts(value),
        }
    }

    fn accepts(&self, value: f64) -> bool {
        let value = if self.single {
            f64::from(value as f32)
        } else {
            value
        };
        value.is_finite()
            && (!self.whole || value.fract() == 0.0)
            && self
                .range
                .as_ref()
                .is_none_or(|range| range.contains(&value))
    }

    /// The field named `name` for assistive tools; `note` labels the Undo
    /// step. A refusal shows under the field, as for one object.
    fn show_named(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        note: Text,
        width: f32,
    ) -> (bool, egui::Response) {
        ui.vertical(|ui| self.field_named(ui, name, note, width))
            .inner
    }

    fn field_named(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        note: Text,
        width: f32,
    ) -> (bool, egui::Response) {
        let before = self.text.clone();
        let mixed = self.common.is_none();
        let response = component_field::text(ui, &mut self.text, |edit| {
            edit.char_limit(1024)
                .desired_width(width.max(ui_kit::tokens::MIN_NUMBER_FIELD))
                .min_size(egui::vec2(0.0, ui_kit::tokens::CONTROL_HEIGHT))
                .hint_text(if mixed {
                    Text::ComponentMixed.plain()
                } else {
                    ""
                })
        });
        #[cfg(test)]
        if name == note.plain() {
            component_field::remember_test_field(ui, note, response.id);
        }
        let changed = self.text != before;
        if changed {
            self.scrub_value = None;
        }
        response.widget_info(|| {
            let mut info = egui::WidgetInfo::text_edit(true, &self.baseline, &self.text, "");
            info.label = Some(name.to_owned());
            info
        });
        let invalid = changed && self.refuses(&self.text);
        if invalid {
            if let Some(range) = &self.range {
                component_field::remember_limits(
                    ui,
                    response.id,
                    *range.start(),
                    *range.end(),
                    self.whole,
                );
            }
            self.text = before;
        } else if changed {
            component_field::note(ui, note);
        }
        component_field::number_feedback(ui, &response, changed.then_some(invalid));
        (changed && !invalid, response)
    }

    /// A number row whose label scrubs the value, with `hint` as its tip.
    fn row(&mut self, ui: &mut egui::Ui, label: Text, hint: Text, step: f64) -> TransformEdit {
        let mut edit = TransformEdit::default();
        ui_kit::property_row_scrub(
            ui,
            label.plain(),
            hint.plain(),
            step,
            |ui, caption, scrub| {
                self.scrub(scrub.delta, None);
                edit.dragging = scrub.dragging;
                edit.released = scrub.released;
                if scrub.released {
                    component_field::note(ui, label);
                }
                let (submit, response) =
                    self.show_named(ui, label.plain(), label, ui.available_width());
                response.labelled_by(caption).on_hover_text(hint.plain());
                edit.submit = submit;
            },
        );
        edit
    }

    fn write(&self, value: f32, label: Text) -> Result<f32, SceneError> {
        self.write_named(f64::from(value), label.plain())
            .map(|number| number as f32)
    }

    /// The edited value for one object whose value is `value`.
    fn write_named(&self, value: f64, name: &str) -> Result<f64, SceneError> {
        if !self.dirty() {
            return Ok(value);
        }
        let number = ui_kit::eval_number(&self.text, Some(value))
            .filter(|number| number.is_finite())
            .ok_or_else(|| SceneError::Invalid(format!("Enter a valid number for {name}.")))?;
        if self.accepts(number) {
            return Ok(number);
        }
        let bound = |value: f64| (value.abs() < 1e9).then(|| (value as f32).to_string());
        let (low, high) = self.range.as_ref().map_or((None, None), |range| {
            (bound(*range.start()), bound(*range.end()))
        });
        Err(SceneError::Invalid(format!(
            "{name}: {}",
            component_field::limits_text(low, high, self.whole)
        )))
    }
}

struct Vector([Number; 3]);

impl Vector {
    fn new(values: [f32; 3]) -> Self {
        Self(values.map(Number::new))
    }

    fn observe(&mut self, values: [f32; 3]) {
        for (field, value) in self.0.iter_mut().zip(values) {
            field.observe(value);
        }
    }

    fn dirty(&self) -> bool {
        self.0.iter().any(Number::dirty)
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        label: Text,
        step: f64,
        range: Option<RangeInclusive<f64>>,
    ) -> TransformEdit {
        let mut edit = TransformEdit::default();
        ui_kit::vector_row(ui, label.plain(), |ui, axis, width| {
            let name = ["X", "Y", "Z"][axis];
            let scrub = ui_kit::scrub_label(ui, name, ui_kit::colors(ui).axis[axis], step);
            self.0[axis].scrub(scrub.delta, range.as_ref());
            edit.dragging |= scrub.dragging;
            edit.released |= scrub.released;
            if scrub.released {
                component_field::note(ui, label);
            }
            edit.submit |= self.0[axis].show(ui, label, width);
        });
        edit
    }

    fn write(
        &self,
        values: &mut [f32; 3],
        label: Text,
        read: impl Fn(f32) -> f32,
        store: impl Fn(f32) -> f32,
    ) -> Result<(), SceneError> {
        for (field, value) in self.0.iter().zip(values) {
            if field.dirty() {
                *value = store(field.write(read(*value), label)?);
            }
        }
        Ok(())
    }
}

struct MeshFields {
    geometry: Field<Geometry>,
    material: Field<Option<String>>,
    tint: Field<[f32; 4]>,
    cast_shadows: Field<CastShadows>,
    is_static: Field<bool>,
    cross_fade: Field<bool>,
}

struct ColliderFields {
    role: Field<ColliderRole>,
    kind: Field<ColliderKind>,
    offset: Vector,
    radius: Number,
    size: Vector,
    height: Number,
    convex: Field<bool>,
    friction: Number,
    bounciness: Number,
}

struct RigidBodyFields {
    body_type: Field<RigidBodyType>,
    mass: Number,
    linear_damping: Number,
    angular_damping: Number,
    gravity_scale: Number,
    wind: Number,
    locks: lock::Locks,
    ccd: Field<bool>,
}

fn dimensions(shape: ColliderShape) -> (f32, [f32; 3], f32, bool) {
    match shape {
        ColliderShape::Sphere { radius } => (radius, [1.0; 3], 2.0, false),
        ColliderShape::Box { half_extents } => {
            (0.5, half_extents.map(|extent| extent * 2.0), 2.0, false)
        }
        ColliderShape::Capsule { radius, height } => (radius, [1.0; 3], height, false),
        ColliderShape::Mesh { convex } => (0.5, [1.0; 3], 2.0, convex),
        ColliderShape::Polygon { .. } => (0.5, [1.0; 3], 2.0, false),
    }
}

enum Properties {
    Mesh(Box<MeshFields>),
    Collider(Box<ColliderFields>),
    RigidBody(Box<RigidBodyFields>),
    GameUi(Box<game_ui::Fields>),
    Audio(Box<audio::Fields>),
    Light(Box<light::Fields>),
    Flare(Box<flare::Fields>),
    Light2d(Box<light_2d::Fields>),
    Particles(Box<component_particles::MultiFields>),
    Camera(Box<camera::Fields>),
    Sprite(Box<kinds::SpriteFields>),
    Animator(Box<kinds::AnimatorFields>),
    Player(Box<kinds::PlayerFields>),
    Controller(Box<kinds::ControllerFields>),
    Agent(Box<kinds::AgentFields>),
    Script(Box<script::Fields>),
    EnabledOnly,
}

pub(super) struct ComponentAssets<'a> {
    pub(super) meshes: &'a rot_app::MeshMap,
    pub(super) browser: &'a Browser,
    pub(super) texture_store: Option<&'a rot_assets::AssetStore>,
    pub(super) materials: &'a BTreeMap<String, OpaqueMaterial>,
    pub(super) material_files: &'a BTreeMap<String, rot_assets::MaterialFile>,
    pub(super) sorting_layers: &'a rot_scene::sorting_layers::SortingLayers,
    /// What each script declares, by script asset.
    pub(super) scripts: &'a BTreeMap<String, Metadata>,
    pub(super) references: Option<&'a References<'a>>,
}

struct SharedComponent {
    label: Text,
    kind: std::mem::Discriminant<Component>,
    ordinal: usize,
    move_up: bool,
    move_down: bool,
    enabled: Field<bool>,
    properties: Properties,
}

impl SharedComponent {
    fn new(component: &ComponentInstance, ordinal: usize, index: usize, count: usize) -> Self {
        let properties = match &component.kind {
            Component::MeshRenderer {
                geometry,
                tint,
                material,
                cast_shadows,
                is_static,
                cross_fade,
                ..
            } => Properties::Mesh(Box::new(MeshFields {
                geometry: Field::new(geometry.clone()),
                tint: Field::new(*tint),
                material: Field::new(material.clone()),
                cast_shadows: Field::new(*cast_shadows),
                is_static: Field::new(*is_static),
                cross_fade: Field::new(*cross_fade),
            })),
            Component::Collider {
                role,
                offset,
                shape,
                friction,
                bounciness,
                ..
            } => {
                let (radius, size, height, convex) = dimensions(*shape);
                Properties::Collider(Box::new(ColliderFields {
                    role: Field::new(*role),
                    kind: Field::new(ColliderKind::of(*shape)),
                    offset: Vector::new(*offset),
                    radius: Number::new(radius).within(0.001..=1000.0),
                    size: Vector::new(size),
                    height: Number::new(height).within(0.002..=2000.0),
                    convex: Field::new(convex),
                    friction: Number::new(*friction).within(0.0..=1.0),
                    bounciness: Number::new(*bounciness).within(0.0..=1.0),
                }))
            }
            Component::RigidBody {
                body_type,
                mass,
                linear_damping,
                angular_damping,
                gravity_scale,
                lock_translation,
                lock_rotation,
                ccd,
                wind,
            } => Properties::RigidBody(Box::new(RigidBodyFields {
                body_type: Field::new(*body_type),
                mass: Number::new(*mass).within(0.001..=1_000_000.0),
                linear_damping: Number::new(*linear_damping).within(0.0..=1_000.0),
                angular_damping: Number::new(*angular_damping).within(0.0..=1_000.0),
                gravity_scale: Number::new(*gravity_scale).within(-100.0..=100.0),
                wind: Number::new(*wind).within(rot_scene::wind_zone::AMOUNT),
                locks: lock::Locks::new(*lock_translation, *lock_rotation),
                ccd: Field::new(*ccd),
            })),
            Component::AudioSource(source) => {
                Properties::Audio(Box::new(audio::Fields::new(source)))
            }
            Component::Light {
                color,
                intensity,
                kind,
                ..
            } => light::Fields::new(*color, *intensity, kind)
                .map(|fields| Properties::Light(Box::new(fields)))
                .unwrap_or(Properties::EnabledOnly),
            Component::LensFlare(flare) => Properties::Flare(Box::new(flare::Fields::new(flare))),
            Component::Light2d(light) => {
                Properties::Light2d(Box::new(light_2d::Fields::new(light)))
            }
            Component::ParticleSystem(system) => {
                Properties::Particles(Box::new(component_particles::MultiFields::new(system)))
            }
            Component::Camera { view, priority, .. } => {
                Properties::Camera(Box::new(camera::Fields::new(view, *priority)))
            }
            Component::SpriteRenderer(sprite) => {
                Properties::Sprite(Box::new(kinds::SpriteFields::new(sprite)))
            }
            Component::Animator {
                playback_speed,
                root_motion,
                ..
            } => Properties::Animator(Box::new(kinds::AnimatorFields::new(
                *playback_speed,
                root_motion.as_ref(),
            ))),
            Component::AnimationPlayer(player) => {
                Properties::Player(Box::new(kinds::PlayerFields::new(player)))
            }
            Component::CharacterController {
                radius,
                height,
                offset,
                slope_limit_degrees,
                step_height,
                skin_width,
                snap_to_ground,
            } => Properties::Controller(Box::new(kinds::ControllerFields::new(
                [
                    *radius,
                    *height,
                    *slope_limit_degrees,
                    *step_height,
                    *skin_width,
                    *snap_to_ground,
                ],
                *offset,
            ))),
            Component::NavAgent(agent) => {
                Properties::Agent(Box::new(kinds::AgentFields::new(agent)))
            }
            Component::Script {
                binding,
                source_kind,
                ..
            } => Properties::Script(Box::new(script::Fields::new(binding, *source_kind))),
            kind => game_ui::Fields::new(kind)
                .map(|fields| Properties::GameUi(Box::new(fields)))
                .unwrap_or(Properties::EnabledOnly),
        };
        Self {
            label: component_label(&component.kind),
            kind: std::mem::discriminant(&component.kind),
            ordinal,
            move_up: index > 0,
            move_down: index + 1 < count,
            enabled: Field::new(component.enabled),
            properties,
        }
    }

    fn matches(&self, component: &ComponentInstance) -> bool {
        component_label(&component.kind) == self.label
    }

    fn observe(&mut self, component: &ComponentInstance) {
        self.enabled.observe(&component.enabled);
        match (&mut self.properties, &component.kind) {
            (
                Properties::Mesh(fields),
                Component::MeshRenderer {
                    geometry,
                    tint,
                    material,
                    cast_shadows,
                    is_static,
                    cross_fade,
                    ..
                },
            ) => {
                fields.geometry.observe(geometry);
                fields.tint.observe(tint);
                fields.material.observe(material);
                fields.cast_shadows.observe(cast_shadows);
                fields.is_static.observe(is_static);
                fields.cross_fade.observe(cross_fade);
            }
            (
                Properties::Collider(fields),
                Component::Collider {
                    role,
                    offset,
                    shape,
                    friction,
                    bounciness,
                    ..
                },
            ) => {
                let (radius, size, height, convex) = dimensions(*shape);
                fields.role.observe(role);
                fields.kind.observe(&ColliderKind::of(*shape));
                fields.offset.observe(*offset);
                fields.radius.observe(radius);
                fields.size.observe(size);
                fields.height.observe(height);
                fields.convex.observe(&convex);
                fields.friction.observe(*friction);
                fields.bounciness.observe(*bounciness);
            }
            (
                Properties::RigidBody(fields),
                Component::RigidBody {
                    body_type,
                    mass,
                    linear_damping,
                    angular_damping,
                    gravity_scale,
                    lock_translation,
                    lock_rotation,
                    ccd,
                    wind,
                },
            ) => {
                fields.wind.observe(*wind);
                fields.locks.observe(*lock_translation, *lock_rotation);
                fields.body_type.observe(body_type);
                fields.mass.observe(*mass);
                fields.linear_damping.observe(*linear_damping);
                fields.angular_damping.observe(*angular_damping);
                fields.gravity_scale.observe(*gravity_scale);
                fields.ccd.observe(ccd);
            }
            (Properties::GameUi(fields), kind) => fields.observe(kind),
            (Properties::Audio(fields), Component::AudioSource(source)) => fields.observe(source),
            (
                Properties::Light(fields),
                Component::Light {
                    color,
                    intensity,
                    kind,
                    ..
                },
            ) => {
                fields.observe(*color, *intensity, kind);
            }
            (Properties::Particles(fields), Component::ParticleSystem(system)) => {
                fields.observe(system)
            }
            (Properties::Camera(fields), Component::Camera { view, priority, .. }) => {
                fields.observe(view, *priority)
            }
            (Properties::Sprite(fields), Component::SpriteRenderer(sprite)) => {
                fields.observe(sprite)
            }
            (
                Properties::Animator(fields),
                Component::Animator {
                    playback_speed,
                    root_motion,
                    ..
                },
            ) => fields.observe(*playback_speed, root_motion.as_ref()),
            (Properties::Player(fields), Component::AnimationPlayer(player)) => {
                fields.observe(player)
            }
            (
                Properties::Controller(fields),
                Component::CharacterController {
                    radius,
                    height,
                    offset,
                    slope_limit_degrees,
                    step_height,
                    skin_width,
                    snap_to_ground,
                },
            ) => fields.observe(
                [
                    *radius,
                    *height,
                    *slope_limit_degrees,
                    *step_height,
                    *skin_width,
                    *snap_to_ground,
                ],
                *offset,
            ),
            (Properties::Agent(fields), Component::NavAgent(agent)) => fields.observe(agent),
            (Properties::Flare(fields), Component::LensFlare(flare)) => fields.observe(flare),
            (Properties::Light2d(fields), Component::Light2d(light)) => fields.observe(light),
            (
                Properties::Script(fields),
                Component::Script {
                    binding,
                    source_kind,
                    ..
                },
            ) => fields.observe(binding, *source_kind),
            _ => {}
        }
    }

    fn dirty(&self) -> bool {
        self.enabled.edit.is_some()
            || match &self.properties {
                Properties::Mesh(fields) => {
                    fields.geometry.edit.is_some()
                        || fields.tint.edit.is_some()
                        || fields.material.edit.is_some()
                        || fields.cast_shadows.edit.is_some()
                        || fields.is_static.edit.is_some()
                        || fields.cross_fade.edit.is_some()
                }
                Properties::Collider(fields) => {
                    fields.role.edit.is_some()
                        || fields.kind.edit.is_some()
                        || fields.offset.dirty()
                        || fields.friction.dirty()
                        || fields.bounciness.dirty()
                        || match fields.kind.current() {
                            Some(ColliderKind::Box) => fields.size.dirty(),
                            Some(ColliderKind::Sphere) => fields.radius.dirty(),
                            Some(ColliderKind::Capsule) => {
                                fields.radius.dirty() || fields.height.dirty()
                            }
                            Some(ColliderKind::Mesh) => fields.convex.edit.is_some(),
                            Some(ColliderKind::Polygon) | None => false,
                        }
                }
                Properties::RigidBody(fields) => {
                    fields.body_type.edit.is_some()
                        || fields.mass.dirty()
                        || fields.linear_damping.dirty()
                        || fields.angular_damping.dirty()
                        || fields.gravity_scale.dirty()
                        || fields.wind.dirty()
                        || fields.locks.dirty()
                        || fields.ccd.edit.is_some()
                }
                Properties::GameUi(fields) => fields.dirty(),
                Properties::Audio(fields) => fields.dirty(),
                Properties::Light(fields) => fields.dirty(),
                Properties::Particles(fields) => fields.dirty(),
                Properties::Camera(fields) => fields.dirty(),
                Properties::Sprite(fields) => fields.dirty(),
                Properties::Animator(fields) => fields.dirty(),
                Properties::Player(fields) => fields.dirty(),
                Properties::Controller(fields) => fields.dirty(),
                Properties::Agent(fields) => fields.dirty(),
                Properties::Flare(fields) => fields.dirty(),
                Properties::Light2d(fields) => fields.dirty(),
                Properties::Script(fields) => fields.dirty(),
                Properties::EnabledOnly => false,
            }
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        assets: &ComponentAssets<'_>,
        clipboard: Option<&ComponentInstance>,
        mixer: &AudioMixerSettings,
    ) -> (TransformEdit, Option<ComponentMenu>) {
        let ComponentAssets {
            meshes,
            browser: asset_browser,
            materials,
            material_files,
            ..
        } = *assets;
        let mut edit = TransformEdit::default();
        let mut command = None;
        let name = self.label.plain();
        let id = ui.make_persistent_id(("shared", name, self.ordinal));
        let can_paste =
            clipboard.is_some_and(|item| std::mem::discriminant(&item.kind) == self.kind);
        let searching = ui_kit::filter::searching(ui.ctx());
        let mut header = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            id,
            !matches!(self.properties, Properties::EnabledOnly),
        )
        .show_header(ui, |ui| {
            let title = ui.add(
                egui::Label::new(egui::RichText::new(name).strong()).sense(egui::Sense::click()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                command = component_menu::show(ui, can_paste, self.move_up, self.move_down);
            });
            title
        });
        // Open while the Inspector search is on; the remembered state stays.
        let was_open = searching.then(|| {
            let was_open = header.is_open();
            header.set_open(true);
            was_open
        });
        let (toggle, title, _) = header.body_unindented(|ui| {
                self.enabled
                    .checkbox(ui, format!("{} {name}", Text::ComponentEnable.plain()));
                match &mut self.properties {
                    Properties::Mesh(fields) => {
                        fields.geometry.combo(
                            ui,
                            Text::ComponentGeometry,
                            |geometry| geometry_name(geometry, asset_browser).to_owned(),
                            geometry_choices(meshes),
                        );
                        fields.material.combo(
                            ui,
                            Text::ComponentMaterial,
                            |material| {
                                material.as_deref().map_or_else(
                                    || Text::ComponentNoMaterial.plain().to_owned(),
                                    |id| {
                                        materials
                                            .get(id)
                                            .and_then(|surface| surface.name.clone())
                                            .or_else(|| {
                                                material_files.get(id).map(
                                                    super::component_inspector::material_asset_display_name,
                                                )
                                            })
                                            .unwrap_or_else(|| id.to_owned())
                                    },
                                )
                            },
                            std::iter::once(None)
                                .chain(materials.keys().cloned().map(Some))
                                .chain(
                                    material_files
                                        .keys()
                                        .filter(|id| !materials.contains_key(*id))
                                        .cloned()
                                        .map(Some),
                                ),
                        );
                        ui_kit::property_row(ui, Text::ComponentTint.plain(), |ui| {
                            let mut tint = fields.tint.current().copied().unwrap_or([1.0; 4]);
                            if ui.color_edit_button_rgba_unmultiplied(&mut tint).changed() {
                                fields.tint.set(tint);
                            }
                            if fields.tint.current().is_none() {
                                ui.label(Text::ComponentMixed.plain());
                            }
                        });
                        fields.cast_shadows.combo(
                            ui,
                            Text::CastShadows,
                            |mode| {
                                super::component_shadows::cast_shadows_label(*mode)
                                    .plain()
                                    .to_owned()
                            },
                            CastShadows::ALL,
                        );
                        for (tick, text, hint) in [
                            (
                                &mut fields.is_static,
                                Text::MeshStatic,
                                Text::MeshStaticHint,
                            ),
                            (
                                &mut fields.cross_fade,
                                Text::MeshCrossFade,
                                Text::MeshCrossFadeHint,
                            ),
                        ] {
                            ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
                                let previous = tick.current().copied();
                                let _tick = tick
                                    .checkbox(ui, "")
                                    .labelled_by(label)
                                    .on_hover_text(hint.plain());
                                #[cfg(test)]
                                component_field::remember_test_field(ui, text, _tick.id);
                                if tick.current().copied() != previous {
                                    component_field::note(ui, text);
                                }
                            });
                        }
                    }
                    Properties::Collider(fields) => {
                        fields.role.combo(
                            ui,
                            Text::ComponentColliderRole,
                            |role| {
                                match role {
                                    ColliderRole::Blocker => Text::ComponentBlocker,
                                    ColliderRole::Sensor => Text::ComponentSensor,
                                }
                                .plain()
                                .to_owned()
                            },
                            [ColliderRole::Blocker, ColliderRole::Sensor],
                        );
                        fields.kind.combo(
                            ui,
                            Text::ComponentColliderShape,
                            |kind| kind.label().plain().to_owned(),
                            ColliderKind::ALL,
                        );
                        edit.merge(fields.offset.show(ui, Text::ComponentCenter, 0.1, Some(-10_000.0..=10_000.0)));
                        let number_row = |ui: &mut egui::Ui, label: Text, number: &mut Number| {
                            ui_kit::property_row(ui, label.plain(), |ui| {
                                number.show(ui, label, ui.available_width())
                            })
                        };
                        match fields.kind.current() {
                            Some(ColliderKind::Sphere | ColliderKind::Capsule) => {
                                edit.submit |= number_row(ui, Text::ComponentRadius, &mut fields.radius);
                                if fields.kind.current() == Some(&ColliderKind::Capsule) {
                                    edit.submit |= number_row(ui, Text::ComponentHeight, &mut fields.height);
                                }
                            }
                            Some(ColliderKind::Box) => {
                                edit.merge(fields.size.show(ui, Text::ComponentSize, 0.01, Some(0.002..=2_000.0)));
                            }
                            Some(ColliderKind::Mesh) => {
                                let previous = fields.convex.current().copied();
                                fields.convex.checkbox(ui, Text::ColliderConvex.plain());
                                if fields.convex.current().copied() != previous {
                                    component_field::note(ui, Text::ColliderConvex);
                                }
                            }
                            // Points and depth are edited one collider at a time.
                            Some(ColliderKind::Polygon) | None => {}
                        }
                        edit.submit |= number_row(ui, Text::ColliderFriction, &mut fields.friction);
                        edit.submit |= number_row(ui, Text::ColliderBounciness, &mut fields.bounciness);
                    }
                    Properties::RigidBody(fields) => {
                        fields.body_type.combo(
                            ui,
                            Text::ComponentBodyType,
                            |bt| rigid_body_type_label(*bt).plain().to_owned(),
                            [
                                RigidBodyType::Dynamic,
                                RigidBodyType::Kinematic,
                                RigidBodyType::Static,
                            ],
                        );
                        edit.submit |= ui_kit::property_row(ui, Text::ComponentMass.plain(), |ui| {
                            fields.mass.show(
                                ui,
                                Text::ComponentMass,
                                ui.available_width(),
                            )
                        });
                        edit.submit |= ui_kit::property_row(
                            ui,
                            Text::ComponentLinearDamping.plain(),
                            |ui| {
                                fields.linear_damping.show(
                                    ui,
                                    Text::ComponentLinearDamping,
                                    ui.available_width(),
                                )
                            },
                        );
                        edit.submit |= ui_kit::property_row(
                            ui,
                            Text::ComponentAngularDamping.plain(),
                            |ui| {
                                fields.angular_damping.show(
                                    ui,
                                    Text::ComponentAngularDamping,
                                    ui.available_width(),
                                )
                            },
                        );
                        edit.submit |= ui_kit::property_row(
                            ui,
                            Text::ComponentGravityScale.plain(),
                            |ui| {
                                fields.gravity_scale.show(
                                    ui,
                                    Text::ComponentGravityScale,
                                    ui.available_width(),
                                )
                            },
                        );
                        edit.submit |= ui_kit::with_row_tip(
                            ui,
                            Some(Text::WindAmountHint.plain()),
                            |ui| {
                                ui_kit::property_row(ui, Text::WindAmount.plain(), |ui| {
                                    let width = ui.available_width();
                                    fields.wind.show(ui, Text::WindAmount, width)
                                })
                            },
                        );
                        if matches!(
                            fields.body_type.current(),
                            None | Some(RigidBodyType::Dynamic)
                        ) {
                            edit.submit |= fields.locks.show(ui);
                        }
                        fields
                            .ccd
                            .checkbox(ui, Text::ComponentContinuousCollision.plain());
                    }
                    Properties::GameUi(fields) => {
                        edit.submit |= fields.show(ui, assets.texture_store)
                    }
                    Properties::Audio(fields) => edit.submit |= fields.show(ui, mixer),
                    Properties::Light(fields) => edit.submit |= fields.show(ui),
                    Properties::Particles(fields) => edit.submit |= fields.show(ui, assets.texture_store),
                    Properties::Camera(fields) => edit.merge(fields.show(ui)),
                    Properties::Sprite(fields) => {
                        edit.merge(fields.show(ui, assets.texture_store, assets.sorting_layers))
                    }
                    Properties::Animator(fields) => edit.merge(fields.show(ui)),
                    Properties::Player(fields) => edit.merge(fields.show(ui)),
                    Properties::Controller(fields) => edit.merge(fields.show(ui)),
                    Properties::Agent(fields) => edit.merge(fields.show(ui)),
                    Properties::Flare(fields) => edit.merge(fields.show(ui)),
                    Properties::Light2d(fields) => edit.merge(fields.show(ui)),
                    Properties::Script(fields) => {
                        edit.merge(fields.show(ui, assets.scripts, assets.references))
                    }
                    Properties::EnabledOnly => {}
                }
            });
        ui_kit::filter::restore_open(ui.ctx(), id, was_open, toggle.clicked());
        if title.inner.clicked() {
            if let Some(mut state) = egui::collapsing_header::CollapsingState::load(ui.ctx(), id) {
                state.toggle(ui);
                state.store(ui.ctx());
            }
        }
        (
            edit,
            command.map(|action| ComponentMenu {
                action,
                label: self.label,
                ordinal: self.ordinal,
            }),
        )
    }

    fn write(&self, component: &mut ComponentInstance) -> Result<(), SceneError> {
        self.enabled.write(&mut component.enabled);
        match (&self.properties, &mut component.kind) {
            (
                Properties::Mesh(fields),
                Component::MeshRenderer {
                    geometry,
                    tint,
                    material,
                    cast_shadows,
                    is_static,
                    cross_fade,
                    ..
                },
            ) => {
                fields.geometry.write(geometry);
                fields.tint.write(tint);
                fields.material.write(material);
                fields.cast_shadows.write(cast_shadows);
                fields.is_static.write(is_static);
                fields.cross_fade.write(cross_fade);
            }
            (
                Properties::Collider(fields),
                Component::Collider {
                    role,
                    offset,
                    shape,
                    friction,
                    bounciness,
                    ..
                },
            ) => {
                fields.role.write(role);
                fields
                    .offset
                    .write(offset, Text::ComponentCenter, identity, identity)?;
                if let Some(kind) = fields
                    .kind
                    .edit
                    .filter(|kind| *kind != ColliderKind::of(*shape))
                {
                    *shape = kind.initial_shape();
                }
                match (shape, fields.kind.current()) {
                    (ColliderShape::Sphere { radius }, Some(ColliderKind::Sphere)) => {
                        *radius = fields.radius.write(*radius, Text::ComponentRadius)?;
                    }
                    (ColliderShape::Box { half_extents }, Some(ColliderKind::Box)) => {
                        fields.size.write(
                            half_extents,
                            Text::ComponentSize,
                            |extent| extent * 2.0,
                            |size| size * 0.5,
                        )?;
                    }
                    (ColliderShape::Capsule { radius, height }, Some(ColliderKind::Capsule)) => {
                        *radius = fields.radius.write(*radius, Text::ComponentRadius)?;
                        *height = fields.height.write(*height, Text::ComponentHeight)?;
                    }
                    (ColliderShape::Mesh { convex }, Some(ColliderKind::Mesh)) => {
                        fields.convex.write(convex)
                    }
                    _ => {}
                }
                *friction = fields.friction.write(*friction, Text::ColliderFriction)?;
                *bounciness = fields
                    .bounciness
                    .write(*bounciness, Text::ColliderBounciness)?;
            }
            (
                Properties::RigidBody(fields),
                Component::RigidBody {
                    body_type,
                    mass,
                    linear_damping,
                    angular_damping,
                    gravity_scale,
                    lock_translation,
                    lock_rotation,
                    ccd,
                    wind,
                },
            ) => {
                *wind = fields.wind.write(*wind, Text::WindAmount)?;
                fields.locks.write(lock_translation, lock_rotation);
                fields.body_type.write(body_type);
                *mass = fields.mass.write(*mass, Text::ComponentMass)?;
                *linear_damping = fields
                    .linear_damping
                    .write(*linear_damping, Text::ComponentLinearDamping)?;
                *angular_damping = fields
                    .angular_damping
                    .write(*angular_damping, Text::ComponentAngularDamping)?;
                *gravity_scale = fields
                    .gravity_scale
                    .write(*gravity_scale, Text::ComponentGravityScale)?;
                fields.ccd.write(ccd);
            }
            (Properties::GameUi(fields), kind) => fields.write(kind)?,
            (Properties::Audio(fields), Component::AudioSource(source)) => fields.write(source)?,
            (
                Properties::Light(fields),
                Component::Light {
                    color,
                    intensity,
                    kind,
                    ..
                },
            ) => {
                fields.write(color, intensity, kind)?;
            }
            (Properties::Particles(fields), Component::ParticleSystem(system)) => {
                fields.write(system)
            }
            (Properties::Camera(fields), Component::Camera { view, priority, .. }) => {
                fields.write(view, priority)?
            }
            (Properties::Sprite(fields), Component::SpriteRenderer(sprite)) => {
                fields.write(sprite)?
            }
            (
                Properties::Animator(fields),
                Component::Animator {
                    playback_speed,
                    root_motion,
                    ..
                },
            ) => fields.write(&component.id, playback_speed, root_motion)?,
            (Properties::Player(fields), Component::AnimationPlayer(player)) => {
                fields.write(player)?
            }
            (
                Properties::Controller(fields),
                Component::CharacterController {
                    radius,
                    height,
                    offset,
                    slope_limit_degrees,
                    step_height,
                    skin_width,
                    snap_to_ground,
                },
            ) => fields.write(kinds::ControllerValues {
                radius,
                height,
                offset,
                slope: slope_limit_degrees,
                step: step_height,
                skin: skin_width,
                snap: snap_to_ground,
            })?,
            (Properties::Agent(fields), Component::NavAgent(agent)) => fields.write(agent)?,
            (Properties::Flare(fields), Component::LensFlare(flare)) => fields.write(flare)?,
            (Properties::Light2d(fields), Component::Light2d(light)) => fields.write(light)?,
            (properties, Component::Script { binding, .. }) => {
                if self.enabled.edit.is_some() {
                    binding.enabled = component.enabled;
                }
                if let Properties::Script(fields) = properties {
                    fields.write(binding)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

pub(super) struct ComponentMenu {
    pub action: component_menu::Action,
    label: Text,
    ordinal: usize,
}

impl ComponentMenu {
    pub fn index(&self, object: &ObjectNode) -> Option<usize> {
        object
            .components
            .iter()
            .enumerate()
            .filter(|(_, item)| component_label(&item.kind) == self.label)
            .nth(self.ordinal)
            .map(|(index, _)| index)
    }
}

pub(super) struct MultiInspector {
    enabled: Field<bool>,
    layer: Option<rot_scene::physics_settings::LayerAssignment>,
    position: Vector,
    rotation: Vector,
    scale: Vector,
    components: Vec<SharedComponent>,
}

impl MultiInspector {
    pub(super) fn new<'a>(mut selected: impl Iterator<Item = &'a ObjectNode>) -> Option<Self> {
        let first = selected.next()?;
        let mut result = Self {
            enabled: Field::new(first.enabled),
            layer: None,
            position: Vector::new(first.transform.translation),
            rotation: Vector::new(first.transform.rotation.map(f32::to_degrees)),
            scale: Vector::new(first.transform.scale),
            components: Vec::new(),
        };
        for (index, component) in first.components.iter().enumerate() {
            let ordinal = result
                .components
                .iter()
                .filter(|entry| entry.matches(component))
                .count();
            result.components.push(SharedComponent::new(
                component,
                ordinal,
                index,
                first.components.len(),
            ));
        }
        for object in selected {
            result.enabled.observe(&object.enabled);
            result.position.observe(object.transform.translation);
            result
                .rotation
                .observe(object.transform.rotation.map(f32::to_degrees));
            result.scale.observe(object.transform.scale);
            result.components.retain_mut(|entry| {
                let Some((index, other)) = object
                    .components
                    .iter()
                    .enumerate()
                    .filter(|(_, component)| entry.matches(component))
                    .nth(entry.ordinal)
                else {
                    return false;
                };
                entry.observe(other);
                entry.move_up |= index > 0;
                entry.move_down |= index + 1 < object.components.len();
                true
            });
        }
        Some(result)
    }

    pub(super) fn header(&mut self, ui: &mut egui::Ui) -> TransformEdit {
        self.enabled.checkbox(ui, Text::ComponentEnabled.plain());
        let frame = ui_kit::inspector_card(ui);
        let card = ui.make_persistent_id("shared-transform-card");
        ui_kit::filter::frame_card(ui, frame, card, Text::ComponentTransform.plain(), |ui| {
            ui.set_min_width(ui.available_width());
            self.transform_fields(ui)
        })
    }

    fn transform_fields(&mut self, ui: &mut egui::Ui) -> TransformEdit {
        ui.strong(Text::ComponentTransform.plain());
        let max_rotation = f64::from(10_000.0_f32.to_degrees());
        let mut edit = self.position.show(
            ui,
            Text::ComponentPosition,
            0.01,
            Some(-10_000.0..=10_000.0),
        );
        edit.merge(self.rotation.show(
            ui,
            Text::ComponentRotation,
            1.0,
            Some(-max_rotation..=max_rotation),
        ));
        edit.merge(
            self.scale
                .show(ui, Text::ComponentScale, 0.01, Some(0.001..=1_000.0)),
        );
        edit
    }

    pub(super) fn preview_transform(&self, object: &ObjectNode) -> Result<Transform, SceneError> {
        let mut transform = object.transform.clone();
        self.position.write(
            &mut transform.translation,
            Text::ComponentPosition,
            identity,
            identity,
        )?;
        self.rotation.write(
            &mut transform.rotation,
            Text::ComponentRotation,
            f32::to_degrees,
            f32::to_radians,
        )?;
        self.scale.write(
            &mut transform.scale,
            Text::ComponentScale,
            identity,
            identity,
        )?;
        Ok(transform)
    }

    pub(super) fn reset_transforms<'a>(
        &mut self,
        mut selected: impl Iterator<Item = &'a ObjectNode>,
    ) {
        let Some(first) = selected.next() else {
            return;
        };
        let mut position = Vector::new(first.transform.translation);
        let mut rotation = Vector::new(first.transform.rotation.map(f32::to_degrees));
        let mut scale = Vector::new(first.transform.scale);
        for object in selected {
            position.observe(object.transform.translation);
            rotation.observe(object.transform.rotation.map(f32::to_degrees));
            scale.observe(object.transform.scale);
        }
        self.position = position;
        self.rotation = rotation;
        self.scale = scale;
    }

    pub(super) fn components(
        &mut self,
        ui: &mut egui::Ui,
        assets: &ComponentAssets<'_>,
        clipboard: Option<&ComponentInstance>,
        mixer: &AudioMixerSettings,
    ) -> (TransformEdit, Option<ComponentMenu>) {
        let mut edit = TransformEdit::default();
        let mut menu = None;
        for component in &mut self.components {
            // Two components of one kind on an object keep separate widgets.
            let (field, chosen) = ui
                .push_id(
                    (
                        "shared-component",
                        component.label.plain(),
                        component.ordinal,
                    ),
                    |ui| {
                        let id = ui.make_persistent_id("shared-component-card");
                        let frame = ui_kit::inspector_card(ui);
                        let title = component.label.plain();
                        ui_kit::filter::frame_card(ui, frame, id, title, |ui| {
                            component.show(ui, assets, clipboard, mixer)
                        })
                    },
                )
                .inner;
            edit.merge(field);
            menu = menu.or(chosen);
        }
        (edit, menu)
    }

    /// Note what turning Root Motion on gives each selected Animator: its
    /// bone and the object it moves, which depend on the object's parents.
    pub(super) fn with_scene(mut self, objects: &[ObjectNode], selected: &[&ObjectNode]) -> Self {
        for shared in &mut self.components {
            let Properties::Animator(fields) = &mut shared.properties else {
                continue;
            };
            for object in selected {
                if let Some(component) = object
                    .components
                    .iter()
                    .filter(|component| shared.label == component_label(&component.kind))
                    .nth(shared.ordinal)
                {
                    if let Component::Animator { binding, .. } = &component.kind {
                        fields.turned_on.insert(
                            component.id.clone(),
                            super::component_root_motion::turned_on(binding, &object.id, objects),
                        );
                    }
                }
            }
        }
        self
    }

    pub(super) fn set_layer(&mut self, layer: rot_scene::physics_settings::LayerAssignment) {
        self.layer = Some(layer);
    }

    pub(super) fn dirty(&self) -> bool {
        self.enabled.edit.is_some()
            || self.layer.is_some()
            || self.position.dirty()
            || self.rotation.dirty()
            || self.scale.dirty()
            || self.components.iter().any(SharedComponent::dirty)
    }

    pub(super) fn edit(&self, object: &ObjectNode) -> Result<ObjectNode, SceneError> {
        let mut object = object.clone();
        self.enabled.write(&mut object.enabled);
        if let Some(layer) = self.layer {
            object.set_layer_assignment(layer);
        }
        self.position.write(
            &mut object.transform.translation,
            Text::ComponentPosition,
            identity,
            identity,
        )?;
        self.rotation.write(
            &mut object.transform.rotation,
            Text::ComponentRotation,
            f32::to_degrees,
            f32::to_radians,
        )?;
        self.scale.write(
            &mut object.transform.scale,
            Text::ComponentScale,
            identity,
            identity,
        )?;
        for shared in self.components.iter().filter(|component| component.dirty()) {
            if let Some(component) = object
                .components
                .iter_mut()
                .filter(|component| shared.matches(component))
                .nth(shared.ordinal)
            {
                shared.write(component)?;
            }
        }
        Ok(object)
    }
}

#[cfg(test)]
#[path = "component_multi_tests.rs"]
mod kind_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::{
        component_scene::{ComponentScene, ComponentSession},
        Scene, Session,
    };

    #[test]
    fn batch_edits_preserve_each_objects_untouched_fields_and_undo_together() {
        let mut source = Scene::demo();
        source.objects.truncate(1);
        let mut scene = ComponentScene::from_legacy(&Session::new(source).unwrap()).unwrap();
        let first = &mut scene.objects[0];
        first.transform.translation = [1.0, 2.0, 3.0];
        let mut other = first.clone();
        other.id = "other".into();
        other.transform.translation = [5.0, 6.0, 7.0];
        other.transform.rotation[0] = 0.25;
        other.components[0].id = "other-mesh".into();
        let Component::MeshRenderer { tint, geometry, .. } = &mut other.components[0].kind else {
            panic!("mesh")
        };
        *tint = [0.2, 0.4, 0.6, 1.0];
        *geometry = Geometry::Primitive {
            shape: rot_scene::Primitive::Sphere,
        };
        scene.objects.push(other);

        let mut batch = MultiInspector::new(scene.objects.iter()).unwrap();
        assert!(batch.position.0[0].baseline.is_empty());
        batch.position.0[0].text = "1".into();
        batch.position.0[1].text = "+=1".into();
        let Properties::Mesh(fields) = &mut batch.components[0].properties else {
            panic!("shared mesh")
        };
        assert!(fields.geometry.current().is_none());
        fields.geometry.set(Geometry::Cube);
        let mut session = ComponentSession::new(scene.clone()).unwrap();
        let edits = || {
            scene
                .objects
                .iter()
                .map(|object| batch.edit(object))
                .collect::<Result<Vec<_>, _>>()
        };
        assert_eq!(session.put_objects(0, edits().unwrap()).unwrap(), 1);
        for (index, edited) in session.scene().objects.iter().enumerate() {
            let mut expected = scene.objects[index].clone();
            expected.transform.translation[0] = 1.0;
            expected.transform.translation[1] += 1.0;
            let Component::MeshRenderer { geometry, .. } = &mut expected.components[0].kind else {
                panic!("mesh")
            };
            *geometry = Geometry::Cube;
            assert_eq!(edited, &expected);
        }
        session.undo(1).unwrap();
        assert_eq!(session.scene(), &scene);
        batch.scale.0[1].text = "0".into();
        let invalid = scene
            .objects
            .iter()
            .map(|object| batch.edit(object))
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(session.put_objects(2, invalid).is_err());
        assert_eq!(session.revision(), 2);
        assert_eq!(session.scene(), &scene);
    }

    #[test]
    fn constrain_to_2d_edits_every_selected_body_in_one_undo_step() {
        let mut source = Scene::demo();
        source.objects.truncate(1);
        let mut scene = ComponentScene::from_legacy(&Session::new(source).unwrap()).unwrap();
        let body = |id: &str, lock_rotation: [bool; 3]| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::RigidBody {
                body_type: RigidBodyType::Dynamic,
                mass: 1.0,
                linear_damping: 0.0,
                angular_damping: 0.05,
                gravity_scale: 1.0,
                lock_translation: [false; 3],
                lock_rotation,
                ccd: false,
                wind: 0.0,
            },
        };
        let first = &mut scene.objects[0];
        first.components.push(body("first-rb", [false; 3]));
        let mut other = first.clone();
        other.id = "other".into();
        other.components[0].id = "other-mesh".into();
        other.components.last_mut().unwrap().id = "other-rb".into();
        other.components.last_mut().unwrap().kind = body("x", [false, false, true]).kind;
        scene.objects.push(other);

        let mut batch = MultiInspector::new(scene.objects.iter()).unwrap();
        let shared = batch
            .components
            .iter_mut()
            .find_map(|shared| match &mut shared.properties {
                Properties::RigidBody(fields) => Some(fields),
                _ => None,
            })
            .expect("shared rigid body");
        assert!(shared.locks.rotation[2].current().is_none(), "mixed");
        shared.locks.constrain_to_2d();
        let mut session = ComponentSession::new(scene.clone()).unwrap();
        let edited = scene
            .objects
            .iter()
            .map(|object| batch.edit(object))
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(session.put_objects(0, edited).unwrap(), 1);
        for object in &session.scene().objects {
            let Some(Component::RigidBody {
                lock_translation,
                lock_rotation,
                ..
            }) = object.components.last().map(|component| &component.kind)
            else {
                panic!("rigid body")
            };
            assert_eq!(*lock_translation, [false, false, true], "{}", object.id);
            assert_eq!(lock_rotation[..2], [true, true], "{}", object.id);
        }
        let Some(Component::RigidBody { lock_rotation, .. }) = session.scene().objects[1]
            .components
            .last()
            .map(|c| &c.kind)
        else {
            panic!("rigid body")
        };
        assert!(lock_rotation[2], "an untouched flag keeps its value");
        session.undo(1).unwrap();
        assert_eq!(session.scene(), &scene);
    }

    #[test]
    fn cast_shadows_static_and_cross_fade_show_mixed_and_set_every_renderer() {
        let mut source = Scene::demo();
        source.objects.truncate(1);
        let mut scene = ComponentScene::from_legacy(&Session::new(source).unwrap()).unwrap();
        let mut other = scene.objects[0].clone();
        other.id = "other".into();
        other.components[0].id = "other-mesh".into();
        let Component::MeshRenderer {
            cast_shadows,
            is_static,
            cross_fade,
            tint,
            ..
        } = &mut other.components[0].kind
        else {
            panic!("mesh")
        };
        *cast_shadows = CastShadows::Off;
        *is_static = true;
        *cross_fade = true;
        *tint = [0.2, 0.4, 0.6, 1.0];
        scene.objects.push(other);

        let mut batch = MultiInspector::new(scene.objects.iter()).unwrap();
        let Properties::Mesh(fields) = &mut batch.components[0].properties else {
            panic!("shared mesh")
        };
        assert!(fields.cast_shadows.current().is_none(), "mixed");
        assert!(fields.is_static.current().is_none(), "mixed");
        assert!(fields.cross_fade.current().is_none(), "mixed");
        fields.cast_shadows.set(CastShadows::ShadowsOnly);
        fields.is_static.set(true);
        fields.cross_fade.set(true);
        let mut session = ComponentSession::new(scene.clone()).unwrap();
        let edited = scene
            .objects
            .iter()
            .map(|object| batch.edit(object))
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(session.put_objects(0, edited).unwrap(), 1);
        for (index, object) in session.scene().objects.iter().enumerate() {
            let Component::MeshRenderer {
                cast_shadows,
                is_static,
                cross_fade,
                tint,
                ..
            } = &object.components[0].kind
            else {
                panic!("mesh")
            };
            assert_eq!(
                (*cast_shadows, *is_static, *cross_fade),
                (CastShadows::ShadowsOnly, true, true)
            );
            let Component::MeshRenderer { tint: kept, .. } =
                &scene.objects[index].components[0].kind
            else {
                panic!("mesh")
            };
            assert_eq!(tint, kept, "an untouched tint keeps its value");
        }
        session.undo(1).unwrap();
        assert_eq!(session.scene(), &scene);
    }
}
