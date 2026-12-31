use super::*;
use crate::scene_editor::{project_startup::ProjectDirectory, script_assets::ProjectSources};

#[derive(Debug)]
pub(crate) struct SceneVisit {
    pub number: u64,
    pub sources: Option<ProjectSources>,
}

pub(crate) struct PlayScenes {
    pub project: ProjectDirectory,
    pub saves: rot_support::save_data::SaveStore,
    /// The project's `strings.csv`, when it has one that parses.
    pub strings: Option<Arc<rot_scene::localization::StringTable>>,
    /// The project's `localized-assets.csv`, when it has one that parses.
    pub language_assets: Option<Arc<rot_scene::localization::assets::LanguageAssets>>,
    /// The Game view's Language preview: Play starts in it over the saved
    /// choice and saves nothing because of it.
    pub preview_language: Option<String>,
    pub entries: Vec<(String, String)>,
    pub observation: Arc<crate::scene_editor::project_startup::Observation>,
    pub initial_file: String,
    pub initial_scene: Arc<ComponentScene>,
    /// The scenes open beside it, which every start of it loads.
    pub open_parts: Vec<crate::behavior_ui::OpenPart>,
    /// The project's Input Actions, given to every scene Play loads.
    pub actions: Arc<rot_scene::input::ActionMap>,
    pub assets: Option<rot_assets::PlayAssetSnapshot>,
    /// The assets scripts can load by address.
    pub addressed: Option<crate::scene_editor::PlayAddressed>,
}

impl PlayScenes {
    /// Let a scene load the project's assets by address. `sounds` are those
    /// the editor plays from.
    pub(super) fn give_addressed(&self, engine: &mut Engine, sounds: &mut rot_app::audio::Sounds) {
        let Some(addressed) = &self.addressed else {
            return;
        };
        for (id, sound) in &addressed.sounds {
            sounds.entry(id.clone()).or_insert_with(|| sound.clone());
        }
        engine.set_addressed(Some(Arc::clone(&addressed.assets)));
    }

    pub(super) fn legacy_route(
        &self,
        file: &str,
        scene: &ComponentScene,
        physics: &rot_scene::physics_settings::PhysicsSettings,
    ) -> Option<StartTransition> {
        let observation = self
            .observation
            .refresh_route_inputs(physics)
            .ok()
            .flatten()
            .map_or_else(|| self.observation.clone(), Arc::new);
        let (action_id, destination_file, saved) =
            observation.active_transition(std::path::Path::new(file), scene)?;
        let mut sources = None;
        let target = saved.and_then(|target| {
            crate::behavior_ui::prepare_start_target(
                target.session.scene(),
                &[],
                &self.actions,
                self.assets.as_ref().map(AsRef::as_ref),
            )
            .map(|(ready, provenance)| {
                sources = Some(self.with_addressed(provenance));
                ready
            })
        });
        Some(StartTransition {
            action_id,
            destination_file,
            target,
            observation: Some(observation),
            sources,
        })
    }

    fn prepare(&self, file: &str) -> Result<(StartTarget, ProjectSources), String> {
        let saved;
        let mut open: &[_] = &[];
        let scene = if file == self.initial_file {
            open = &self.open_parts;
            self.initial_scene.as_ref()
        } else {
            saved = self.project.load_play_scene(file)?;
            if !self
                .entries
                .iter()
                .any(|(key, id)| key == file && id == &saved.id)
            {
                return Err("Scenes in Build changed. Restart Play to use the new list.".into());
            }
            &saved
        };
        crate::behavior_ui::prepare_start_target(
            scene,
            open,
            &self.actions,
            self.assets.as_ref().map(AsRef::as_ref),
        )
        .map(|(target, sources)| (target, self.with_addressed(sources)))
    }

    /// `sources` of a scene with those of the prefabs a load can bring.
    fn with_addressed(&self, mut sources: ProjectSources) -> ProjectSources {
        for (key, source) in self.addressed.iter().flat_map(|all| &all.sources) {
            sources.entry(key.clone()).or_insert_with(|| source.clone());
        }
        sources
    }
}

type ReceiptInput<'a> = Option<(&'a AdmittedInput, Option<[u8; 32]>)>;

