//! Particle System authoring and the disposable Scene-view preview.
use super::component_field;
use crate::scene_editor::combo_focus::ComboFocus;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_assets::AssetStore;
use rot_scene::component_scene::{Geometry, ObjectNode};
use rot_scene::particles::{
    Burst, ColorKey, ParticleBlend, ParticleCollision, ParticleMesh, ParticleNoise, ParticleShape,
    ParticleSystem, ParticleTrail, SheetMode, SimulationSpace, SubEmitter, SubEmitterTrigger,
    MAX_DEGREES, MAX_SHEET_CELLS, SHEET_FRAME_RATE,
};
use std::ops::RangeInclusive;

const LIMIT: f32 = 1_000_000.0;
const MIN_SECONDS: f32 = 0.001;

macro_rules! property_list {
    ($($variant:ident => $field:ident),+ $(,)?) => {
        #[derive(Clone, Copy)]
        enum Property { $($variant),+ }

        fn difference(left: &ParticleSystem, right: &ParticleSystem) -> u32 {
            let mut fields = 0;
            $(if left.$field != right.$field { fields |= Property::$variant.bit(); })+
            fields
        }

        fn apply(values: &ParticleSystem, edits: u32, target: &mut ParticleSystem) {
            $(if edits & Property::$variant.bit() != 0 {
                target.$field.clone_from(&values.$field);
            })+
        }
    };
}

property_list! {
    Duration => duration, Looping => looping, PlayOnStart => play_on_start,
    MaxParticles => max_particles, Lifetime => start_lifetime, Speed => start_speed,
    Size => start_size, Color => start_color, Gravity => gravity_modifier, Drag => drag, Force => force,
    Wind => wind,
    Space => simulation_space, Rate => emission_rate, Bursts => bursts,
    Shape => shape, ColorLifetime => color_over_lifetime, SizeLifetime => size_over_lifetime,
    SizeCurve => size_curve, Texture => texture, Blend => blend, Collision => collision,
    StartRotation => start_rotation, Spin => spin, SpinDirection => random_spin_direction,
    SheetColumns => sheet_columns, SheetRows => sheet_rows, Frames => sheet_mode,
    FrameRate => sheet_frame_rate, Trail => trail, OnGpu => simulate_on_gpu,
}

impl Property {
    fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// Noise, Sub Emitter and Render As values a multi-object edit sets one by
/// one, so each system keeps the ones not edited.
#[derive(Clone, Copy)]
enum Part {
    NoiseOn,
    Strength,
    Frequency,
    Scroll,
    /// Sub Emitter `n`'s Trigger, then its Count.
    Trigger(usize),
    Count(usize),
    /// Render As Mesh, and what it sets besides the mesh and material.
    MeshOn,
    MeshShadows,
    MeshTumble,
}

impl Part {
    fn bit(self) -> u32 {
        1 << match self {
            Self::NoiseOn => 0,
            Self::Strength => 1,
            Self::Frequency => 2,
            Self::Scroll => 3,
            Self::Trigger(index) => 4 + 2 * index,
            Self::Count(index) => 5 + 2 * index,
            // After the last of the sub emitters.
            Self::MeshOn => 4 + 2 * SubEmitter::MAX,
            Self::MeshShadows => 5 + 2 * SubEmitter::MAX,
            Self::MeshTumble => 6 + 2 * SubEmitter::MAX,
        }
    }
}

const NOISE_VALUES: u32 = 0b1110;

fn mesh_values() -> u32 {
    Part::MeshShadows.bit() | Part::MeshTumble.bit()
}

fn part_difference(left: &ParticleSystem, right: &ParticleSystem) -> u32 {
    let mut parts = 0;
    match (&left.noise, &right.noise) {
        (Some(left), Some(right)) => {
            for (part, differs) in [
                (Part::Strength, left.strength != right.strength),
                (Part::Frequency, left.frequency != right.frequency),
                (Part::Scroll, left.scroll_speed != right.scroll_speed),
            ] {
                if differs {
                    parts |= part.bit();
                }
            }
        }
        (None, None) => {}
        _ => parts |= Part::NoiseOn.bit() | NOISE_VALUES,
    }
    match (&left.mesh, &right.mesh) {
        (Some(left), Some(right)) => {
            if left.cast_shadows != right.cast_shadows {
                parts |= Part::MeshShadows.bit();
            }
            if left.tumble != right.tumble {
                parts |= Part::MeshTumble.bit();
            }
        }
        (None, None) => {}
        _ => parts |= Part::MeshOn.bit() | mesh_values(),
    }
    for (index, (left, right)) in left
        .sub_emitters
        .iter()
        .zip(&right.sub_emitters)
        .enumerate()
    {
        if left.trigger != right.trigger {
            parts |= Part::Trigger(index).bit();
        }
        if left.count != right.count {
            parts |= Part::Count(index).bit();
        }
    }
    parts
}

pub(in crate::scene_editor) struct MultiFields {
    values: ParticleSystem,
    mixed: u32,
    edits: u32,
    /// Noise and Sub Emitter parts that differ, and those edited.
    parts_mixed: u32,
    parts_edited: u32,
    /// Sub Emitters are shared only while every system has as many.
    same_sub_emitters: bool,
}

impl MultiFields {
    pub(in crate::scene_editor) fn new(value: &ParticleSystem) -> Self {
        Self {
            values: value.clone(),
            mixed: 0,
            edits: 0,
            parts_mixed: 0,
            parts_edited: 0,
            same_sub_emitters: true,
        }
    }

    pub(in crate::scene_editor) fn observe(&mut self, other: &ParticleSystem) {
        self.mixed |= difference(&self.values, other);
        self.parts_mixed |= part_difference(&self.values, other);
        self.same_sub_emitters &= self.values.sub_emitters.len() == other.sub_emitters.len();
    }

    pub(in crate::scene_editor) fn dirty(&self) -> bool {
        self.edits != 0 || self.parts_edited != 0
    }

    /// Noise values and each Sub Emitter's Trigger and Count are shared one
    /// by one; a Sub Emitter's target object stays per system.
    pub(in crate::scene_editor) fn show(
        &mut self,
        ui: &mut egui::Ui,
        assets: Option<&AssetStore>,
    ) -> bool {
        let mixed = self.parts_mixed & !self.parts_edited;
        let (changed, mut parts) = draw_fields(
            ui,
            &mut self.values,
            (self.mixed & !self.edits, mixed),
            assets,
            None,
            None,
        );
        self.edits |= changed;
        ui_kit::section(ui, Text::ParticleNoise.plain(), false, |ui| {
            parts |= noise(ui, &mut self.values, mixed);
        });
        ui_kit::section(ui, Text::ParticleSubEmitters.plain(), false, |ui| {
            if self.same_sub_emitters {
                parts |= shared_sub_emitters(ui, &mut self.values.sub_emitters, mixed);
            } else {
                ui.label(egui::RichText::new(Text::ScriptEditOneAtATime.plain()).weak())
                    .on_hover_text(Text::ParticleSubEmittersDiffer.plain());
            }
        });
        // Noise turned on in a mixed selection keeps each system's values.
        if parts & Part::NoiseOn.bit() != 0 {
            self.parts_mixed &= !NOISE_VALUES;
        }
        if parts & Part::MeshOn.bit() != 0 {
            self.parts_mixed &= !mesh_values();
        }
        self.parts_edited |= parts;
        changed != 0 || parts != 0
    }

