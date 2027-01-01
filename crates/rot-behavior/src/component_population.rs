//! Stage runtime slots for newly materialized prefab objects.
use super::*;
use std::ops::Range;

type ResolvedAnimations = (
    Vec<ResolvedComponentAnimation>,
    Vec<RuntimeAnimatorState>,
    HashSet<usize>,
);

impl Engine {
    /// `meshes` and `clips` are what the run holds.
    pub(super) fn resolve_animators(
        &self,
        (meshes, clips): (&crate::CollisionMeshes, &crate::Clips),
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        object_indices: &HashMap<String, usize>,
        owners: Range<usize>,
    ) -> Result<ResolvedAnimations, Diagnostic> {
        let mut animations = Vec::new();
        let mut animator_states = Vec::new();
        let mut animated_objects = HashSet::new();
        // Clips Timelines play, by Animator, found once for the scene.
        let mut timeline_uses = None;
        for owner_index in owners {
            let object = &scene.objects[owner_index];
            if !hierarchy.effectively_enabled[owner_index] {
                continue;
            }
            for component in &object.components {
                let Component::Animator {
                    binding,
                    start_playback,
                    playback_speed,
                    state_machine,
                    root_motion,
                } = &component.kind
                else {
                    continue;
                };
                if !component.enabled {
                    continue;
                }
                let root = root_motion
                    .as_ref()
                    .map(|root| {
                        resolve_root_motion(
                            scene,
                            hierarchy,
                            object_indices,
                            owner_index,
                            binding,
                            root,
                        )
                        .map(|resolved| (root.node.as_str(), resolved))
                    })
                    .transpose()?;
                start_playback
                    .validate_action(&scene.actions, &object.id)
                    .map_err(|error| {
                        diag(
                            DiagnosticCode::InvalidAuthoring,
                            Phase::Setup,
                            &error.to_string(),
                        )
                    })?;
                let button = match start_playback {
                    AnimatorStart::OnPlay {} => None,
                    AnimatorStart::OnButtonPress { action_id } => Some(action_id.clone()),
                };
                let mode = if let Some(sm) = state_machine {
                    let mut resolved_sm = animator::resolve_state_machine(
                        &object.id,
                        sm,
                        binding,
                        clips,
                        object_indices,
                        &hierarchy.parents,
                        root.as_ref().map(|(node, resolved)| {
                            (*node, &scene.objects[resolved.node].transform)
                        }),
                    )
                    .map_err(|message| {
                        diag(DiagnosticCode::InvalidAuthoring, Phase::Setup, &message)
                    })?;
                    resolved_sm.root_height = root.as_ref().is_some_and(|(_, root)| root.height);
                    for &target_index in &resolved_sm.touched_objects {
                        animated_objects.insert(target_index);
                    }
                    ResolvedAnimatorMode::StateMachine(Box::new(resolved_sm))
                } else {
                    let clip = clips.get(&binding.clip).ok_or_else(|| {
                        diag(
                            DiagnosticCode::InvalidAuthoring,
                            Phase::Setup,
                            &format!(
                                "animation on {} uses clip {}, which has no accepted content; Refresh its model or remove the animation",
                                object.id, binding.clip
                            ),
                        )
                    })?;
                    let resolved_tracks = clip
                        .resolve_indexed_tracks(binding, object_indices)
                        .map_err(|error| {
                            diag(
                                DiagnosticCode::InvalidAuthoring,
                                Phase::Setup,
                                &error.to_string(),
                            )
                        })?;
                    for &(_, target_index) in &resolved_tracks {
                        animated_objects.insert(target_index);
                    }
                    ResolvedAnimatorMode::SingleClip {
                        clip: Arc::clone(clip),
                        resolved_tracks,
                        looping: binding.looping,
                    }
                };
                // A Timeline clip this Animator's targets cannot show, or
                // one not loaded, is left out; the Timeline warns of it.
                let uses = timeline_uses.get_or_insert_with(|| {
                    rot_scene::timeline_sequence::clips_by_animator(
                        &scene.objects,
                        &scene.timeline_sequences,
                    )
                });
                let mut timeline_clips = BTreeMap::new();
                for id in uses.get(&component.id).into_iter().flatten() {
                    let Some(clip) = clips.get(id) else {
                        continue;
                    };
                    let Ok(tracks) = clip.resolve_indexed_tracks(binding, object_indices) else {
                        continue;
                    };
                    animated_objects.extend(tracks.iter().map(|&(_, index)| index));
                    let root_clip = root.as_ref().map(|(node, resolved)| {
                        rot_scene::RootClip::resolve(
                            clip,
                            node,
                            &scene.objects[resolved.node].transform,
                        )
                    });
                    timeline_clips.insert(
                        id.clone(),
                        animator::TimelineClipPose {
                            clip: Arc::clone(clip),
                            tracks,
                            root: root_clip,
                        },
                    );
                }
                let root_motion = root.map(|(node, mut resolved)| {
                    if let ResolvedAnimatorMode::SingleClip { clip, .. } = &mode {
                        resolved.single = Some(rot_scene::RootClip::resolve(
                            clip,
                            node,
                            &scene.objects[resolved.node].transform,
                        ));
                    }
                    resolved
                });
                let mut resolved = ResolvedComponentAnimation {
                    object_id: object.id.clone(),
                    component_id: component.id.clone(),
                    button,
                    mode,
                    root_motion,
                    timeline_clips,
                    shapes: None,
                };
                resolved.shapes = animator::shapes::ResolvedShapes::resolve(
                    &resolved,
                    binding,
                    &animator::shapes::ShapeScene {
                        scene,
                        indices: object_indices,
                        parents: &hierarchy.parents,
                        meshes,
                    },
                );
                let state =
                    RuntimeAnimatorState::from_resolved(&resolved, f64::from(*playback_speed));
                animations.push(resolved);
                animator_states.push(state);
            }
        }
        Ok((animations, animator_states, animated_objects))
    }
}

