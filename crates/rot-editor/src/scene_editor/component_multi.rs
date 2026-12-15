//! Mixed values are a view of the selection. Only explicit edits are applied.
use super::component_inspector::{
    component_label, geometry_choices, geometry_name, rigid_body_type_label, ColliderKind,
    TransformEdit,
};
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
#[path = "component_multi_ui.rs"]
mod game_ui;
#[path = "component_multi_light.rs"]
mod light;
#[path = "component_multi_lock.rs"]
mod lock;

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
                .response;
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
        let response =
            ui.add(egui::Checkbox::new(&mut checked, label).indeterminate(current.is_none()));
        if response.changed() {
            self.set(checked);
        }
        response
    }
}

struct Number {
    common: Option<f32>,
    baseline: String,
    text: String,
    scrub_value: Option<f64>,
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
        let text = value.to_string();
        Self {
            common: Some(value),
            baseline: text.clone(),
            text,
            scrub_value: None,
        }
    }

    fn observe(&mut self, value: f32) {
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
            .or_else(|| ui_kit::eval_number(&self.text, self.common.map(f64::from)))
            .or_else(|| self.common.map(f64::from))
        {
            let mut next = base + delta;
            if let Some(range) = range {
                next = next.clamp(*range.start(), *range.end());
            }
            if next.is_finite() {
                self.scrub_value = Some(next);
                self.text = format_scrub(next);
            }
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, label: Text, width: f32) -> bool {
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
        component_field::remember_test_field(ui, label, response.id);
        let changed = self.text != before;
        if changed {
            self.scrub_value = None;
        }
        response.widget_info(|| {
            let mut info = egui::WidgetInfo::text_edit(true, &self.baseline, &self.text, "");
            info.label = Some(label.plain().to_owned());
            info
        });
        let invalid = changed
            && ui_kit::eval_number(&self.text, self.common.map(f64::from)).is_none()
            && !(mixed && parse_relative_scrub(&self.text).is_some());
        if invalid {
            self.text = before;
        } else if changed {
            component_field::note(ui, label);
        }
        component_field::number_feedback(ui, &response, changed.then_some(invalid));
        changed && !invalid
    }

    fn write(&self, value: f32, label: Text) -> Result<f32, SceneError> {
        if !self.dirty() {
            return Ok(value);
        }
        ui_kit::eval_number(&self.text, Some(f64::from(value)))
            .map(|number| number as f32)
            .filter(|number| number.is_finite())
            .ok_or_else(|| {
                SceneError::Invalid(format!("Enter a valid number for {}.", label.plain()))
            })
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
    Particles(Box<component_particles::MultiFields>),
    EnabledOnly,
}

pub(super) struct ComponentAssets<'a> {
    pub(super) meshes: &'a rot_app::MeshMap,
    pub(super) browser: &'a Browser,
    pub(super) texture_store: Option<&'a rot_assets::AssetStore>,
    pub(super) materials: &'a BTreeMap<String, OpaqueMaterial>,
    pub(super) material_files: &'a BTreeMap<String, rot_assets::MaterialFile>,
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
                ..
            } => Properties::Mesh(Box::new(MeshFields {
                geometry: Field::new(geometry.clone()),
                tint: Field::new(*tint),
                material: Field::new(material.clone()),
                cast_shadows: Field::new(*cast_shadows),
                is_static: Field::new(*is_static),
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
                    radius: Number::new(radius),
                    size: Vector::new(size),
                    height: Number::new(height),
                    convex: Field::new(convex),
                    friction: Number::new(*friction),
                    bounciness: Number::new(*bounciness),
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
                ..
            } => Properties::RigidBody(Box::new(RigidBodyFields {
                body_type: Field::new(*body_type),
                mass: Number::new(*mass),
                linear_damping: Number::new(*linear_damping),
                angular_damping: Number::new(*angular_damping),
                gravity_scale: Number::new(*gravity_scale),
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
            } => light::Fields::new(*color, *intensity, kind)
                .map(|fields| Properties::Light(Box::new(fields)))
                .unwrap_or(Properties::EnabledOnly),
            Component::ParticleSystem(system) => {
                Properties::Particles(Box::new(component_particles::MultiFields::new(system)))
            }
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
                    ..
                },
            ) => {
                fields.geometry.observe(geometry);
                fields.tint.observe(tint);
                fields.material.observe(material);
                fields.cast_shadows.observe(cast_shadows);
                fields.is_static.observe(is_static);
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
                    ..
                },
            ) => {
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
                },
            ) => {
                fields.observe(*color, *intensity, kind);
            }
            (Properties::Particles(fields), Component::ParticleSystem(system)) => {
                fields.observe(system)
            }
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
                        || fields.locks.dirty()
                        || fields.ccd.edit.is_some()
                }
                Properties::GameUi(fields) => fields.dirty(),
                Properties::Audio(fields) => fields.dirty(),
                Properties::Light(fields) => fields.dirty(),
                Properties::Particles(fields) => fields.dirty(),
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
        let header = egui::collapsing_header::CollapsingState::load_with_default_open(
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
        let (_, title, _) = header.body_unindented(|ui| {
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
                        ui_kit::property_row_with_label(ui, Text::MeshStatic.plain(), |ui, label| {
                            let previous = fields.is_static.current().copied();
                            let _tick = fields
                                .is_static
                                .checkbox(ui, "")
                                .labelled_by(label)
                                .on_hover_text(Text::MeshStaticHint.plain());
                            #[cfg(test)]
                            component_field::remember_test_field(ui, Text::MeshStatic, _tick.id);
                            if fields.is_static.current().copied() != previous {
                                component_field::note(ui, Text::MeshStatic);
                            }
                        });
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
                    Properties::GameUi(fields) => edit.submit |= fields.show(ui),
                    Properties::Audio(fields) => edit.submit |= fields.show(ui, mixer),
                    Properties::Light(fields) => edit.submit |= fields.show(ui),
                    Properties::Particles(fields) => edit.submit |= fields.show(ui, assets.texture_store),
                    Properties::EnabledOnly => {}
                }
            });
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
                    ..
                },
            ) => {
                fields.geometry.write(geometry);
                fields.tint.write(tint);
                fields.material.write(material);
                fields.cast_shadows.write(cast_shadows);
                fields.is_static.write(is_static);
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
                    ..
                },
            ) => {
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
                },
            ) => {
                fields.write(color, intensity, kind)?;
            }
            (Properties::Particles(fields), Component::ParticleSystem(system)) => {
                fields.write(system)
            }
            (_, Component::Script { binding, .. }) if self.enabled.edit.is_some() => {
                binding.enabled = component.enabled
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
        ui_kit::inspector_card(ui)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                self.transform_fields(ui)
            })
            .inner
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
            let (field, chosen) = ui_kit::inspector_card(ui)
                .show(ui, |ui| component.show(ui, assets, clipboard, mixer))
                .inner;
            edit.merge(field);
            menu = menu.or(chosen);
        }
        (edit, menu)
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
    fn cast_shadows_and_static_show_mixed_and_set_every_renderer() {
        let mut source = Scene::demo();
        source.objects.truncate(1);
        let mut scene = ComponentScene::from_legacy(&Session::new(source).unwrap()).unwrap();
        let mut other = scene.objects[0].clone();
        other.id = "other".into();
        other.components[0].id = "other-mesh".into();
        let Component::MeshRenderer {
            cast_shadows,
            is_static,
            tint,
            ..
        } = &mut other.components[0].kind
        else {
            panic!("mesh")
        };
        *cast_shadows = CastShadows::Off;
        *is_static = true;
        *tint = [0.2, 0.4, 0.6, 1.0];
        scene.objects.push(other);

        let mut batch = MultiInspector::new(scene.objects.iter()).unwrap();
        let Properties::Mesh(fields) = &mut batch.components[0].properties else {
            panic!("shared mesh")
        };
        assert!(fields.cast_shadows.current().is_none(), "mixed");
        assert!(fields.is_static.current().is_none(), "mixed");
        fields.cast_shadows.set(CastShadows::ShadowsOnly);
        fields.is_static.set(true);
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
                tint,
                ..
            } = &object.components[0].kind
            else {
                panic!("mesh")
            };
            assert_eq!(
                (*cast_shadows, *is_static),
                (CastShadows::ShadowsOnly, true)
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