    /// Set Noise Strength as typing it in the shared field does.
    #[cfg(test)]
    pub(in crate::scene_editor) fn edit_noise_strength(&mut self, strength: f32) {
        assert!(
            self.parts_mixed & Part::Strength.bit() != 0,
            "mixed strength"
        );
        if let Some(noise) = &mut self.values.noise {
            noise.strength = strength;
        }
        self.parts_edited |= Part::Strength.bit();
    }

    /// Choose a Sub Emitter's Trigger as the shared dropdown does.
    #[cfg(test)]
    pub(in crate::scene_editor) fn edit_sub_trigger(
        &mut self,
        index: usize,
        trigger: SubEmitterTrigger,
    ) {
        assert!(self.same_sub_emitters);
        self.values.sub_emitters[index].trigger = trigger;
        self.parts_edited |= Part::Trigger(index).bit();
    }

    pub(in crate::scene_editor) fn write(&self, value: &mut ParticleSystem) {
        apply(&self.values, self.edits, value);
        let edited = |part: Part| self.parts_edited & part.bit() != 0;
        if edited(Part::NoiseOn) {
            value.noise = match (&self.values.noise, value.noise) {
                (None, _) => None,
                (Some(_), Some(own)) => Some(own),
                (Some(shared), None) => Some(*shared),
            };
        }
        if edited(Part::MeshOn) {
            value.mesh = match (&self.values.mesh, value.mesh.take()) {
                (None, _) => None,
                (Some(_), Some(own)) => Some(own),
                // The mesh and material stay per system: a new one is a cube.
                (Some(shared), None) => Some(ParticleMesh {
                    cast_shadows: shared.cast_shadows,
                    tumble: shared.tumble,
                    ..Default::default()
                }),
            };
        }
        if let (Some(shared), Some(own)) = (&self.values.mesh, &mut value.mesh) {
            if edited(Part::MeshShadows) {
                own.cast_shadows = shared.cast_shadows;
            }
            if edited(Part::MeshTumble) {
                own.tumble = shared.tumble;
            }
        }
        if let (Some(shared), Some(own)) = (&self.values.noise, &mut value.noise) {
            if edited(Part::Strength) {
                own.strength = shared.strength;
            }
            if edited(Part::Frequency) {
                own.frequency = shared.frequency;
            }
            if edited(Part::Scroll) {
                own.scroll_speed = shared.scroll_speed;
            }
        }
        for (index, (shared, own)) in self
            .values
            .sub_emitters
            .iter()
            .zip(&mut value.sub_emitters)
            .enumerate()
        {
            if edited(Part::Trigger(index)) {
                own.trigger = shared.trigger;
            }
            if edited(Part::Count(index)) {
                own.count = shared.count;
            }
        }
    }
}

/// The system being edited, for the Sub Emitters target picker.
#[derive(Clone, Copy)]
pub(in crate::scene_editor) struct Owner<'a> {
    pub object: &'a str,
    pub component: &'a str,
    pub objects: &'a [ObjectNode],
}

/// Draws the Geometry and Material rows of a Render As Mesh system.
pub(in crate::scene_editor) type MeshRows<'a> =
    &'a mut dyn FnMut(&mut egui::Ui, &mut Geometry, &mut Option<String>);

/// `mesh_rows` is absent where a mesh cannot be chosen, as in the live
/// Inspector.
pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    value: &mut ParticleSystem,
    assets: Option<&AssetStore>,
    owner: Owner<'_>,
    mesh_rows: Option<MeshRows<'_>>,
) {
    draw_fields(ui, value, (0, 0), assets, Some(owner), mesh_rows);
}