/// Find the bone and the object Root Motion moves, and refuse a target that
/// physics moves on its own.
fn resolve_root_motion(
    scene: &ComponentScene,
    hierarchy: &ObjectHierarchy,
    object_indices: &HashMap<String, usize>,
    owner: usize,
    binding: &rot_scene::AnimationBinding,
    root: &rot_scene::RootMotion,
) -> Result<super::root_motion::ResolvedRootMotion, Diagnostic> {
    let refuse = |message: String| diag(DiagnosticCode::InvalidAuthoring, Phase::Setup, &message);
    let animator = &scene.objects[owner].id;
    let node = binding
        .targets
        .get(&root.node)
        .and_then(|id| object_indices.get(id))
        .copied()
        .ok_or_else(|| {
            refuse(format!(
                "Animator on {animator} uses Root Motion node {:?}, which is not placed; Place the model again or choose another node",
                root.node
            ))
        })?;
    let target = match &root.target {
        None => owner,
        Some(id) => object_indices
            .get(id)
            .copied()
            .filter(|&index| {
                std::iter::successors(Some(owner), |&row| hierarchy.parents[row])
                    .any(|row| row == index)
            })
            .ok_or_else(|| {
                refuse(format!(
                    "Animator on {animator} moves Root Motion target {id:?}, which is not its object or one of its parents"
                ))
            })?,
    };
    let target_object = &scene.objects[target];
    let mut controller = None;
    for component in target_object.components.iter().filter(|c| c.enabled) {
        match &component.kind {
            Component::RigidBody {
                body_type: rot_scene::component_scene::RigidBodyType::Dynamic,
                ..
            } => {
                return Err(refuse(format!(
                    "Animator on {animator} moves {} by Root Motion, but {} has a Dynamic Rigid Body that physics moves. Make the body Kinematic, use a Character Controller, or choose another target.",
                    target_object.id, target_object.id
                )));
            }
            Component::CharacterController { .. } => controller = Some(component.id.clone()),
            _ => {}
        }
    }
    Ok(super::root_motion::ResolvedRootMotion {
        node,
        target,
        controller,
        single: None,
        height: root.include_height,
    })
}

pub(super) struct SpawnedScripts {
    pub(super) entries: Vec<(usize, ComponentScriptSlot, Option<Module>)>,
    pub(super) slots: Arc<Vec<SlotMeta>>,
    pub(super) authoring: Arc<Authoring>,
    pub(super) audio_emitters: Option<Arc<BTreeMap<String, usize>>>,
    pub(super) has_audio: bool,
    pub(super) has_state: bool,
}

