//! What a play test reads of a game between two ticks: a component's field
//! through the getter a game script uses, and what a Text shows. Nothing is
//! staged or committed.
use mlua::{AnyUserData, ObjectLike, Value};
use rot_scene::game_ui::{UiDrawPlan, UiFrame};

use super::super::component_topology::ObjectSession;
use super::super::lua_component::ObjectHandle;
use super::*;

/// A component field's value, free of the game's Lua state.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Reading {
    Bool(bool),
    Number(f64),
    Text(String),
    Numbers(Vec<f64>),
}

impl Engine {
    /// The committed value of a component's field, by the Lua names of both.
    /// `None` when the object, or the component on it, is not there, or its
    /// kind has no such value, as the Width of a point light.
    pub(crate) fn read_component_field(
        &self,
        runtime: &Runtime,
        object: &str,
        kind: &str,
        field: &str,
    ) -> Result<Option<Reading>, Diagnostic> {
        let Some(world) = &runtime.component_world else {
            return Ok(None);
        };
        let modules = world.modules.as_ref().map(|modules| modules.borrow());
        // A game without scripts keeps no lookup.
        let lookup = modules.as_ref().map_or_else(
            || {
                let session =
                    ObjectSession::new(Arc::clone(&world.scene), Arc::clone(&world.hierarchy));
                Rc::new(ObjectLookup::new(
                    Rc::new(session),
                    Arc::clone(&world.scene),
                    &world.hierarchy,
                    Arc::clone(&world.object_indices),
                    Default::default(),
                    Arc::default(),
                ))
            },
            |modules| Rc::clone(&modules.lookup),
        );
        self.begin()?;
        let input = ValidatedActionFrame::neutral(runtime.input_bindings.actions())
            .map_err(|error| {
                diag(
                    DiagnosticCode::InvalidInput,
                    Phase::Setup,
                    &error.to_string(),
                )
            })?
            .with_devices(runtime.input_bindings(), runtime.gamepad_connected)
            .with_input_device(runtime.input_device());
        let queries = self
            .query_invocation_component(
                || world.query_snapshot(),
                true,
                &runtime.authoring,
                runtime.tick,
                runtime.draw_frame.scene().revision,
                runtime.kinematic_owner.as_ref(),
            )?
            .expect("persistent queries");
        let _callback = CurrentCallback::new(
            &self.lua,
            CallbackContext {
                capture: None,
                input: Rc::new(input),
                lookup: &lookup,
                transforms: &world.local_transforms,
                world_matrices: &world.world_matrices,
                world_rotations: &world.world_rotations,
                visual_overrides: &world.visual_overrides,
                layer_overrides: world.layer_overrides.clone(),
                animations: &world.animations,
                animator_states: Arc::new(world.animator_states.clone()),
                physics: world.physics.clone(),
                fixed_dt: self.limits.fixed_dt * runtime.time_scale(),
                fixed_frame: runtime.tick,
                scene: runtime
                    .scene_flow
                    .snapshot(runtime.scene_flow.time(), self.limits.fixed_dt),
                queries: &queries,
                audio: None,
                audio_sources: Arc::clone(&runtime.source_audio.states),
                beat_clock: runtime.source_audio.beat.clock,
                playing_particles: world.particles.playing(),
                ribbon_states: world.particles.ribbon_states(),
                sprite_states: world.sprites.states(),
                two_bone_ik_weights: Arc::clone(world.two_bone_ik.weights()),
                look_at: Arc::clone(world.two_bone_ik.looks()),
                loose: Arc::clone(&world.loose),
                blackboards: Arc::clone(world.ai.trees.boards()),
                noise_room: world.ai.trees.noise_room(),
                target_groups: Arc::clone(world.target_groups.members()),
                nav: Arc::clone(&world.nav.states),
                nav_queries: crate::navigation::NavQueries::for_world(world),
                timelines: Arc::clone(&world.timeline.states),
                events: None,
                coroutines: None,
                host_per_slot: None,
                calls: None,
                batch_state: None,
                batch_slots: None,
                chase_cameras: runtime.draw_frame.chase_camera_samples().cloned(),
            },
        );
        let read = || -> mlua::Result<Option<Reading>> {
            let handle = self.lua.create_userdata(ObjectHandle {
                session: Rc::downgrade(&lookup.session),
                id: object.to_owned(),
            })?;
            let component: Option<AnyUserData> = handle.call_method("component", kind)?;
            let Some(component) = component else {
                return Ok(None);
            };
            Ok(match component.get::<Value>(field)? {
                Value::Nil => None,
                Value::Boolean(value) => Some(Reading::Bool(value)),
                Value::Integer(value) => Some(Reading::Number(value as f64)),
                Value::Number(value) => Some(Reading::Number(value)),
                Value::String(value) => Some(Reading::Text(value.to_string_lossy())),
                Value::Table(values) => Some(Reading::Numbers(
                    values.sequence_values().collect::<mlua::Result<_>>()?,
                )),
                other => {
                    return Err(mlua::Error::runtime(format!(
                        "{kind} {field} is a {}, which a test cannot read",
                        other.type_name()
                    )))
                }
            })
        };
        read().map_err(|error| self.error(error, Phase::Command, DiagnosticCode::Runtime))
    }
}

impl Runtime {
    /// What the object's Text shows the player, in the language shown and
    /// with its places filled, or what its Input Field holds. `None` when it
    /// has neither. A Text on a Canvas that is off reads as it would show.
    pub(crate) fn shown_text(&mut self, object: &str) -> Option<String> {
        let world = self.component_world.as_ref()?;
        let &index = world.object_indices.get(object)?;
        let overrides = &world.visual_overrides.ui;
        for component in &world.scene.objects[index].components {
            match &component.kind {
                Component::UiText(text) => {
                    let (strings, language, _) = self.scene_flow.ui_strings();
                    let frame = UiFrame {
                        plan: Arc::new(UiDrawPlan {
                            layers: Vec::new(),
                            has_buttons: false,
                        }),
                        overrides: overrides.clone(),
                        strings: Arc::clone(strings),
                        language: Arc::clone(language),
                        prompts: Arc::clone(self.scene_flow.ui_prompts(&self.input_bindings)),
                        direction: Default::default(),
                    };
                    return Some(frame.text(&component.id, text).into_owned());
                }
                Component::UiInputField(field) => {
                    let typed = overrides
                        .get(&component.id)
                        .and_then(|entry| entry.text.as_deref());
                    return Some(typed.unwrap_or(&field.text).to_owned());
                }
                _ => {}
            }
        }
        None
    }

    /// The running scene's file in Scenes in Build.
    pub(crate) fn scene_file(&self) -> &str {
        self.scene_flow.current_file()
    }
}