fn draw_fields(
    ui: &mut egui::Ui,
    value: &mut ParticleSystem,
    (mixed, parts_mixed): (u32, u32),
    assets: Option<&AssetStore>,
    owner: Option<Owner<'_>>,
    mesh_rows: Option<MeshRows<'_>>,
) -> (u32, u32) {
    use Property::*;
    let mut parts = 0;
    let mixed = |property: Property| mixed & property.bit() != 0;
    let mut edits = 0;
    let mut record = |property: Property, changed| {
        if changed {
            edits |= property.bit();
        }
    };

    ui_kit::section(ui, Text::ParticleMain.plain(), false, |ui| {
        let shortest_duration = value
            .bursts
            .iter()
            .map(|burst| burst.time)
            .fold(MIN_SECONDS, f32::max);
        record(
            Duration,
            number(
                ui,
                Text::ParticleDuration,
                &mut value.duration,
                0.1,
                shortest_duration..=LIMIT,
                mixed(Duration),
                " s",
            ),
        );
        record(
            Looping,
            checkbox(
                ui,
                Text::ParticleLooping,
                &mut value.looping,
                mixed(Looping),
            ),
        );
        record(
            PlayOnStart,
            checkbox(
                ui,
                Text::ParticlePlayOnStart,
                &mut value.play_on_start,
                mixed(PlayOnStart),
            ),
        );
        let mut count = value.max_particles as i32;
        let changed = number(
            ui,
            Text::ParticleMaxParticles,
            &mut count,
            1.0,
            1..=LIMIT as i32,
            mixed(MaxParticles),
            "",
        );
        value.max_particles = count as u32;
        record(MaxParticles, changed);
        record(OnGpu, simulate_on_gpu(ui, value, mixed(OnGpu)));
        for (property, label, values, floor, unit) in [
            (
                Lifetime,
                Text::ParticleStartLifetime,
                &mut value.start_lifetime,
                MIN_SECONDS,
                " s",
            ),
            (
                Speed,
                Text::ParticleStartSpeed,
                &mut value.start_speed,
                0.0,
                "",
            ),
            (
                Size,
                Text::ParticleStartSize,
                &mut value.start_size,
                0.0,
                "",
            ),
        ] {
            record(
                property,
                shared_value(ui, label, mixed(property), |ui| {
                    pair(ui, label, values, true, floor..=LIMIT, unit)
                }),
            );
        }
        record(
            Color,
            shared_value(ui, Text::ParticleStartColor, mixed(Color), |ui| {
                color(ui, Text::ParticleStartColor, &mut value.start_color)
            }),
        );
        record(
            Gravity,
            number(
                ui,
                Text::ParticleGravity,
                &mut value.gravity_modifier,
                0.05,
                -100.0..=100.0,
                mixed(Gravity),
                "",
            ),
        );
        record(
            Drag,
            number(
                ui,
                Text::ParticleDrag,
                &mut value.drag,
                0.05,
                0.0..=100.0,
                mixed(Drag),
                "",
            ),
        );
        let mut forced = false;
        ui_kit::vector_row(ui, Text::ParticleForce.plain(), |ui, axis, _| {
            let label = [
                Text::ComponentAxisX,
                Text::ComponentAxisY,
                Text::ComponentAxisZ,
            ][axis];
            let axis_color = crate::editor_theme::colors(ui).axis[axis];
            let caption = ui.label(egui::RichText::new(label.plain()).color(axis_color));
            let (response, committed) = number_cell(
                ui,
                label,
                &mut value.force[axis],
                0.05,
                -1000.0..=1000.0,
                mixed(Force),
                "",
            );
            response.labelled_by(caption.id);
            forced |= committed;
        });
        record(Force, forced);
        let blown = ui_kit::with_row_tip(ui, Some(Text::WindAmountHint.plain()), |ui| {
            let range = rot_scene::wind_zone::AMOUNT;
            let value = &mut value.wind;
            number(ui, Text::WindAmount, value, 0.05, range, mixed(Wind), "")
        });
        record(Wind, blown);
        record(
            Space,
            choice(
                ui,
                Text::ParticleSimulationSpace,
                &mut value.simulation_space,
                mixed(Space),
                &[
                    (SimulationSpace::Local, Text::ParticleLocal),
                    (SimulationSpace::World, Text::ParticleWorld),
                ],
            ),
        );
        for (property, label, hint, values, unit) in [
            (
                StartRotation,
                Text::ParticleStartRotation,
                Text::ParticleStartRotationHint,
                &mut value.start_rotation,
                "°",
            ),
            (
                Spin,
                Text::ParticleSpin,
                Text::ParticleSpinHint,
                &mut value.spin,
                "°/s",
            ),
        ] {
            record(
                property,
                hinted(ui, hint, |ui| {
                    shared_value(ui, label, mixed(property), |ui| {
                        pair(ui, label, values, true, -MAX_DEGREES..=MAX_DEGREES, unit)
                    })
                }),
            );
        }
        record(
            SpinDirection,
            hinted(ui, Text::ParticleSpinDirectionHint, |ui| {
                checkbox(
                    ui,
                    Text::ParticleSpinDirection,
                    &mut value.random_spin_direction,
                    mixed(SpinDirection),
                )
            }),
        );
    });
    ui_kit::section(ui, Text::ParticleEmission.plain(), false, |ui| {
        record(
            Rate,
            number(
                ui,
                Text::ParticleRate,
                &mut value.emission_rate,
                0.25,
                0.0..=LIMIT,
                mixed(Rate),
                " /s",
            ),
        );
        record(
            Bursts,
            shared_value(ui, Text::ParticleBursts, mixed(Bursts), |ui| {
                bursts(ui, &mut value.bursts, value.duration)
            }),
        );
    });
    ui_kit::section(ui, Text::ParticleShape.plain(), false, |ui| {
        record(Shape, shape(ui, &mut value.shape, mixed(Shape)));
    });
    ui_kit::section(ui, Text::ParticleColorLifetime.plain(), false, |ui| {
        record(
            ColorLifetime,
            shared_value(
                ui,
                Text::ParticleColorLifetime,
                mixed(ColorLifetime),
                |ui| color_keys(ui, &mut value.color_over_lifetime),
            ),
        );
    });
    ui_kit::section(ui, Text::ParticleSizeLifetime.plain(), false, |ui| {
        size_over_lifetime(ui, value, &mixed, &mut record);
    });
    ui_kit::section(ui, Text::ParticleRenderer.plain(), false, |ui| {
        parts = render_as(ui, value, parts_mixed, mesh_rows);
        // A mesh takes its look from its material.
        let meshes = value.mesh.is_some() && parts_mixed & Part::MeshOn.bit() == 0;
        if !meshes {
            record(
                Texture,
                super::component_game_ui::texture_field(
                    ui,
                    &mut value.texture,
                    assets,
                    mixed(Texture),
                ),
            );
        }
        record(
            Blend,
            choice(
                ui,
                Text::ParticleBlend,
                &mut value.blend,
                mixed(Blend),
                &[
                    (ParticleBlend::Alpha, Text::ParticleAlpha),
                    (ParticleBlend::Additive, Text::ParticleAdditive),
                ],
            ),
        );
        if !meshes {
            sheet(ui, value, &mixed, &mut record);
        }
        trail(ui, value, &mixed, &mut record);
        let on_gpu = value.simulate_on_gpu && !mixed(OnGpu);
        unused_on_gpu(
            ui,
            on_gpu && (value.trail.is_some() || value.mesh.is_some()),
        );
    });
    ui_kit::section(ui, Text::ParticleCollision.plain(), false, |ui| {
        let mut on = value.collision.is_some();
        if checkbox(
            ui,
            Text::ParticleCollisionEnabled,
            &mut on,
            mixed(Collision),
        ) {
            value.collision = on.then(ParticleCollision::default);
            record(Collision, true);
        }
        if let Some(collision) = &mut value.collision {
            for (label, field) in [
                (Text::ParticleBounce, &mut collision.bounce),
                (Text::ParticleLifetimeLoss, &mut collision.lifetime_loss),
                (Text::ParticleRadiusScale, &mut collision.radius_scale),
            ] {
                record(
                    Collision,
                    number(ui, label, field, 0.01, 0.0..=1.0, mixed(Collision), ""),
                );
            }
            ui.label(egui::RichText::new(Text::ParticleCollisionHint.plain()).weak());
            unused_on_gpu(ui, value.simulate_on_gpu && !mixed(OnGpu));
        }
    });
    if let Some(owner) = owner {
        ui_kit::section(ui, Text::ParticleNoise.plain(), false, |ui| {
            noise(ui, value, 0);
        });
        ui_kit::section(ui, Text::ParticleSubEmitters.plain(), false, |ui| {
            sub_emitters(ui, &mut value.sub_emitters, owner);
            unused_on_gpu(ui, value.simulate_on_gpu && !value.sub_emitters.is_empty());
        });
    }
    (edits, parts)
}

/// Simulate on GPU, and while it is on what that changes: the settings it
/// never uses, and by name those this system has set.
fn simulate_on_gpu(ui: &mut egui::Ui, value: &mut ParticleSystem, mixed: bool) -> bool {
    let changed = hinted(ui, Text::ParticleGpuHint, |ui| {
        checkbox(ui, Text::ParticleGpu, &mut value.simulate_on_gpu, mixed)
    });
    if value.simulate_on_gpu && !mixed {
        let left_out = value.left_out_on_gpu();
        if left_out.is_empty() {
            ui.label(egui::RichText::new(Text::ParticleGpuTakes.plain()).weak());
        } else {
            let text = Text::ParticleGpuLeftOut
                .plain()
                .replace("{settings}", &left_out.join(", "));
            ui.horizontal_top(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, "⚠");
                ui.colored_label(ui.visuals().warn_fg_color, text);
            });
        }
        if value.start_lifetime[0] != value.start_lifetime[1] {
            ui.label(egui::RichText::new(Text::ParticleGpuCount.plain()).weak());
        }
    }
    changed
}

/// Under a setting that is on but not used while Simulate on GPU is.
fn unused_on_gpu(ui: &mut egui::Ui, on_gpu: bool) {
    if on_gpu {
        ui.colored_label(ui.visuals().warn_fg_color, Text::ParticleGpuUnused.plain());
    }
}