impl SpawnedScripts {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare(
        engine: &mut Engine,
        world: &ComponentWorld,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        indices: &HashMap<String, usize>,
        animated: &HashSet<usize>,
        session: &Rc<ObjectSession>,
        old_slots: &Arc<Vec<SlotMeta>>,
        old_authoring: &Authoring,
        added: Range<usize>,
    ) -> Result<Option<Self>, Diagnostic> {
        let incoming: Vec<_> = added
            .flat_map(|index| {
                scene.objects[index]
                    .components
                    .iter()
                    .filter_map(move |component| match &component.kind {
                        Component::Script {
                            binding,
                            movement,
                            source_kind: None,
                        } if component.enabled && binding.enabled => {
                            Some((index, component, binding, *movement))
                        }
                        _ => None,
                    })
            })
            .collect();
        let removed = world.scripts.iter().any(|slot| {
            slot.owner_index != usize::MAX
                && session.template_index(&slot.owner_id).is_none()
                && !indices.contains_key(&slot.owner_id)
        });
        if incoming.is_empty() && !removed {
            return Ok(None);
        }
        let mut authoring = old_authoring.clone();
        let mut slots = old_slots.as_ref().clone();
        let reusable: Vec<_> = world
            .scripts
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                if indices.contains_key(&slot.owner_id) {
                    return None;
                }
                if session.template_index(&slot.owner_id).is_some() {
                    return None;
                }
                authoring.bindings.remove(&slot.component_id);
                // A World Part can bring a component with this ID again.
                slots[index] = SlotMeta::default();
                Some(index)
            })
            .collect();
        let mut reusable = reusable.into_iter();
        let mut entries = Vec::with_capacity(incoming.len());
        let mut next_index = slots.len();
        let mut has_state = world.has_state_scripts;
        let scene_sources = scene.script_sources_snapshot();
        for (owner_index, component, binding, movement) in incoming {
            let object = &scene.objects[owner_index];
            let index = reusable.next().unwrap_or_else(|| {
                let index = next_index;
                next_index += 1;
                index
            });
            let source = scene_sources.get(&binding.source_id).ok_or_else(|| {
                diag(
                    DiagnosticCode::MissingSource,
                    Phase::Commit,
                    "Prefab script source is unavailable",
                )
            })?;
            let from_file = scene.script_files.contains_key(&binding.source_id)
                || lua_component::legacy_file_source(&binding.source_id, source);
            let has_object_input = !matches!(binding.target, BindingTarget::Application);
            if has_object_input && animated.contains(&owner_index) {
                return Err(diag(
                    DiagnosticCode::InvalidAuthoring,
                    Phase::Commit,
                    "A prefab script and an Animator both control the same object",
                ));
            }
            let active = hierarchy.effectively_enabled[owner_index];
            let slot = ComponentScriptSlot {
                component_id: component.id.clone(),
                owner_index,
                active,
                owner_id: object.id.clone(),
                has_object_input,
                movement,
            };
            let mut effective = binding.clone();
            effective.enabled = active;
            has_state |= !effective.state_defaults.is_empty()
                || matches!(
                    source.host_api_version,
                    STATE_HOST_API_VERSION
                        | LIFECYCLE_HOST_API_VERSION
                        | KINEMATIC_HOST_API_VERSION
                );
            let source = authoring
                .sources
                .entry(binding.source_id.clone())
                .or_insert_with(|| source.clone());
            let mut module = if from_file {
                engine
                    .load_component_instance(
                        &binding.source_id,
                        source,
                        &binding.properties,
                        movement == ScriptMovement::KinematicSphere,
                        session,
                    )
                    .map_err(|error| error.context(&component.id, binding, Some(source)))?
            } else {
                None
            };
            if let Some(module) = &mut module {
                module.source_hash = super::super::source_hash(&source.text);
                module.call.set_source_hash(&module.source_hash);
            }
            authoring.bindings.insert(component.id.clone(), effective);
            let meta = SlotMeta {
                component_id: component.id.clone(),
                source_id: binding.source_id.clone(),
                owner_id: object.id.clone(),
                properties: Arc::new(binding.properties.clone()),
            };
            if index == slots.len() {
                slots.push(meta);
            } else {
                slots[index] = meta;
            }
            entries.push((index, slot, module));
        }
        let mut effective_scripts = world.scripts.clone();
        for (index, slot, _) in &entries {
            if *index == effective_scripts.len() {
                effective_scripts.push(slot.clone());
            } else {
                effective_scripts[*index] = slot.clone();
            }
        }
        for slot in &mut effective_scripts {
            if let Some(&index) = indices.get(&slot.owner_id) {
                slot.owner_index = index;
                slot.active = hierarchy.effectively_enabled[index];
            } else {
                slot.active = false;
            }
        }
        let has_audio = effective_scripts.iter().any(|slot| {
            authoring
                .bindings
                .get(&slot.component_id)
                .is_some_and(|binding| audio::has_sound_cue(&binding.properties))
        });
        let audio_emitters = if has_audio {
            let filtered: Vec<_> = effective_scripts
                .into_iter()
                .filter(|slot| indices.contains_key(&slot.owner_id))
                .collect();
            let explicit_listener = scene.objects.iter().enumerate().any(|(index, object)| {
                hierarchy.effectively_enabled[index]
                    && object.components.iter().any(|component| {
                        component.enabled && matches!(component.kind, Component::AudioListener)
                    })
            });
            let transform_camera = scene.effective_camera(hierarchy).is_some_and(|(_, view)| {
                matches!(
                    view,
                    rot_scene::component_scene::CameraView::Transform(_)
                        | rot_scene::component_scene::CameraView::ThirdPersonFollow(_)
                )
            });
            let emitters = audio::emitters_component(
                &filtered,
                &authoring,
                explicit_listener || transform_camera,
            )?;
            (!emitters.is_empty()).then(|| Arc::new(emitters))
        } else {
            None
        };
        Ok(Some(Self {
            entries,
            slots: Arc::new(slots),
            authoring: Arc::new(authoring),
            has_audio,
            audio_emitters,
            has_state,
        }))
    }

    pub(super) fn prepare_state(
        &self,
        engine: &mut Engine,
        state: &RuntimeState,
    ) -> Result<Arc<RuntimeState>, Diagnostic> {
        let defaults = state.for_population(&self.authoring)?;
        let mut initialized = Arc::clone(&defaults);
        for (_, slot, _) in &self.entries {
            let binding = &self.authoring.bindings[&slot.component_id];
            let source = self.authoring.sources.get(&binding.source_id);
            if slot.active
                && source
                    .is_some_and(|source| source.host_api_version == LIFECYCLE_HOST_API_VERSION)
            {
                let patch = engine.evaluate_lifecycle(
                    &slot.component_id,
                    binding,
                    &self.authoring,
                    &defaults,
                    lifecycle::Invocation::Initialize,
                )?;
                RuntimeState::apply(&mut initialized, &slot.component_id, patch)
                    .map_err(|error| error.context(&slot.component_id, binding, source))?;
            }
        }
        Ok(initialized)
    }

    pub(super) fn install(self, world: &mut ComponentWorld, modules: &mut Modules) {
        let hosts = Rc::make_mut(&mut modules.host_per_slot);
        for (index, slot, module) in self.entries {
            let host = module.as_ref().map(|module| module.host.clone());
            if module.is_some() && slot.active {
                modules.pending_spawn_start.push(index);
            }
            modules.calls.publish(index, module.as_ref());
            if index == world.scripts.len() {
                world.scripts.push(slot);
                modules.instances.push(module);
                hosts.push(host);
            } else {
                world.scripts[index] = slot;
                modules.instances[index] = module;
                hosts[index] = host;
            }
        }
        modules
            .coroutines
            .borrow_mut()
            .resize_slots(world.scripts.len());
        world.has_state_scripts = self.has_state;
        world.audio_emitters = self.audio_emitters;
        if self.has_audio {
            world
                .audio_requests
                .get_or_insert_with(audio::CueRequests::default);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn start_spawned_modules(
    engine: &Engine,
    modules: &mut Modules,
    callback: &CurrentCallback,
    slots: &[ComponentScriptSlot],
    transforms: &[Transform],
    staged: &mut Option<Vec<Transform>>,
    authoring: &Authoring,
    tick: u64,
) -> Result<(), Diagnostic> {
    for &index in &modules.pending_spawn_start {
        let slot = &slots[index];
        let Some(module) = &mut modules.instances[index] else {
            continue;
        };
        let snapshot = callback.snapshot();
        let _guard = lua_component::push_slot_override(&snapshot, index);
        engine.binding_count.set(0);
        modules.max_attempt = modules.max_attempt.max(tick);
        module.last_attempt = tick;
        let original = &staged.as_deref().unwrap_or(transforms)[slot.owner_index];
        let output = module
            .lifecycle(engine, original, Lifecycle::Enable)
            .map_err(|error| {
                let binding = &authoring.bindings[&slot.component_id];
                error.context(
                    &slot.component_id,
                    binding,
                    authoring.sources.get(&binding.source_id),
                )
            })?;
        callback.flush_transform_writes(transforms, staged, slot.owner_index, output);
    }
    modules.pending_spawn_start.clear();
    Ok(())
}

pub(super) fn sample_initial_animations(
    animations: &[ResolvedComponentAnimation],
    states: &[RuntimeAnimatorState],
    authored: &[Transform],
    local: &mut [Transform],
) -> Result<(), Diagnostic> {
    let mut scratch = BlendedPoseScratch::default();
    for (animation, state) in animations.iter().zip(states) {
        match &animation.mode {
            ResolvedAnimatorMode::SingleClip {
                clip,
                resolved_tracks,
                looping,
            } => clip
                .apply_indexed(resolved_tracks, *looping, 0.0, local)
                .map(|()| animator::hold_single_clip_root(animation, state, local)),
            ResolvedAnimatorMode::StateMachine(machine) => {
                animator::sample_state_machine(machine, state, authored, &mut scratch, local)
            }
        }
        .map_err(|error| {
            diag(
                DiagnosticCode::InvalidOutput,
                Phase::Setup,
                &error.to_string(),
            )
        })?;
    }
    Ok(())
}