pub(super) fn handle_scene_request(
    execution: &mut Execution,
    shared: &Arc<Shared>,
    repaint: &Option<Repaint>,
    request: rot_behavior::SceneRequest,
    input: ReceiptInput<'_>,
) -> Option<Event> {
    use rot_behavior::SceneRequest;
    let key = execution.key?;
    if !active(shared, key) || shared.cancel.load(Ordering::SeqCst) {
        execution.saves_cancelled = true;
        return None;
    }
    execution.publish_script_logs(shared, key);
    // The old scene's saves are on disk before the new one starts.
    execution.finish_saves();
    match request {
        SceneRequest::Quit => {
            let stop_output = execution.finish_accepted_play(shared, key, None);
            execution.stop(shared);
            Some(Event::State {
                key,
                state: State::Stopped,
                last_good: None,
                stop_output,
            })
        }
        SceneRequest::Load(file) => {
            let target = execution
                .play_scenes
                .as_ref()
                .ok_or_else(|| "Open the project to load another scene.".to_owned())
                .and_then(|scenes| scenes.prepare(&file));
            let (target, sources) = match target {
                Ok((target, sources)) => (Ok(target), Some(sources)),
                Err(err) => (Err(err), None),
            };
            // Kept objects join the destination before it starts. A refusal
            // names both objects and the running scene goes on.
            let (target, kept) = match target {
                Ok(target) => match carry_kept(execution, target) {
                    Ok((target, kept)) => (Ok(target), kept),
                    Err(refusal) => {
                        if let Some(runtime) = execution.runtime.as_mut() {
                            runtime.refuse_scene_load(refusal);
                        }
                        execution.publish_script_logs(shared, key);
                        return None;
                    }
                },
                Err(error) => (Err(error), None),
            };
            let route = StartTransition {
                action_id: String::new(),
                destination_file: file,
                target,
                observation: None,
                sources,
            };
            install_scene(execution, shared, repaint, route, input, false, kept)
        }
        // The session's host chose a scene: Play loads it from Scenes in
        // Build like `host.load_scene`, keeping the session. The scene open
        // for editing is never changed.
        SceneRequest::NetLoad(scene) => {
            let file = execution.play_scenes.as_ref().and_then(|scenes| {
                scenes
                    .entries
                    .iter()
                    .find(|(_, id)| *id == scene)
                    .map(|(file, _)| file.clone())
            });
            let Some(file) = file else {
                execution.net.scene_failed(&format!(
                    "this game's Scenes in Build has no scene {scene:?}"
                ));
                return None;
            };
            let target = execution
                .play_scenes
                .as_ref()
                .ok_or_else(|| "Open the project to load another scene.".to_owned())
                .and_then(|scenes| scenes.prepare(&file));
            let (target, sources) = match target {
                Ok((target, sources)) => (Ok(target), Some(sources)),
                Err(err) => (Err(err), None),
            };
            let route = StartTransition {
                action_id: String::new(),
                destination_file: file,
                target,
                observation: None,
                sources,
            };
            install_scene(execution, shared, repaint, route, input, true, None)
        }
    }
}

/// Merge the running scene's kept objects into a prepared destination, with
/// the sounds and animation clips they use. An error is a refusal.
fn carry_kept(
    execution: &Execution,
    target: StartTarget,
) -> Result<(StartTarget, Option<rot_behavior::KeptArrival>), String> {
    let Some(kept) = execution
        .runtime
        .as_ref()
        .map(rot_behavior::Runtime::kept_objects)
        .transpose()?
        .flatten()
    else {
        return Ok((target, None));
    };
    let mut scene = target.runtime.into_scene();
    let arrival = kept.carry_into(&mut scene)?;
    let runtime = rot_app::creation::RuntimeScene::from_components(scene)?;
    let assets = execution
        .play_scenes
        .as_ref()
        .and_then(|scenes| scenes.assets.as_ref())
        .map(AsRef::as_ref);
    let mut sounds = target.sounds;
    if sounds.is_empty() && runtime.sound_asset_references().uses_sound {
        sounds = assets
            .map(rot_assets::AssetStore::sound_snapshots)
            .unwrap_or_default();
    }
    let mut clips = target.clips;
    if clips.is_empty() && !runtime.active_animation_clip_ids()?.is_empty() {
        let accepted = assets
            .ok_or("Import the kept objects' animations.")?
            .clip_snapshots();
        clips = rot_behavior::decode_clips(&accepted)?;
    }
    Ok((
        StartTarget {
            runtime,
            sounds,
            clips,
            meshes: target.meshes,
        },
        Some(arrival),
    ))
}