/// Render As and, for meshes, what they draw. `mixed` holds the [`Part`]s
/// that differ across systems; returns those changed.
fn render_as(
    ui: &mut egui::Ui,
    value: &mut ParticleSystem,
    mixed: u32,
    mesh_rows: Option<MeshRows<'_>>,
) -> u32 {
    let differs = |part: Part| mixed & part.bit() != 0;
    let mut changed = 0;
    let mut on = value.mesh.is_some();
    if hinted(ui, Text::ParticleRenderAsHint, |ui| {
        choice(
            ui,
            Text::ParticleRenderAs,
            &mut on,
            differs(Part::MeshOn),
            &[(false, Text::ParticleBillboard), (true, Text::ParticleMesh)],
        )
    }) {
        value.mesh = on.then(|| value.mesh.take().unwrap_or_default());
        changed |= Part::MeshOn.bit();
    }
    if differs(Part::MeshOn) && changed == 0 {
        return 0;
    }
    let Some(mesh) = &mut value.mesh else {
        return changed;
    };
    match mesh_rows {
        Some(rows) => rows(ui, &mut mesh.geometry, &mut mesh.material),
        None => {
            ui.label(egui::RichText::new(Text::ParticleMeshOneAtATime.plain()).weak());
        }
    }
    for (part, label, hint, field) in [
        (
            Part::MeshShadows,
            Text::CastShadows,
            Text::ParticleMeshShadowsHint,
            &mut mesh.cast_shadows,
        ),
        (
            Part::MeshTumble,
            Text::ParticleTumble,
            Text::ParticleTumbleHint,
            &mut mesh.tumble,
        ),
    ] {
        if hinted(ui, hint, |ui| checkbox(ui, label, field, differs(part))) {
            changed |= part.bit();
        }
    }
    if value.max_particles as usize > ParticleMesh::MAX_LIVE {
        ui.label(egui::RichText::new(Text::ParticleMeshCap.plain()).weak());
    }
    changed
}

/// The Noise switch and, while on, its strength, frequency and scroll speed.
/// `mixed` holds the [`Part`]s that differ across systems; returns those
/// changed.
fn noise(ui: &mut egui::Ui, value: &mut ParticleSystem, mixed: u32) -> u32 {
    let mut changed = 0;
    let mut on = value.noise.is_some();
    if hinted(ui, Text::ParticleNoiseHint, |ui| {
        checkbox(
            ui,
            Text::ParticleNoiseEnabled,
            &mut on,
            mixed & Part::NoiseOn.bit() != 0,
        )
    }) {
        value.noise = on.then(ParticleNoise::default);
        changed |= Part::NoiseOn.bit();
    }
    let Some(noise) = &mut value.noise else {
        return changed;
    };
    for (part, label, hint, field, limits, suffix) in [
        (
            Part::Strength,
            Text::ParticleNoiseStrength,
            Text::ParticleNoiseStrengthHint,
            &mut noise.strength,
            ParticleNoise::STRENGTH,
            " /s",
        ),
        (
            Part::Frequency,
            Text::ParticleNoiseFrequency,
            Text::ParticleNoiseFrequencyHint,
            &mut noise.frequency,
            ParticleNoise::FREQUENCY,
            "",
        ),
        (
            Part::Scroll,
            Text::ParticleNoiseScroll,
            Text::ParticleNoiseScrollHint,
            &mut noise.scroll_speed,
            ParticleNoise::SCROLL_SPEED,
            " /s",
        ),
    ] {
        let mixed = mixed & part.bit() != 0;
        if hinted(ui, hint, |ui| {
            number(ui, label, field, 0.01, limits, mixed, suffix)
        }) {
            changed |= part.bit();
        }
    }
    changed
}

/// Each Sub Emitter's Trigger and Count across systems with as many; the
/// target object stays per system.
fn shared_sub_emitters(ui: &mut egui::Ui, values: &mut [SubEmitter], mixed: u32) -> u32 {
    let mut changed = 0;
    for (index, sub) in values.iter_mut().enumerate() {
        ui.push_id(("shared-sub-emitter", index), |ui| {
            if hinted(ui, Text::ParticleSubTriggerHint, |ui| {
                choice(
                    ui,
                    Text::ParticleSubTrigger,
                    &mut sub.trigger,
                    mixed & Part::Trigger(index).bit() != 0,
                    &[
                        (SubEmitterTrigger::Death, Text::ParticleSubDeath),
                        (SubEmitterTrigger::Collision, Text::ParticleCollision),
                    ],
                )
            }) {
                changed |= Part::Trigger(index).bit();
            }
            let mut count = sub.count as i32;
            if hinted(ui, Text::ParticleCountHint, |ui| {
                number(
                    ui,
                    Text::ParticleCount,
                    &mut count,
                    1.0,
                    1..=LIMIT as i32,
                    mixed & Part::Count(index).bit() != 0,
                    "",
                )
            }) {
                sub.count = count as u32;
                changed |= Part::Count(index).bit();
            }
        });
    }
    if values.is_empty() {
        ui.label(egui::RichText::new(Text::ParticleSubNone.plain()).weak());
    }
    changed
}

/// One row group per sub emitter: Trigger, Target and Count, then Add.
fn sub_emitters(ui: &mut egui::Ui, values: &mut Vec<SubEmitter>, owner: Owner<'_>) {
    use rot_scene::component_scene::Component;
    // Objects other than this one that hold a Particle System.
    let choices: Vec<&ObjectNode> = owner
        .objects
        .iter()
        .filter(|object| {
            object.id != owner.object
                && object
                    .components
                    .iter()
                    .any(|component| matches!(component.kind, Component::ParticleSystem(_)))
        })
        .collect();
    let mut remove = None;
    for (index, sub) in values.iter_mut().enumerate() {
        ui.push_id(("sub-emitter", index), |ui| {
            choice(
                ui,
                Text::ParticleSubTrigger,
                &mut sub.trigger,
                false,
                &[
                    (SubEmitterTrigger::Death, Text::ParticleSubDeath),
                    (SubEmitterTrigger::Collision, Text::ParticleCollision),
                ],
            );
            target_field(
                ui,
                &format!("sub-emitter-target-{}-{index}", owner.component),
                &mut sub.target,
                &choices,
            );
            let mut count = sub.count as i32;
            if number(
                ui,
                Text::ParticleCount,
                &mut count,
                1.0,
                1..=LIMIT as i32,
                false,
                "",
            ) {
                sub.count = count as u32;
            }
            if ui_kit::button(ui, Text::ParticleRemoveSubEmitter.plain()).clicked() {
                remove = Some(index);
            }
        });
    }
    if let Some(index) = remove {
        values.remove(index);
        component_field::note(ui, Text::ParticleSubEmitters);
    }
    if values
        .iter()
        .any(|sub| sub.trigger == SubEmitterTrigger::Collision)
    {
        ui.label(egui::RichText::new(Text::ParticleSubCollisionHint.plain()).weak());
    }
    match choices.first() {
        None => {
            ui.label(egui::RichText::new(Text::ParticleSubNoTargets.plain()).weak());
        }
        Some(first) if values.len() < SubEmitter::MAX => {
            if ui_kit::button(ui, Text::ParticleAddSubEmitter.plain()).clicked() {
                values.push(SubEmitter {
                    trigger: SubEmitterTrigger::Death,
                    target: first.id.clone(),
                    count: 30,
                });
                component_field::note(ui, Text::ParticleSubEmitters);
            }
        }
        Some(_) => {}
    }
}

/// Picks the object whose Particle System a sub emitter fires.
fn target_field(ui: &mut egui::Ui, salt: &str, value: &mut String, choices: &[&ObjectNode]) {
    let label = Text::ParticleSubTarget;
    let name = |id: &str| {
        choices
            .iter()
            .find(|object| object.id == id)
            .map_or_else(|| id.to_owned(), |object| object.name.clone())
    };
    ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
        let focus = ComboFocus::capture(ui, salt);
        let mut picked = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(name(value))
            .show_ui(ui, |ui| {
                for object in choices {
                    let selected = *value == object.id;
                    if ui.selectable_label(selected, &object.name).clicked() {
                        if !selected {
                            component_field::note(ui, label);
                            value.clone_from(&object.id);
                        }
                        picked = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(row)
            .on_hover_text(Text::ParticleSubTargetHint.plain());
        focus.restore(ui, &response, picked);
    });
}

/// Start and end sizes, the Size Curve switch and, while it is on, the
/// curve, which replaces the start and end sizes.
fn size_over_lifetime(
    ui: &mut egui::Ui,
    value: &mut ParticleSystem,
    mixed: &impl Fn(Property) -> bool,
    record: &mut impl FnMut(Property, bool),
) {
    use super::script_curve_field::{curve_field_within, CurveLimits};
    let curving = value.size_curve.is_some() && !mixed(Property::SizeCurve);
    let pair_row = ui.add_enabled_ui(!curving, |ui| {
        shared_value(
            ui,
            Text::ParticleSizeLifetime,
            mixed(Property::SizeLifetime),
            |ui| {
                pair(
                    ui,
                    Text::ComponentSize,
                    &mut value.size_over_lifetime,
                    false,
                    0.0..=LIMIT,
                    "",
                )
            },
        )
    });
    pair_row
        .response
        .on_disabled_hover_text(Text::ParticleSizeCurveOverrides.plain());
    record(Property::SizeLifetime, pair_row.inner);
    let mut on = value.size_curve.is_some();
    if hinted(ui, Text::ParticleSizeCurveHint, |ui| {
        checkbox(
            ui,
            Text::ParticleSizeCurve,
            &mut on,
            mixed(Property::SizeCurve),
        )
    }) {
        // A new curve starts as the start and end sizes, so the effect
        // looks the same until the curve is shaped.
        let [start, end] = value.size_over_lifetime.map(f64::from);
        value.size_curve = on.then(|| rot_scene::Curve {
            keys: vec![
                rot_scene::CurveKey::new(0.0, start, rot_scene::CurveEase::Linear),
                rot_scene::CurveKey::new(1.0, end, rot_scene::CurveEase::Linear),
            ],
        });
        record(Property::SizeCurve, true);
    }
    if mixed(Property::SizeCurve) {
        return;
    }
    let Some(curve) = &mut value.size_curve else {
        return;
    };
    ui.label(egui::RichText::new(Text::ParticleSizeCurveOverrides.plain()).weak());
    let before = curve.clone();
    curve_field_within(
        ui,
        Text::ParticleSizeMultiplier.plain(),
        curve,
        CurveLimits {
            time: (0.0, 1.0),
            value: (0.0, f64::from(LIMIT)),
        },
        Text::ParticleSizeMultiplierTip,
    );
    if *curve != before {
        component_field::note(ui, Text::ParticleSizeCurve);
        record(Property::SizeCurve, true);
    }
}

/// Shows `hint` when the pointer rests anywhere on the rows `add` draws.
/// `add` with `hint` as the tip of its row label and of the whole row.
fn hinted<R>(ui: &mut egui::Ui, hint: Text, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let shown = ui.scope(|ui| ui_kit::with_row_tip(ui, Some(hint.plain()), add));
    shown.response.on_hover_text(hint.plain());
    shown.inner
}

/// Sheet Columns, Sheet Rows, Sheet Mode and, while looping, Frame Rate.
fn sheet(
    ui: &mut egui::Ui,
    value: &mut ParticleSystem,
    mixed: &impl Fn(Property) -> bool,
    record: &mut impl FnMut(Property, bool),
) {
    use Property::*;
    for (property, label, hint) in [
        (
            SheetColumns,
            Text::ParticleSheetColumns,
            Text::ParticleSheetColumnsHint,
        ),
        (
            SheetRows,
            Text::ParticleSheetRows,
            Text::ParticleSheetRowsHint,
        ),
    ] {
        let (cells, other) = match property {
            SheetColumns => (&mut value.sheet_columns, value.sheet_rows),
            _ => (&mut value.sheet_rows, value.sheet_columns),
        };
        // Columns times rows stays within the cells a sheet can hold.
        let most = (MAX_SHEET_CELLS / other.max(1)).max(1) as i32;
        let mut count = (*cells).clamp(1, most as u32) as i32;
        let changed = hinted(ui, hint, |ui| {
            number(ui, label, &mut count, 0.05, 1..=most, mixed(property), "")
        });
        if changed {
            *cells = count as u32;
        }
        record(property, changed);
    }
    let sheet = value.sheet_columns * value.sheet_rows > 1;
    if sheet || mixed(SheetColumns) || mixed(SheetRows) || mixed(Frames) {
        record(
            Frames,
            hinted(ui, Text::ParticleSheetModeHint, |ui| {
                choice(
                    ui,
                    Text::ParticleSheetMode,
                    &mut value.sheet_mode,
                    mixed(Frames),
                    &[
                        (SheetMode::Lifetime, Text::ParticleSheetLifetime),
                        (SheetMode::Loop, Text::ParticleSheetLoop),
                        (SheetMode::Random, Text::ParticleSheetRandom),
                    ],
                )
            }),
        );
    }
    if (sheet && value.sheet_mode == SheetMode::Loop) || mixed(Frames) || mixed(FrameRate) {
        record(
            FrameRate,
            hinted(ui, Text::ParticleSheetFrameRateHint, |ui| {
                number(
                    ui,
                    Text::ParticleSheetFrameRate,
                    &mut value.sheet_frame_rate,
                    0.1,
                    SHEET_FRAME_RATE,
                    mixed(FrameRate),
                    " /s",
                )
            }),
        );
    }
}

/// The Trails switch and, while on, the trail's time, width and fade.
fn trail(
    ui: &mut egui::Ui,
    value: &mut ParticleSystem,
    mixed: &impl Fn(Property) -> bool,
    record: &mut impl FnMut(Property, bool),
) {
    let mut on = value.trail.is_some();
    if hinted(ui, Text::ParticleTrailsHint, |ui| {
        checkbox(ui, Text::ParticleTrails, &mut on, mixed(Property::Trail))
    }) {
        value.trail = on.then(ParticleTrail::default);
        record(Property::Trail, true);
    }
    let Some(trail) = &mut value.trail else {
        return;
    };
    let mixed = mixed(Property::Trail);
    for (label, hint, field, limits, suffix) in [
        (
            Text::ParticleTrailTime,
            Text::ParticleTrailTimeHint,
            &mut trail.time,
            ParticleTrail::TIME,
            " s",
        ),
        (
            Text::ParticleTrailWidth,
            Text::ParticleTrailWidthHint,
            &mut trail.width,
            ParticleTrail::WIDTH,
            "",
        ),
    ] {
        record(
            Property::Trail,
            hinted(ui, hint, |ui| {
                number(ui, label, field, 0.01, limits, mixed, suffix)
            }),
        );
    }
    record(
        Property::Trail,
        hinted(ui, Text::ParticleTrailFadeHint, |ui| {
            checkbox(ui, Text::ParticleTrailFade, &mut trail.fade, mixed)
        }),
    );
    if value.max_particles > ParticleTrail::MAX_TRAILS {
        ui.label(egui::RichText::new(Text::ParticleTrailCap.plain()).weak());
    }
}

fn checkbox(ui: &mut egui::Ui, label: Text, value: &mut bool, mixed: bool) -> bool {
    let changed = ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
        let response = ui
            .add(egui::Checkbox::without_text(value).indeterminate(mixed))
            .labelled_by(row);
        #[cfg(test)]
        component_field::remember_test_field(ui, label, response.id);
        response.changed()
    });
    if changed {
        component_field::note(ui, label);
    }
    changed
}