pub(super) fn transition_on_press(
    execution: &mut Execution,
    shared: &Arc<Shared>,
    repaint: &Option<Repaint>,
    admitted: &AdmittedInput,
    submitted_frame_hash: Option<[u8; 32]>,
) -> Option<Event> {
    let ui_start = std::mem::take(&mut execution.ui_start);
    if !ui_start && !execution.start_transition.as_ref().is_some_and(|route| {
        matches!(admitted.frame.0.get(&route.action_id), Some(ActionValue::Button(state)) if state.pressed)
    }) {
        return None;
    }
    let route = execution.start_transition.take()?;
    install_scene(
        execution,
        shared,
        repaint,
        route,
        Some((admitted, submitted_frame_hash)),
        false,
        None,
    )
}

fn install_scene(
    execution: &mut Execution,
    shared: &Arc<Shared>,
    repaint: &Option<Repaint>,
    route: StartTransition,
    input: ReceiptInput<'_>,
    net_load: bool,
    kept: Option<rot_behavior::KeptArrival>,
) -> Option<Event> {
    let key = execution.key?;
    let verify = || {
        if let (Some(observation), Some(runtime)) = (&route.observation, &execution.runtime) {
            observation.refresh_route_inputs(runtime.physics_settings())?;
        }
        Ok::<(), String>(())
    };
    let mut captured = None;
    let staged = route
        .target
        .and_then(|target| verify().map(|()| target))
        .and_then(|mut target| {
            let mut engine =
                Engine::with_cancellation(execution.limits.clone(), shared.cancel.clone())
                    .map_err(|error| format!("{error:?}"))?;
            if let Some(scenes) = &execution.play_scenes {
                scenes.give_addressed(&mut engine, &mut target.sounds);
            }
            engine.set_play_players(1, shared.players());
            engine.set_commands_enabled(true);
            engine.set_clips(target.clips);
            engine.set_sound_durations(rot_app::audio::sound_durations(&target.sounds));
            engine.set_sound_beats(rot_app::audio::sound_beats(&target.sounds));
            engine.set_collision_meshes(target.meshes);
            let scene = target.runtime.into_scene();
            let connected = shared.gamepad_connected();
            let (result, report) =
                script_profile::measure(shared, &mut engine, |engine| match &execution.runtime {
                    Some(source) => engine.reset_component_with_session(
                        &scene,
                        0,
                        connected,
                        if net_load {
                            source.net_scene_session_for(route.destination_file.clone())
                        } else {
                            source
                                .scene_session_for(route.destination_file.clone())
                                .with_kept(kept)
                        },
                    ),
                    None => engine.reset_component_with_gamepad(&scene, 0, connected),
                });
            captured = report.map(|(epoch, report)| (epoch, scene.id.clone(), report));
            let mut runtime = result.map_err(|error| format!("{error:?}"))?;
            let mut keys = KeyEventAccumulator::with_bindings(runtime.input_bindings())
                .map_err(|error| error.to_string())?;
            keys.set_pad_connections(shared.pad_slots());
            if let Some(command) = runtime.take_binding_command() {
                keys.binding_command(command);
            }
            let next_route = execution.play_scenes.as_ref().and_then(|scenes| {
                scenes.legacy_route(&route.destination_file, &scene, runtime.physics_settings())
            });
            Ok((engine, runtime, keys, target.sounds, next_route))
        })
        .and_then(|target| verify().map(|()| target));
    if !active(shared, key) || shared.cancel.load(Ordering::SeqCst) {
        return None;
    }
    execution.interrupt_recording("The game tried to load another scene during recording.");
    let (engine, runtime, keys, sounds, next_route) = match staged {
        Ok(value) => value,
        Err(error) => {
            if net_load {
                execution.net.scene_failed(&error);
            }
            if let Some((epoch, scene_id, report)) = captured {
                shared.note_profile(
                    PlayProfile {
                        epoch,
                        key,
                        scene_id: Some(scene_id),
                        visit: None,
                        tick: 0,
                        previous_tick: execution.info().map_or(0, |info| info.tick),
                        revision: 0,
                        operation: ProfileOperation::Startup,
                        aborted: true,
                        report,
                    },
                    &mut execution.script_profile,
                );
            }
            let reason = if route.action_id.is_empty() {
                format!("Couldn't load {}. {error}", route.destination_file)
            } else if error == crate::scene_editor::project_startup::CHANGED {
                format!("Start Transition to {} could not use the saved scenes or route. Check Project Settings and restart Play.", route.destination_file)
            } else {
                format!("Start Transition to {} failed. {error} Check the saved scenes and restart Play.", route.destination_file)
            };
            if !route.action_id.is_empty() {
                execution.start_transition = Some(StartTransition {
                    action_id: route.action_id,
                    destination_file: route.destination_file,
                    target: Err(error),
                    observation: route.observation,
                    sources: None,
                });
            }
            execution.playing = false;
            execution.due = None;
            let _ = shared.revoke_input(true);
            execution.audio.pause(true);
            return Some(Event::Error {
                key,
                operation: Operation::Step,
                diagnostic: Diagnostic {
                    code: rot_behavior::DiagnosticCode::InvalidAuthoring,
                    phase: rot_behavior::Phase::Setup,
                    message: reason,
                    source_id: None,
                    source_hash: None,
                    binding_id: None,
                    object_id: None,
                    line: None,
                },
                last_good: execution.info(),
            });
        }
    };
    execution.stage_finish_play();
    if !active(shared, key) || shared.cancel.load(Ordering::SeqCst) {
        return None;
    }
    // Sources that arrived kept and still play keep their voices; with none
    // the output closes and starts again as before.
    let kept_sounds = if execution.audio_enabled && !sounds.is_empty() {
        runtime.kept_sounds()
    } else {
        Default::default()
    };
    if kept_sounds.is_empty() {
        execution.stop_audio(shared);
    } else {
        execution.audio_last_batch = None;
    }
    execution.last_input = None;
    execution.published_queries = None;
    *shared.debugger.lock().unwrap_or_else(|p| p.into_inner()) = None;
    *shared.live_patch.lock().unwrap_or_else(|p| p.into_inner()) = None;
    {
        let mut input = shared.input.lock().unwrap_or_else(|p| p.into_inner());
        let slot = input.as_mut().expect("source action was admitted");
        slot.keys.switch_scene(keys);
        slot.map_identity = map_identity(slot.keys.map());
        shared
            .capture_active
            .store(slot.keys.capture_active(), Ordering::Relaxed);
    }
    execution.start_transition = next_route;
    let sources = route.sources;
    let number = execution
        .scene_visit
        .as_ref()
        .map_or(1, |visit| visit.number + 1);
    execution.scene_visit = Some(Arc::new(SceneVisit { number, sources }));
    execution.engine = Some(engine);
    execution.runtime = Some(runtime);
    // A scene change closes the network session, unless the session's host
    // chose the scene.
    if net_load {
        execution.net.scene_ready();
    } else {
        execution.net = Default::default();
    }
    execution.script_profile = None;
    if let Some((epoch, _, report)) = captured {
        execution.profile_result(
            shared,
            ProfileOperation::Startup,
            0,
            false,
            Some((epoch, report)),
        );
    }
    execution.saves_cancelled = false;
    execution.due = (execution.playing && !execution.waiting_for_menu())
        .then(|| Instant::now() + Duration::from_secs_f64(execution.limits.fixed_dt));
    if !sounds.is_empty() {
        let weak = Arc::downgrade(shared);
        let guard = Arc::new(move || weak.upgrade().is_some_and(|state| active(&state, key)));
        execution.audio.carry(sounds, Some(guard), &kept_sounds);
        execution.audio.pause(!execution.playing);
        execution.audio_enabled = true;
        execution.publish_audio(shared, key);
    }
    frame(shared, execution, repaint, false);
    let (admitted, submitted_frame_hash) = input?;
    let receipt = InputReceipt {
        map_identity: admitted.map_identity,
        frame_hash: Sha256::digest(
            serde_json::to_vec(&admitted.frame).expect("validated input frame serializes"),
        )
        .into(),
        tick: 0,
        submitted_frame_hash,
        input_epoch: admitted.epoch,
        origin: admitted.origin,
    };
    Some(Event::Step {
        key,
        run: execution.info().expect("transition retains runtime"),
        input: receipt,
    })
}