pub(in crate::scene_editor) fn number<N: component_field::FieldNumber>(
    ui: &mut egui::Ui,
    label: Text,
    value: &mut N,
    speed: f64,
    range: RangeInclusive<N>,
    mixed: bool,
    suffix: &str,
) -> bool {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
        let (response, changed) = number_cell(ui, label, value, speed, range, mixed, suffix);
        response.labelled_by(row);
        changed
    })
}

fn number_cell<N: component_field::FieldNumber>(
    ui: &mut egui::Ui,
    label: Text,
    value: &mut N,
    speed: f64,
    range: RangeInclusive<N>,
    mixed: bool,
    suffix: &str,
) -> (egui::Response, bool) {
    if mixed {
        let mut text = String::new();
        let response = component_field::text(ui, &mut text, |edit| {
            edit.hint_text(Text::ComponentMixed.plain())
        });
        let next = ui_kit::eval_number(&text, None)
            .map(N::from_f64)
            .filter(|v| range.contains(v));
        if let Some(next) = next {
            *value = next;
            component_field::note(ui, label);
        }
        return (response, next.is_some());
    }
    let before = *value;
    let response = component_field::number_with_suffix(ui, value, label, speed, range, suffix);
    (response, before != *value)
}

pub(in crate::scene_editor) fn choice<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    label: Text,
    value: &mut T,
    mixed: bool,
    choices: &[(T, Text)],
) -> bool {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
        let caption = if mixed {
            Text::ComponentMixed
        } else {
            choices
                .iter()
                .find(|(candidate, _)| candidate == value)
                .expect("known particle choice")
                .1
        };
        let focus = ComboFocus::capture(ui, label.plain());
        let mut changed = false;
        let response = egui::ComboBox::from_id_salt(label.plain())
            .width(ui.available_width())
            .selected_text(caption.plain())
            .show_ui(ui, |ui| {
                for &(candidate, name) in choices {
                    if ui
                        .selectable_label(!mixed && *value == candidate, name.plain())
                        .clicked()
                    {
                        changed = mixed || *value != candidate;
                        *value = candidate;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(row);
        focus.restore(ui, &response, changed);
        if changed {
            component_field::note(ui, label);
        }
        changed
    })
}

fn shared_value(
    ui: &mut egui::Ui,
    label: Text,
    mixed: bool,
    fields: impl FnOnce(&mut egui::Ui) -> bool,
) -> bool {
    if mixed {
        let changed = ui_kit::property_row(ui, label.plain(), |ui| {
            ui_kit::button(ui, Text::ParticleUseFirst.plain())
                .on_hover_text(Text::ComponentMixed.plain())
                .clicked()
        });
        if changed {
            component_field::note(ui, label);
        }
        changed
    } else {
        fields(ui)
    }
}

fn pair(
    ui: &mut egui::Ui,
    label: Text,
    values: &mut [f32; 2],
    ordered: bool,
    limits: RangeInclusive<f32>,
    units: &str,
) -> bool {
    let (floor, ceiling) = limits.into_inner();
    let before = *values;
    ui.push_id(label.plain(), |ui| {
        ui_kit::property_row(ui, label.plain(), |ui| {
            let [first, last] = values;
            let labels = if ordered {
                [Text::ParticleMin, Text::ParticleMax]
            } else {
                [Text::ParticleStart, Text::ParticleEnd]
            };
            ui.horizontal_wrapped(|ui| {
                let field = |ui: &mut egui::Ui, label: Text, value: &mut f32, limits| {
                    ui.horizontal(|ui| {
                        let caption = ui.label(label.plain());
                        number_cell(ui, label, value, 0.05, limits, false, units)
                            .0
                            .labelled_by(caption.id);
                    });
                };
                field(
                    ui,
                    labels[0],
                    first,
                    floor..=if ordered { *last } else { ceiling },
                );
                field(
                    ui,
                    labels[1],
                    last,
                    (if ordered { *first } else { floor })..=ceiling,
                );
            });
        });
    });
    before != *values
}

pub(super) fn color(ui: &mut egui::Ui, label: Text, value: &mut [f32; 4]) -> bool {
    let changed = ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
        ui.color_edit_button_rgba_unmultiplied(value)
            .labelled_by(row)
            .changed()
    });
    if changed {
        component_field::note(ui, label);
    }
    changed
}

fn bursts(ui: &mut egui::Ui, values: &mut Vec<Burst>, duration: f32) -> bool {
    let mut changed = false;
    let mut remove = None;
    for (index, burst) in values.iter_mut().enumerate() {
        ui.push_id(("burst", index), |ui| {
            changed |= number(
                ui,
                Text::ParticleTime,
                &mut burst.time,
                0.05,
                0.0..=duration,
                false,
                " s",
            );
            let mut count = burst.count as i32;
            changed |= number(
                ui,
                Text::ParticleCount,
                &mut count,
                1.0,
                1..=LIMIT as i32,
                false,
                "",
            );
            burst.count = count as u32;
            if ui_kit::button(ui, Text::ParticleRemoveBurst.plain()).clicked() {
                remove = Some(index);
            }
        });
    }
    if let Some(index) = remove {
        values.remove(index);
        component_field::note(ui, Text::ParticleBursts);
        changed = true;
    }
    if ui_kit::button(ui, Text::ParticleAddBurst.plain()).clicked() {
        values.push(Burst {
            time: 0.0,
            count: 1,
        });
        component_field::note(ui, Text::ParticleBursts);
        changed = true;
    }
    changed
}

fn shape(ui: &mut egui::Ui, shape: &mut ParticleShape, mixed: bool) -> bool {
    use ParticleShape::{Box, Cone, Sphere};
    let mut kind = match shape {
        Cone { .. } => 0,
        Sphere { .. } => 1,
        Box { .. } => 2,
    };
    let mut changed = choice(
        ui,
        Text::ParticleShape,
        &mut kind,
        mixed,
        &[
            (0, Text::ParticleCone),
            (1, Text::ParticleSphere),
            (2, Text::ParticleBox),
        ],
    );
    if changed {
        *shape = match kind {
            0 => ParticleShape::default(),
            1 => Sphere { radius: 1.0 },
            _ => Box { size: [1.0; 3] },
        };
    } else if mixed {
        return false;
    }
    match shape {
        Cone {
            angle_degrees,
            radius,
        } => {
            changed |= number(
                ui,
                Text::ParticleAngle,
                angle_degrees,
                1.0,
                0.0..=90.0,
                false,
                "°",
            );
            changed |= number(
                ui,
                Text::ComponentRadius,
                radius,
                0.05,
                0.0..=LIMIT,
                false,
                "",
            );
        }
        Sphere { radius } => {
            changed |= number(
                ui,
                Text::ComponentRadius,
                radius,
                0.05,
                0.0..=LIMIT,
                false,
                "",
            )
        }
        Box { size } => {
            ui_kit::vector_row(ui, Text::ComponentSize.plain(), |ui, axis, _| {
                let label = [
                    Text::ComponentAxisX,
                    Text::ComponentAxisY,
                    Text::ComponentAxisZ,
                ][axis];
                let axis_color = crate::editor_theme::colors(ui).axis[axis];
                let caption = ui.label(egui::RichText::new(label.plain()).color(axis_color));
                let (response, committed) =
                    number_cell(ui, label, &mut size[axis], 0.05, 0.0..=LIMIT, false, "");
                response.labelled_by(caption.id);
                changed |= committed;
            });
        }
    }
    changed
}

fn color_keys(ui: &mut egui::Ui, keys: &mut Vec<ColorKey>) -> bool {
    let mut changed = false;
    let mut remove = None;
    let can_remove = keys.len() > 2;
    for index in 0..keys.len() {
        let min = index
            .checked_sub(1)
            .map_or(0.0, |previous| keys[previous].time.next_up());
        let max = keys
            .get(index + 1)
            .map_or(1.0, |next| next.time.next_down());
        ui.push_id(("color-key", index), |ui| {
            changed |= number(
                ui,
                Text::ParticleTime,
                &mut keys[index].time,
                0.01,
                min..=max,
                false,
                "",
            );
            changed |= color(ui, Text::ParticleColorKey, &mut keys[index].color);
            if can_remove && ui_kit::button(ui, Text::ParticleRemoveKey.plain()).clicked() {
                remove = Some(index);
            }
        });
    }
    if let Some(index) = remove {
        keys.remove(index);
        component_field::note(ui, Text::ParticleColorLifetime);
        changed = true;
    }
    if keys.len() < 4 && ui_kit::button(ui, Text::ParticleAddKey.plain()).clicked() {
        let mut candidates = Vec::with_capacity(keys.len() + 1);
        candidates.push(ColorKey {
            time: 0.0,
            color: keys[0].color,
        });
        candidates.extend(keys.iter().copied());
        candidates.push(ColorKey {
            time: 1.0,
            color: keys.last().expect("two color keys").color,
        });
        let (index, interval) = candidates
            .windows(2)
            .enumerate()
            .max_by(|(_, a), (_, b)| (a[1].time - a[0].time).total_cmp(&(b[1].time - b[0].time)))
            .expect("two color keys");
        keys.insert(
            index,
            ColorKey {
                time: f32::midpoint(interval[0].time, interval[1].time),
                color: std::array::from_fn(|channel| {
                    f32::midpoint(interval[0].color[channel], interval[1].color[channel])
                }),
            },
        );
        component_field::note(ui, Text::ParticleColorLifetime);
        changed = true;
    }
    changed
}

#[derive(Default)]
pub(super) struct ScenePreview {
    current: Option<Preview>,
    /// The scene's colliders, built while a previewed system collides.
    colliders: Option<Colliders>,
    /// How many times colliders were built, and how long the last build took.
    builds: (usize, std::time::Duration),
    #[cfg(test)]
    last: Option<std::sync::Arc<rot_scene::particles::ParticleFrame>>,
}

/// Colliders built for a scene revision. An edit that leaves every
/// collider and transform as it was keeps them.
struct Colliders {
    key: (u64, u64),
    signature: u64,
    built: Option<rot_behavior::PreviewColliders>,
}

/// A hash of everything colliders are built from: each object's place in
/// the hierarchy, transform and enabled state, and its components other
/// than Particle Systems and Scripts, with the asset revision for meshes.
fn collider_signature(scene: &rot_scene::component_scene::ComponentScene, assets: u64) -> u64 {
    use rot_scene::component_scene::Component;
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    assets.hash(&mut hasher);
    for object in &scene.objects {
        (&object.id, object.enabled, &object.parent, object.layer).hash(&mut hasher);
        for value in [
            object.transform.translation,
            object.transform.rotation,
            object.transform.scale,
        ] {
            value.map(f32::to_bits).hash(&mut hasher);
        }
        for component in &object.components {
            if matches!(
                component.kind,
                Component::ParticleSystem(_) | Component::Script { .. }
            ) {
                continue;
            }
            serde_json::to_vec(component)
                .unwrap_or_default()
                .hash(&mut hasher);
        }
    }
    hasher.finish()
}

impl Colliders {
    /// The colliders for `scene` at `key`, built again only when what they
    /// are built from changed. A scene that cannot be built collides with
    /// nothing. Returns how long a build took.
    fn refresh(
        slot: &mut Option<Self>,
        scene: &rot_scene::component_scene::ComponentScene,
        key: (u64, u64),
        meshes: &rot_app::MeshMap,
    ) -> Option<std::time::Duration> {
        if slot.as_ref().is_some_and(|colliders| colliders.key == key) {
            return None;
        }
        let signature = collider_signature(scene, key.1);
        if let Some(colliders) = slot.as_mut().filter(|c| c.signature == signature) {
            colliders.key = key;
            return None;
        }
        let started = std::time::Instant::now();
        *slot = Some(Self {
            key,
            signature,
            built: rot_behavior::PreviewColliders::build(
                scene,
                &std::sync::Arc::new(meshes.clone()),
            )
            .ok(),
        });
        Some(started.elapsed())
    }
}

struct Preview {
    owner: String,
    runtime: rot_behavior::ParticlePreview,
    last: std::time::Instant,
    accumulator: f64,
    /// Seconds previewed: the clock its wind blows by.
    clock: f64,
    playing: bool,
}

impl ScenePreview {
    pub(super) fn clear(&mut self) {
        self.current = None;
    }

    /// How many times colliders were built, and the last build's time.
    #[cfg(test)]
    pub(super) fn collider_builds(&self) -> (usize, std::time::Duration) {
        self.builds
    }

    /// The previewed mesh particles, after the last frame.
    #[cfg(test)]
    pub(super) fn meshes(&self) -> Vec<rot_scene::particles::DrawMeshParticle> {
        self.last
            .iter()
            .flat_map(|frame| frame.meshes.iter().copied())
            .collect()
    }

    /// The previewed particles' positions, after the last frame.
    #[cfg(test)]
    pub(super) fn positions(&self) -> Vec<[f32; 3]> {
        self.last
            .iter()
            .flat_map(|frame| frame.particles.iter().map(|particle| particle.position))
            .collect()
    }

    /// Previews the selected object's systems and the systems their sub
    /// emitters target. `worlds` holds every object's world pose and
    /// `active` says whether an object is enabled with its parents.
    /// Colliding systems hit the scene's solid colliders, built from
    /// `scene` and `meshes` and kept until `key` (the session and asset
    /// revisions) changes what they are built from.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        ui: &mut egui::Ui,
        surface: &mut rot_render::ViewportSurface,
        scene: &rot_scene::component_scene::ComponentScene,
        key: (u64, u64),
        meshes: &rot_app::MeshMap,
        selected: Option<usize>,
        worlds: &[glam::DMat4],
        active: impl Fn(usize) -> bool,
        gravity: Option<[f32; 3]>,
        blocked: bool,
    ) -> Option<std::sync::Arc<rot_scene::particles::ParticleFrame>> {
        use crate::ui_kit::tokens::{CONTROL_HEIGHT, SPACE_S};
        use std::time::{Duration, Instant};

        let Some(index) = selected.filter(|&index| index < scene.objects.len()) else {
            self.clear();
            return None;
        };
        let owner = &scene.objects[index];
        let now = Instant::now();
        if self.current.as_ref().is_none_or(|current| {
            current.owner != owner.id || !current.runtime.matches_object(scene, index, &active)
        }) {
            self.current =
                rot_behavior::ParticlePreview::for_object(scene, index, &active).map(|runtime| {
                    Preview {
                        owner: owner.id.clone(),
                        runtime,
                        last: now,
                        accumulator: 0.0,
                        clock: 0.0,
                        playing: true,
                    }
                });
        }
        if self
            .current
            .as_ref()
            .is_some_and(|current| current.runtime.collides())
        {
            if let Some(took) = Colliders::refresh(&mut self.colliders, scene, key, meshes) {
                self.builds = (self.builds.0 + 1, took);
            }
        }
        let colliders = self
            .colliders
            .as_ref()
            .and_then(|colliders| colliders.built.as_ref());
        let current = self.current.as_mut()?;
        let colliders = colliders.filter(|_| current.runtime.collides());
        let mut poses = Vec::with_capacity(current.runtime.objects().len());
        for &object in current.runtime.objects() {
            poses.push(*worlds.get(object)?);
        }
        use rot_scene::wind_zone::{WindField, WindZones};
        let zones = (current.runtime.feels_wind())
            .then(|| WindZones::of(scene).placed(scene, &active, worlds));
        let air = |clock: f64| {
            let wind = scene.wind.unwrap_or_default();
            (zones.as_ref()).map(|zones| WindField::over(wind, zones, clock as f32))
        };
        let rect = surface.rect;
        if !rect.is_positive() {
            return None;
        }
        let active = current.runtime.active();
        let shown = egui::Area::new(ui.scope_id().with("particle-preview-controls"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.left_bottom() + egui::vec2(SPACE_S, -CONTROL_HEIGHT - 2.0 * SPACE_S))
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                let panel = egui::Frame::popup(ui.style());
                panel.show(ui, |ui| {
                    ui.add_enabled_ui(!blocked, |ui| {
                        ui.horizontal(|ui| {
                            let label = if current.playing && active {
                                Text::ParticlePreviewPause
                            } else {
                                Text::ParticlePreviewPlay
                            };
                            if ui_kit::button(ui, label.plain()).clicked() {
                                if !active {
                                    current.runtime.restart();
                                    current.playing = true;
                                } else {
                                    current.playing = !current.playing;
                                }
                                current.last = now;
                                current.accumulator = 0.0;
                            }
                            if ui_kit::button(ui, Text::ParticlePreviewRestart.plain()).clicked() {
                                current.runtime.restart();
                                current.clock = 0.0;
                                current.playing = true;
                                current.last = now;
                                current.accumulator = 0.0;
                            }
                        });
                    });
                });
            });
        surface.input_owned |= ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|pointer| shown.response.rect.contains(pointer));
        const STEP: f64 = 1.0 / 60.0;
        let mut frame = current
            .runtime
            .advance_objects(&poses, gravity, 0.0, colliders, None);
        if current.playing && current.runtime.active() {
            current.accumulator += now
                .duration_since(current.last)
                .as_secs_f64()
                .min(4.0 * STEP);
            while current.accumulator >= STEP {
                let air = air(current.clock);
                current.clock += STEP;
                frame =
                    current
                        .runtime
                        .advance_objects(&poses, gravity, STEP, colliders, air.as_ref());
                current.accumulator -= STEP;
            }
            if current.runtime.active() {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f64(STEP - current.accumulator));
            }
        }
        current.last = now;
        #[cfg(test)]
        {
            self.last = frame.clone();
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particle_multi_edit_preserves_unedited_values() {
        let first = ParticleSystem {
            duration: 1.0,
            start_color: [1.0, 0.4, 0.0, 1.0],
            ..Default::default()
        };
        let mut second = ParticleSystem {
            duration: 2.0,
            start_color: [0.0, 1.0, 1.0, 1.0],
            ..Default::default()
        };
        let mut fields = MultiFields::new(&first);
        fields.observe(&second);
        assert_eq!(
            fields.mixed,
            Property::Duration.bit() | Property::Color.bit()
        );
        assert!(!fields.dirty());
        fields.values.duration = 3.0;
        fields.edits = Property::Duration.bit();
        fields.write(&mut second);
        assert_eq!(second.duration, 3.0);
        assert_eq!(second.start_color, [0.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn a_spin_edit_across_systems_keeps_their_sheets_and_trails() {
        let first = ParticleSystem {
            sheet_columns: 4,
            spin: [90.0, 90.0],
            trail: Some(ParticleTrail::default()),
            ..Default::default()
        };
        let mut second = ParticleSystem {
            sheet_columns: 2,
            sheet_rows: 2,
            ..Default::default()
        };
        let mut fields = MultiFields::new(&first);
        fields.observe(&second);
        assert_eq!(
            fields.mixed,
            Property::SheetColumns.bit()
                | Property::SheetRows.bit()
                | Property::Spin.bit()
                | Property::Trail.bit()
        );
        fields.values.spin = [-30.0, 30.0];
        fields.edits = Property::Spin.bit();
        fields.write(&mut second);
        assert_eq!(second.spin, [-30.0, 30.0]);
        assert_eq!([second.sheet_columns, second.sheet_rows], [2, 2]);
        assert_eq!(second.trail, None);
        // All 31 fields fit the edit mask.
        assert!((Property::OnGpu as u32) < 32);
    }

    #[test]
    fn a_shadow_edit_across_mesh_systems_keeps_their_meshes() {
        let mesh = |shape, tumble| ParticleSystem {
            mesh: Some(ParticleMesh {
                geometry: Geometry::Primitive { shape },
                tumble,
                ..Default::default()
            }),
            ..Default::default()
        };
        let first = mesh(rot_scene::Primitive::Sphere, true);
        let mut second = mesh(rot_scene::Primitive::Capsule, false);
        let mut billboards = ParticleSystem::default();
        let mut fields = MultiFields::new(&first);
        fields.observe(&second);
        assert_eq!(fields.parts_mixed, Part::MeshTumble.bit());
        fields.observe(&billboards);
        assert_eq!(fields.parts_mixed, Part::MeshOn.bit() | mesh_values());
        fields.values.mesh.as_mut().unwrap().cast_shadows = false;
        fields.parts_edited = Part::MeshShadows.bit();
        fields.write(&mut second);
        let mut expected = mesh(rot_scene::Primitive::Capsule, false);
        expected.mesh.as_mut().unwrap().cast_shadows = false;
        assert_eq!(second, expected);
        fields.write(&mut billboards);
        assert_eq!(billboards.mesh, None);
        // Render As gives a billboard system a cube of its own to change.
        fields.parts_edited |= Part::MeshOn.bit();
        fields.write(&mut billboards);
        assert_eq!(
            billboards.mesh,
            Some(ParticleMesh {
                cast_shadows: false,
                ..Default::default()
            })
        );
        // Every part fits its mask.
        assert_eq!(Part::MeshTumble.bit().count_ones(), 1);
    }
}
