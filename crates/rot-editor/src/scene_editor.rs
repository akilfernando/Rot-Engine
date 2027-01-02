//! v23 scene authoring shell and Project Hub host; Vulkan via eframe/wgpu.
#[cfg(any(target_os = "linux", windows))]
mod agent_panel;
mod ai_indicator;
mod asset_commands;
mod asset_inspection;
#[cfg(target_os = "linux")]
mod asset_packages;
mod asset_thumbnails;
mod assets_browser;
#[cfg(target_os = "linux")]
mod build_archive;
mod capture_commands;
#[cfg(test)]
mod capture_timing;
mod combo_focus;
mod component_ai_controller;
mod component_animation;
mod component_animator_blend_pad;
mod component_animator_layers;
mod component_animator_motion;
mod component_animator_rows;
mod component_behavior_tree;
#[cfg(any(target_os = "linux", windows))]
mod component_build;
#[cfg(any(target_os = "linux", windows))]
pub(crate) use component_build::{
    build_project_with, installed_player, BuildRun, ConfiguredProject, ProjectBuild,
    ProjectBuildError,
};
mod component_breakable;
mod component_camera_area;
mod component_chase_camera;
mod component_confine;
mod component_field;
mod component_follow_2d;
mod component_force_volume;
mod component_group_fit;
mod component_help;
mod component_history_label;
mod component_inspector;
mod component_light_probe;
mod component_light_probe_volume;
mod component_live;
mod component_lod;
mod component_look_at;
mod component_material_graph;
mod component_menu;
mod component_multi;
mod component_path;
mod component_path_mesh;
mod component_reflection_probe;
mod component_root_motion;
mod component_shadows;
mod component_shapes;
mod component_target_group;
mod component_two_bone_ik;
mod component_vehicle;
mod component_view;
mod component_wind_zone;
mod component_workspace;
mod connection;
mod display_ui;
mod documentation;
#[cfg(any(target_os = "linux", windows))]
mod extra_players;
mod frame_debugger;
#[cfg(test)]
mod gpu_shutdown_tests;
mod graph_canvas;
mod hud_commands;
mod hud_interaction;
mod lighting_viewport;
mod localized_assets;
mod material_commands;
mod model_placement;
mod nonvisual;
mod open_scenes_recovery;
mod palette;
#[cfg(unix)]
mod persistence_commands;
mod play_checks;
#[cfg(any(target_os = "linux", windows))]
mod render_sequence;
pub(crate) use component_workspace::editor_scripts::headless::{
    run_project_script, ScriptReport, ScriptRequest,
};
pub(crate) use play_checks::suite as play_check_suite;
mod addressed_assets;
#[cfg(any(target_os = "linux", windows))]
mod import_scripts;
mod player_view;
mod profiler;
#[cfg(any(target_os = "linux", windows))]
mod project_assets;
mod project_picker;
mod project_scenes;
mod project_settings;
pub(crate) mod project_startup;
mod runtime_commands;
pub(crate) use addressed_assets::PlayAddressed;
pub(crate) mod script_assets;
mod script_prefab_assets;
mod toolbar_icons;
mod version_control;
mod view_commands;

use crate::workspace::Workspace;
pub(crate) use component_workspace::tutorial::{
    mark as mark_for_tutorial, mark_action, mark_choice, mark_field, mark_form, mark_script,
    wanted_axis, WantedAxis,
};
use eframe::{
    egui,
    egui_wgpu::{WgpuSetup, WgpuSetupCreateNew},
};
use rot_scene::component_scene::{ComponentSession, FORMAT_VERSION};
#[cfg(any(unix, windows))]
use serde_json::json;
use serde_json::Value;
#[cfg(all(test, unix))]
use std::time::Duration;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const SCENE_CAPABILITIES: &[&str] = &[
    "scene_display_set",
    "material_inspect",
    "scene_material_set",
    "scene_material_assign",
    "scene_material_copy",
    "viewport_inspect",
    "viewport_frame",
    "player_view_inspect",
    "scene_player_view_set",
    "scene_animation_set",
    "scene_timeline_shot_inspect",
    "scene_nav_path",
    #[cfg(any(target_os = "linux", windows))]
    "scene_reflection_probe_bake",
    #[cfg(any(target_os = "linux", windows))]
    "scene_light_probe_bake",
    #[cfg(any(target_os = "linux", windows))]
    "scene_lighting_bake",
    "viewport_capture_start",
    "viewport_capture_inspect",
    "viewport_capture_pick",
    "play_check_inspect",
    "play_check_start",
    "play_check_cancel",
    "creation_export_inspect",
    #[cfg(any(target_os = "linux", windows))]
    "creation_build_request",
    #[cfg(any(target_os = "linux", windows))]
    "creation_build_request_inspect",
    "scene_persistence_inspect",
    "scene_save",
    "behavior_runtime_inspect",
    "editor_profiler_inspect",
    "behavior_runtime_state",
    "behavior_runtime_variables",
    "behavior_runtime_reset",
    "behavior_runtime_play",
    "behavior_runtime_pause",
    "behavior_runtime_step",
    "behavior_runtime_stop",
    "script_debugger_inspect",
    "script_debugger_breakpoint",
    "script_debugger_resume",
    "behavior_inspect",
    "hud_inspect",
    "hud_panel_inspect",
    "hud_panel_set",
    "hud_panel_move",
    "hud_settings_set",
    "hud_label_set",
    "hud_label_move",
    "behavior_action",
    "behavior_action_set",
    "behavior_action_remove",
    "scene_inspect",
    "project_audio_edit",
    "project_audio_inspect",
    #[cfg(any(target_os = "linux", windows))]
    "project_music_list",
    #[cfg(any(target_os = "linux", windows))]
    "project_music_inspect",
    #[cfg(any(target_os = "linux", windows))]
    "project_music_create",
    #[cfg(any(target_os = "linux", windows))]
    "project_music_edit",
    #[cfg(any(target_os = "linux", windows))]
    "project_music_render_sound",
    #[cfg(any(target_os = "linux", windows))]
    "project_music_export_midi",
    "project_localization_inspect",
    "project_localization_edit",
    "project_animation_clip_inspect",
    "project_animation_clip_create",
    "project_animation_clip_edit",
    "project_timeline_inspect",
    "project_timeline_create",
    "project_timeline_edit",
    "project_material_function_inspect",
    "project_material_function_create",
    "project_material_function_edit",
    "project_player_edit",
    "project_sorting_layers_set",
    "project_game_variables_set",
    "project_shader_values_set",
    "project_lua_completion_write",
    "scene_transform",
    "scene_model_place",
    "scene_prefab",
    "scene_group_create",
    "scene_folder_edit",
    "scene_place_on_ground",
    "scene_copy_local_transform",
    "scene_reparent",
    "scene_create",
    "scene_primitive",
    "scene_rename",
    "scene_duplicate",
    "scene_delete",
    "scene_transform_many",
    "scene_delete_many",
    "hud_activate",
    "scene_undo",
    "scene_redo",
    "asset_inspect",
    "asset_entry_inspect",
    #[cfg(any(target_os = "linux", windows))]
    "visual_script_source_inspect",
    #[cfg(any(target_os = "linux", windows))]
    "visual_script_source_replace",
    #[cfg(any(target_os = "linux", windows))]
    "visual_script_create",
    #[cfg(any(target_os = "linux", windows))]
    "lua_script_create",
    "lua_script_source_inspect",
    "lua_script_source_propose",
    "visual_script_source_propose",
    "project_scene_list",
    #[cfg(target_os = "linux")]
    "project_scene_open_request",
    #[cfg(any(target_os = "linux", windows))]
    "project_scene_create_request",
    "asset_import",
    "asset_refresh",
    "scene_mesh",
    "terrain_create",
    "terrain_sculpt",
    "terrain_settings",
    "asset_texture_settings",
    "asset_import_scale",
    "asset_find_uses",
];

static GENERATION: AtomicU64 = AtomicU64::new(1);

enum ReplacementTarget {
    Prepared(Box<SceneEditor>),
    /// `true` when the scene is a recovered sibling: Recovery reopens so
    /// the creator can accept or keep the original recovery copy.
    Document(Box<OpenedScene>, bool),
    Picked(project_startup::ScenePin, Box<OpenedScene>),
}

enum Recovered {
    Scene(
        crate::recovery::Journal,
        Box<project_startup::PreparedSibling>,
    ),
    /// The project path of a prefab published beside the original.
    Prefab(String),
}

type PreparedRecovery = Result<Recovered, String>;

enum RecoveryTransition {
    Replace {
        request: u64,
        target: ReplacementTarget,
        parked: bool,
    },
}

enum OpenedScene {
    Components(PathBuf, Box<ComponentSession>),
    Published(project_startup::PublishedSibling),
    Picked(project_startup::ScenePin, Box<OpenedScene>),
}

impl OpenedScene {
    fn open(path: &std::path::Path) -> Result<Self, rot_scene::SceneError> {
        match ComponentSession::open(path) {
            Ok(session) => Ok(Self::Components(path.to_path_buf(), Box::new(session))),
            Err(rot_scene::SceneError::UnsupportedVersion(version))
                if version < u64::from(FORMAT_VERSION) =>
            {
                ComponentSession::upgrade_legacy(path)
                    .map(|session| Self::Components(path.to_path_buf(), Box::new(session)))
            }
            Err(error) => Err(error),
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
struct AgentPanelTurn {
    app: String,
    generation: u64,
    document_epoch: u64,
}

pub struct SceneEditor {
    component: Option<Box<component_workspace::ComponentWorkspace>>,
    // Outlives every document, including a return to the project hub.
    gpu_workers: rot_render::GpuWorkers,
    project_picker: Option<project_picker::ProjectPicker>,
    workspace: Workspace,
    theme_applied: Option<(crate::editor_theme::ThemeChoice, crate::editor_theme::Style)>,
    scale_applied: Option<f32>,
    render: Option<eframe::egui_wgpu::RenderState>,
    metrics: Option<rot_render::MetricsHandle>,
    generation: u64,
    #[cfg(any(unix, windows))]
    connection_authority: Option<crate::bridge::EndpointAuthority>,
    #[cfg(any(unix, windows))]
    connection_incarnation: String,
    #[cfg(any(unix, windows))]
    connection_generation: String,
    /// Listen for AI apps whenever a scene is open.
    ai_listen: bool,
    ai_listen_retry: Option<Instant>,
    ai_listen_scene: Option<PathBuf>,
    #[cfg(any(target_os = "linux", windows))]
    agent_panel_document: Option<AgentPanelTurn>,
    #[cfg(any(unix, windows))]
    ai_trust: connection::TrustUi,
    #[cfg(any(unix, windows))]
    ai_apps: connection::AppsDialog,
    ai_status: ai_indicator::AiStatus,
    /// Since when an AI request has waited for the creator's input to finish.
    ai_wait: Option<Instant>,
    ai_connection_requested: bool,
    retired_connection_receipts: std::collections::VecDeque<Value>,
    recovery: crate::recovery_ui::RecoveryUi,
    reopen_recovery: bool,
    component_recovery_worker: Option<std::sync::mpsc::Receiver<PreparedRecovery>>,
    component_recovery_close: Option<u64>,
    /// The records of the open scenes that are not being edited.
    other_recovery: open_scenes_recovery::OtherRecovery,
    /// An admitted manual script failed after closing or changing projects began.
    retiring_asset_error: Option<String>,
    recovery_transition: Option<RecoveryTransition>,
    close_ready_to_exit: bool,
    error: String,
}

impl SceneEditor {
    fn shell(workspace: Workspace, recovery: crate::recovery_ui::RecoveryUi) -> Self {
        Self {
            component: None,
            gpu_workers: Default::default(),
            project_picker: None,
            workspace,
            theme_applied: None,
            scale_applied: None,
            render: None,
            metrics: None,
            generation: GENERATION.fetch_add(1, Ordering::Relaxed),
            #[cfg(any(unix, windows))]
            connection_authority: None,
            #[cfg(any(unix, windows))]
            connection_incarnation: crate::connection::unpredictable()
                .expect("editor incarnation entropy unavailable"),
            #[cfg(any(unix, windows))]
            connection_generation: crate::connection::unpredictable()
                .expect("project generation entropy unavailable"),
            ai_listen: false,
            ai_listen_retry: None,
            ai_listen_scene: None,
            #[cfg(any(target_os = "linux", windows))]
            agent_panel_document: None,
            #[cfg(any(unix, windows))]
            ai_trust: Default::default(),
            #[cfg(any(unix, windows))]
            ai_apps: Default::default(),
            ai_status: Default::default(),
            ai_wait: None,
            ai_connection_requested: false,
            retired_connection_receipts: Default::default(),
            recovery,
            reopen_recovery: false,
            component_recovery_worker: None,
            component_recovery_close: None,
            other_recovery: Default::default(),
            retiring_asset_error: None,
            recovery_transition: None,
            close_ready_to_exit: false,
            error: String::new(),
        }
    }

    #[cfg(test)]
    fn with_component_for_test(path: PathBuf, session: ComponentSession) -> Self {
        let mut editor = Self::shell(
            Workspace::detached(),
            crate::recovery_ui::RecoveryUi::disabled(),
        );
        editor.component = Some(Box::new(component_workspace::ComponentWorkspace::new(
            path, session,
        )));
        editor
    }

    fn document_label(&self) -> String {
        if let Some(component) = &self.component {
            let (path, id, _) = component.ai_document();
            return path
                .file_stem()
                .map_or_else(|| id.to_owned(), |name| name.to_string_lossy().into_owned());
        }
        "Rot Engine".into()
    }

    #[cfg(any(unix, windows))]
    fn ai_scene_path(&self) -> Option<&std::path::Path> {
        self.component
            .as_ref()
            .map(|component| component.ai_document().0)
    }

    /// Optimistic-concurrency identity, not the socket authorization capability.
    fn scene_guard_token(&self, nonce: &str) -> String {
        let epoch = self
            .component
            .as_ref()
            .map_or(0, |component| component.document_epoch);
        Self::document_guard_token(nonce, self.generation, epoch)
    }

    fn document_guard_token(nonce: &str, generation: u64, epoch: u64) -> String {
        format!("{nonce}:scene:{generation}:{epoch}")
    }

    fn close_in_progress(&self) -> bool {
        self.close_ready_to_exit
            || self.component_recovery_close.is_some()
            || self.component.as_ref().is_some_and(|component| {
                component.waiting_to_close() || component.ai_transition_pending()
            })
    }

    /// Applies changed theme or UI scale preferences; the next frame paints it everywhere.
    fn apply_theme(&mut self, ctx: &egui::Context) {
        let workspace = self
            .component
            .as_deref()
            .map(component_workspace::ComponentWorkspace::workspace)
            .unwrap_or(&self.workspace);
        let style = workspace
            .previewed_style()
            .or(workspace.prefs.style)
            .unwrap_or_default();
        let theme = (workspace.prefs.theme, style);
        if self.theme_applied != Some(theme) {
            crate::editor_theme::apply(ctx, theme.0, theme.1);
            if self.theme_applied.is_some() {
                ctx.request_repaint();
            }
            self.theme_applied = Some(theme);
        }
        let scale = workspace.prefs.scale;
        if self.scale_applied != Some(scale) {
            ctx.set_zoom_factor(scale);
            if self.scale_applied.is_some() {
                ctx.request_repaint();
            }
            self.scale_applied = Some(scale);
        }
    }

    fn recover_component_checkpoint(
        &mut self,
        id: String,
        prefab: bool,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        if self.recovery.boundary_pending()
            || self.recovery_transition.is_some()
            || !prefab
                && self
                    .component
                    .as_ref()
                    .is_some_and(|component| !component.can_recover_scene())
        {
            return Err("Finish or save the current scene before recovering another.".into());
        }
        let store = self
            .recovery
            .store
            .clone()
            .ok_or("Recovery store unavailable.")?;
        let (send, reply) = std::sync::mpsc::sync_channel(1);
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("rot-recover-scene".into())
            .spawn(move || {
                let _ = send.try_send(if prefab {
                    Self::prepare_recovered_prefab(&store, &id)
                } else {
                    Self::prepare_recovered_component(&store, &id)
                });
                ctx.request_repaint();
            })
            .map_err(|error| error.to_string())?;
        self.component_recovery_worker = Some(reply);
        self.recovery.preparing_component = true;
        Ok(())
    }

    fn prepare_recovered_component(store: &crate::recovery::Store, id: &str) -> PreparedRecovery {
        let (journal, snapshot) = store.claim(id)?;
        let mut scene = snapshot.restore_component()?;
        let origin = snapshot
            .origin
            .as_ref()
            .ok_or("Recovery source filename is unavailable.")?;
        let root = origin
            .parent()
            .ok_or("Recovery source project is unavailable.")?;
        let project = project_startup::ProjectDirectory::capture(root)?;
        let stem = origin
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| {
                name.strip_suffix(".scene.json")
                    .or_else(|| name.strip_suffix(".json"))
                    .unwrap_or(name)
            })
            .unwrap_or("Scene");
        use component_workspace::component_new_scene::{filename, new_scene_id};
        scene.id = new_scene_id();
        for attempt in 1..=32 {
            let suffix = if attempt == 1 {
                " Recovered".into()
            } else {
                format!(" Recovered {attempt}")
            };
            let filename = filename(&format!("{stem}{suffix}"))
                .or_else(|_| filename(&format!("Scene{suffix}")))?;
            match project.prepare_scene(&filename, &scene) {
                Ok(staged) => return Ok(Recovered::Scene(journal, Box::new(staged))),
                Err(error) if error == project_startup::SCENE_FILENAME_TAKEN => continue,
                Err(error) => return Err(error),
            }
        }
        Err("Recovery filenames are already in use. Rename a recovered scene and try again.".into())
    }

    /// Publish the slot's prefab draft as a new prefab beside the original.
    /// The original prefab and the recovery slot are kept.
    fn prepare_recovered_prefab(store: &crate::recovery::Store, id: &str) -> PreparedRecovery {
        let (journal, snapshot) = store.claim(id)?;
        let draft = snapshot
            .prefab_draft()
            .ok_or("This recovery copy has no prefab changes.")?;
        let bytes = draft.bytes()?;
        let root = snapshot
            .origin
            .as_ref()
            .and_then(|origin| origin.parent())
            .ok_or("Recovery source project is unavailable.")?;
        project_startup::ProjectDirectory::capture(root)?.verify()?;
        let stem = draft
            .source
            .strip_suffix(".prefab")
            .ok_or("Recovery prefab path is invalid.")?;
        let asset = format!(
            "prefab-{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        for attempt in 1..=32 {
            let source = if attempt == 1 {
                format!("{stem} Recovered.prefab")
            } else {
                format!("{stem} Recovered {attempt}.prefab")
            };
            match root.join(&source).symlink_metadata() {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                _ => continue,
            }
            rot_assets::publish_project_prefab(root, &source, &asset, None, Some(&bytes))
                .map_err(|error| error.to_string())?;
            journal.mark_published(|published| published.prefab = Some(source.clone()))?;
            return Ok(Recovered::Prefab(source));
        }
        Err(
            "Recovery filenames are already in use. Rename a recovered prefab and try again."
                .into(),
        )
    }

    fn finish_recovered_component(&mut self) {
        let Some(reply) = &self.component_recovery_worker else {
            return;
        };
        let result = match reply.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("The recovery worker stopped.".into())
            }
        };
        self.component_recovery_worker = None;
        self.recovery.preparing_component = false;
        let result = result.and_then(|recovered| match recovered {
            Recovered::Prefab(path) => {
                self.recovery.refresh();
                self.recovery.set_notice(
                    crate::strings::Text::RecoveryPrefabRecovered
                        .plain()
                        .replace("{path}", &path),
                );
                Ok(())
            }
            Recovered::Scene(journal, staged) => {
                let sibling = staged.publish()?;
                // The original slot stays until the creator accepts or
                // discards it. Without the note it is offered again.
                if let Err(error) =
                    journal.mark_published(|published| published.scene = Some(sibling.path.clone()))
                {
                    self.recovery.set_warning(error);
                }
                drop(journal);
                if let Some(component) = &mut self.component {
                    self.workspace = component.take_workspace();
                }
                if let Some(mut picker) = self.project_picker.take() {
                    picker.abandon_request();
                }
                self.queue_replacement(ReplacementTarget::Document(
                    Box::new(OpenedScene::Published(sibling)),
                    true,
                ));
                Ok(())
            }
        });
        if let Err(error) = result {
            self.recovery.set_warning(error);
        }
    }

    fn component_close_maintenance(&mut self, ctx: &egui::Context) {
        if self.publication_draining() {
            return;
        }
        if let Some(request) = self.component_recovery_close {
            // Every open scene's record is settled before the window goes.
            self.poll_other_recovery(ctx);
            if !self.other_recovery.is_empty() {
                return;
            }
            if let Some((id, result)) = self.recovery.take_ack() {
                debug_assert_eq!(id, request);
                self.component_recovery_close = None;
                let asset_failed = self.retiring_asset_error.take().is_some();
                if asset_failed {
                    self.recovery.reschedule();
                    ctx.request_repaint();
                }
                match result {
                    Ok(()) if asset_failed => {}
                    Ok(()) => {
                        self.close_ready_to_exit = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Err(error) => {
                        if let Some(component) = &mut self.component {
                            component.report_scene_open_error(error);
                        }
                    }
                }
            }
        }
    }

    fn recovery_frame(&mut self, ctx: &egui::Context) {
        if let Some(intent) = self.recovery.ui(ctx) {
            let discard = matches!(intent, crate::recovery_ui::Intent::Discard(_));
            let result = match intent {
                crate::recovery_ui::Intent::Restore(id)
                    if self
                        .recovery
                        .candidates
                        .iter()
                        .any(|candidate| candidate.id == id && candidate.component) =>
                {
                    self.recover_component_checkpoint(id, false, ctx)
                }
                crate::recovery_ui::Intent::RestorePrefab(id) => {
                    self.recover_component_checkpoint(id, true, ctx)
                }
                crate::recovery_ui::Intent::Restore(_) => {
                    Err("Legacy pre-v23 recovery checkpoints are no longer supported.".into())
                }
                crate::recovery_ui::Intent::Discard(id) => self
                    .recovery
                    .store
                    .as_ref()
                    .ok_or_else(|| "Recovery store unavailable.".to_string())
                    .and_then(|store| store.discard(&id)),
            };
            match result {
                Ok(()) if self.component_recovery_worker.is_none() => {
                    self.recovery.refresh();
                    // Nothing left to decide: hand input back to the editor.
                    if discard && self.recovery.candidates.is_empty() {
                        self.recovery.close();
                    }
                }
                Ok(()) => {}
                Err(error) => self.recovery.set_warning(error),
            }
        }
        self.recovery_maintenance(ctx);
    }

    fn recovery_maintenance(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if self.recovery_transition.is_some() || self.component_recovery_close.is_some() {
            return;
        }
        self.follow_open_scenes(ctx, now);
        if let Some(component) = &self.component {
            let (revision, saved, dirty, drafts) = component.recovery_status(ctx);
            self.recovery
                .observe_component(revision, saved, dirty, drafts, now);
            if (dirty || drafts != 0) && self.recovery.due(now) {
                if let Some(capture) = component.recovery_capture(ctx) {
                    if let Err(error) = self.recovery.dispatch(capture) {
                        self.recovery.set_warning(error);
                    }
                } else {
                    self.recovery.cancel_schedule();
                }
            }
            self.recovery.schedule(ctx, now);
        }
    }

    fn close_finalization_ui(&mut self, ctx: &egui::Context) {
        if matches!(
            self.recovery_transition,
            Some(RecoveryTransition::Replace { .. })
        ) {
            egui::Modal::new(egui::Id::unique("recovery_replacement_wait")).show(ctx, |ui| {
                ui.label(crate::strings::Text::FinishingRecoveryBeforeSwitchingScenes.plain());
            });
        }
    }

    fn prepare_document(
        &mut self,
        document: OpenedScene,
        #[cfg_attr(not(any(target_os = "linux", windows)), allow(unused_variables))]
        picked_scene: Option<&project_startup::ScenePin>,
    ) -> Self {
        let render = self.render.clone();
        let metrics = self.metrics.clone();
        match document {
            OpenedScene::Components(path, session) => {
                let mut next = Self::shell(
                    Workspace::detached(),
                    crate::recovery_ui::RecoveryUi::disabled(),
                );
                next.render = render;
                next.metrics = metrics;
                let mut previous = self.component.take();
                let component = Box::new(component_workspace::ComponentWorkspace::open_in_project(
                    path,
                    *session,
                    previous.as_deref_mut(),
                ));
                #[cfg(any(target_os = "linux", windows))]
                let component = {
                    let mut component = component;
                    if let (Some(previous), Some(pin)) = (previous.as_deref_mut(), picked_scene) {
                        component.restore_scene_conversation(previous, pin);
                        component.reveal_after_open(pin);
                    }
                    component
                };
                next.component = Some(component);
                next
            }
            OpenedScene::Picked(..) | OpenedScene::Published(..) => {
                unreachable!("scene references unwrap at handoff")
            }
        }
    }

    fn open_document(&mut self, document: OpenedScene) {
        let target = match document {
            OpenedScene::Picked(pin, document) => ReplacementTarget::Picked(pin, document),
            OpenedScene::Components(..) | OpenedScene::Published(..) => {
                ReplacementTarget::Document(Box::new(document), false)
            }
        };
        self.queue_replacement(target);
    }

    /// Close the open scene and show the Project Hub. The caller has already
    /// asked about unsaved changes.
    fn return_to_hub(&mut self) {
        if let Some(component) = &mut self.component {
            self.workspace = component.take_workspace();
        }
        let mut hub = Self::shell(
            Workspace::detached(),
            crate::recovery_ui::RecoveryUi::disabled(),
        );
        hub.render = self.render.clone();
        hub.metrics = self.metrics.clone();
        hub.project_picker = Some(project_picker::ProjectPicker::default());
        self.project_picker = None;
        self.queue_replacement(ReplacementTarget::Prepared(Box::new(hub)));
    }

    fn queue_replacement(&mut self, target: ReplacementTarget) {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(component) = &self.component {
            component.cancel_build_for_retirement();
        }
        self.revoke_connection();
        self.recovery.open = false;
        let parked = self.component.is_some() && matches!(target, ReplacementTarget::Picked(..));
        let request = if parked {
            self.recovery.fence()
        } else {
            self.recovery.retire()
        };
        self.recovery_transition = Some(RecoveryTransition::Replace {
            request,
            target,
            parked,
        });
        self.process_recovery_ack();
    }

    fn process_recovery_ack(&mut self) {
        if self.recovery_transition.is_some() && self.publication_draining() {
            return;
        }
        let Some((id, result)) = self.recovery.take_ack() else {
            return;
        };
        let Some(transition) = self.recovery_transition.take() else {
            return;
        };
        let RecoveryTransition::Replace {
            request,
            target,
            parked,
        } = transition;
        if request != id {
            self.recovery_transition = Some(RecoveryTransition::Replace {
                request,
                target,
                parked,
            });
            return;
        }
        let asset_error = self.retiring_asset_error.take();
        #[cfg(windows)]
        let mut picked_scene_guard = None;
        #[cfg(windows)]
        let mut published_scene_guard = None;
        let mut next = match target {
            ReplacementTarget::Prepared(next) => next,
            ReplacementTarget::Document(document, recovered) => {
                let document = match *document {
                    OpenedScene::Published(sibling) => {
                        #[cfg(windows)]
                        {
                            published_scene_guard = Some(sibling.guard);
                        }
                        OpenedScene::Components(sibling.path, sibling.session)
                    }
                    document => document,
                };
                let mut next = self.prepare_document(document, None);
                next.reopen_recovery = recovered;
                Box::new(next)
            }
            ReplacementTarget::Picked(pin, document) => {
                let current = pin.check_source(self.component.as_deref());
                #[cfg(windows)]
                let result = current.and_then(|()| pin.pin_for_adoption()).map(|guard| {
                    picked_scene_guard = Some(guard);
                    self.prepare_document(*document, Some(&pin))
                });
                #[cfg(not(windows))]
                let result = current
                    .and_then(|()| pin.verify())
                    .map(|_| self.prepare_document(*document, Some(&pin)));
                match result {
                    Ok(next) => Box::new(next),
                    Err(error) => {
                        self.recovery.reschedule();
                        if let Some(component) = &mut self.component {
                            component.adopt_workspace(std::mem::replace(
                                &mut self.workspace,
                                Workspace::detached(),
                            ));
                            component.report_scene_open_error(error);
                        } else {
                            self.error = error;
                        }
                        return;
                    }
                }
            }
        };
        #[cfg(any(unix, windows))]
        {
            next.connection_incarnation = self.connection_incarnation.clone();
            next.ai_listen = self.ai_listen;
            next.ai_trust.consent = self.ai_trust.consent.clone();
            #[cfg(any(target_os = "linux", windows))]
            {
                next.ai_trust.sessions = std::mem::take(&mut self.ai_trust.sessions);
            }
            next.ai_trust.store.clone_from(&self.ai_trust.store);
            next.retired_connection_receipts =
                std::mem::take(&mut self.retired_connection_receipts);
        }
        next.workspace = std::mem::replace(&mut self.workspace, Workspace::detached());
        next.recovery = std::mem::replace(
            &mut self.recovery,
            crate::recovery_ui::RecoveryUi::disabled(),
        );
        if let Err(error) = result {
            next.recovery.set_warning(format!(
                "Previous recovery cleanup failed: {error}. Preserved entry remains in Recovery."
            ));
        }
        next.other_recovery = self.other_recovery.carry();
        next.gpu_workers = self.gpu_workers.clone();
        if let Some(component) = &mut next.component {
            component.attach_gpu_workers(&next.gpu_workers);
            component.adopt_workspace(std::mem::replace(
                &mut next.workspace,
                Workspace::detached(),
            ));
            component.set_metrics(self.metrics.clone());
            component.set_screen_color_renderer(self.render.clone());
            if let Some(previous) = &mut self.component {
                component.adopt_screen_color_cache(previous);
                #[cfg(any(target_os = "linux", windows))]
                component.adopt_render_sequence(previous);
            }
            component.set_game_metrics(
                self.render
                    .as_ref()
                    .and_then(|render| rot_render::view_metrics(render, rot_render::ViewKey::Game)),
            );
        }
        if let Some(error) = asset_error {
            if let Some(component) = &mut next.component {
                component.report_scene_open_error(error);
            } else if let Some(picker) = &mut next.project_picker {
                picker.report_error(error);
            }
        }
        *self = *next;
        // Workspace adoption resolves the scene and project paths.
        #[cfg(windows)]
        drop((picked_scene_guard, published_scene_guard));
        self.recovery.reset_document();
        if parked {
            self.recovery.retire();
        }
        if std::mem::take(&mut self.reopen_recovery) {
            self.recovery.show_picker();
        }
    }
}

struct Host {
    editor: SceneEditor,
    input: nonvisual::InputGate,
    #[cfg(any(unix, windows))]
    bridge: Option<crate::bridge::Bridge>,
}

impl Host {
    fn begin_component_close(&mut self, ctx: &egui::Context) {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(component) = &mut self.editor.component {
            component.cancel_build_for_retirement();
            // Play's extra game windows close with the editor.
            component.end_extra_players();
        }
        #[cfg(any(unix, windows))]
        self.disconnect_adapter();
        self.editor.recovery.open = false;
        self.editor.component_recovery_close = Some(self.editor.recovery.retire());
        self.editor.other_recovery.retire();
        self.editor.component_close_maintenance(ctx);
    }

    fn component_replacement_pending(&self) -> bool {
        matches!(
            self.editor.recovery_transition,
            Some(RecoveryTransition::Replace { .. })
        )
    }
}

impl eframe::App for Host {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // A hidden test window never has the desktop's focus, and the Game
        // view and shortcuts ignore input without it. An inspection build
        // started with ROT_EDITOR_DRIVEN_FOCUS counts as focused, so driven
        // events reach them.
        #[cfg(feature = "inspection")]
        if std::env::var_os("EGUI_INSPECTION").is_some()
            && std::env::var_os("ROT_EDITOR_DRIVEN_FOCUS").is_some()
        {
            raw.focused = true;
        }
        if let Some(component) = &mut self.editor.component {
            component.input_raw_focus(ctx, raw);
        }
        self.input.observe(raw, ctx);
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(component) = &mut self.editor.component {
            component.set_screen_color_context(ctx);
            component.poll_gamepad(ctx);
        }
        self.logic_tick(ctx);
        if let Some(component) = &mut self.editor.component {
            component.attach_input_window(frame, ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        rot_app::rot_set_clipboard_key_routing(ui.ctx(), false);
        if self.component_replacement_pending() || self.editor.component_recovery_close.is_some() {
            self.editor.close_finalization_ui(ui.ctx());
            return;
        }
        if self.editor.close_ready_to_exit {
            return;
        }
        if self.editor.component_recovery_worker.is_some() {
            self.editor.finish_recovered_component();
            self.editor.recovery_frame(ui.ctx());
            return;
        }
        #[cfg(any(unix, windows))]
        if self.editor.component.is_some() {
            self.native_connection_ui(ui);
            self.ai_prompt_ui(ui.ctx());
            self.editor.ai_apps_ui(ui.ctx());
            self.refresh_ai_status();
        }
        if let Some(component) = &mut self.editor.component {
            let frame_id = ui.ctx().cumulative_frame_nr();
            let cpu_usage = frame.info().cpu_usage;
            component.set_frame_cpu_seconds(cpu_usage);
            component.begin_profile_frame(frame_id, cpu_usage);
            let document = component.show(ui, &self.editor.ai_status, self.input.close_handled);
            component.advance_native_close_after_input(ui.ctx());
            #[cfg(any(unix, windows))]
            self.editor.ai_status.toast_ui(ui.ctx());
            let close = component.take_recovery_close();
            let to_hub = component.take_hub_request();
            if std::mem::take(&mut component.recovery_requested) {
                self.editor.recovery.show_picker();
            }
            #[cfg(any(unix, windows))]
            let revoke = std::mem::take(&mut component.revoke_ai_connection);
            #[cfg(any(unix, windows))]
            if std::mem::take(&mut component.request_connection) {
                self.editor.ai_connection_requested = true;
                ui.ctx().request_repaint();
            }
            if document.is_some() {
                self.editor.workspace = component.take_workspace();
            }
            #[cfg(any(unix, windows))]
            if revoke {
                self.disconnect_adapter();
            }
            if to_hub {
                self.editor.return_to_hub();
                ui.ctx().request_repaint();
            } else if close {
                self.begin_component_close(ui.ctx());
            } else if let Some(document) = document {
                self.input = Default::default();
                self.editor.open_document(document);
                ui.ctx().request_repaint();
            } else {
                self.editor.recovery_frame(ui.ctx());
                self.editor.apply_theme(ui.ctx());
                self.input.human_pending = false;
                if !self.editor.recovery.open && !self.component_replacement_pending() {
                    self.service_bridge(ui.ctx());
                    self.editor.recovery_maintenance(ui.ctx());
                }
                if let Some(component) = &mut self.editor.component {
                    component.arm_profile_frame(frame_id);
                    component.service_memory_snapshot(ui.ctx());
                }
            }
            if to_hub || close || self.editor.recovery.open || self.component_replacement_pending()
            {
                rot_app::rot_set_clipboard_key_routing(ui.ctx(), false);
            }
            return;
        }
        if let Some(mut picker) = self.editor.project_picker.take() {
            self.editor.apply_theme(ui.ctx());
            let other_modal_open = self.editor.recovery.open;
            #[cfg(unix)]
            let other_modal_open = other_modal_open || self.editor.ai_apps.open;
            let session = picker.show_startup(ui, &self.editor.workspace, other_modal_open);
            self.editor.workspace.style_chooser_ui(ui.ctx());
            self.editor.hub_requests(&mut picker, ui.ctx());
            if let Some(session) = session {
                self.editor.open_document(session);
            } else {
                self.editor.project_picker = Some(picker);
            }
            if self.editor.recovery.open && self.editor.project_picker.is_some() {
                self.editor.recovery_frame(ui.ctx());
            }
            self.input.human_pending = false;
            if self.editor.project_picker.is_none() {
                ui.ctx().request_repaint();
            }
        }
    }
}

enum Startup {
    Hub { request_new_project: bool },
    Scene(PathBuf, Box<ComponentSession>),
}

pub fn run_empty(request_new_project: bool) -> Result<(), String> {
    run_host(Startup::Hub {
        request_new_project,
    })
}

pub fn run(path: PathBuf) -> Result<(), String> {
    match OpenedScene::open(&path).map_err(|error| error.to_string())? {
        OpenedScene::Components(path, session) => run_host(Startup::Scene(path, session)),
        OpenedScene::Picked(..) | OpenedScene::Published(..) => {
            unreachable!("an explicit path does not use an editor handoff")
        }
    }
}

/// The editor windows' application id; popped-out panes share it.
fn editor_app_id() -> String {
    // Inspection-only isolation for an adapter-launched native child:
    // compositor exec rules do not follow an adapter's descendants.
    #[cfg(feature = "inspection")]
    if std::env::var_os("EGUI_INSPECTION").is_some() {
        if let Some(id) = std::env::var("EGUI_INSPECTION_APP_ID").ok().filter(|id| {
            id.starts_with("org.rot.editor.test-")
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        }) {
            return id;
        }
    }
    "org.rot.editor".into()
}

fn scene_native_options() -> eframe::NativeOptions {
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
    rot_render::configure_setup(&mut setup);
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280., 800.])
            .with_app_id(editor_app_id())
            .with_icon(rot_render::window_icon()),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            wgpu_setup: WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn run_host(startup: Startup) -> Result<(), String> {
    let workspace = Workspace::load();
    if matches!(
        startup,
        Startup::Hub {
            request_new_project: true
        }
    ) && !workspace.prefs.allow_ai_connections
    {
        project_picker::refuse_new_project_startup();
        return Ok(());
    }
    let picker = if let Startup::Hub {
        request_new_project,
    } = &startup
    {
        let Some(picker) = project_picker::ProjectPicker::startup(*request_new_project) else {
            return Ok(());
        };
        Some(picker)
    } else {
        None
    };
    let options = scene_native_options();
    eframe::run_native(
        "Rot Engine Editor",
        options,
        Box::new(move |cc| {
            crate::editor_theme::configure(&cc.egui_ctx);
            let metrics = cc.wgpu_render_state.as_ref().map(rot_render::install);
            if let Some(render) = cc.wgpu_render_state.as_ref() {
                eprintln!("Scene editor adapter: {:?}", render.adapter.get_info());
            }
            let mut editor = SceneEditor::shell(workspace, crate::recovery_ui::RecoveryUi::load());
            editor.metrics = metrics.clone();
            editor.render = cc.wgpu_render_state.clone();
            editor.ai_listen = true;
            editor.apply_theme(&cc.egui_ctx);
            match startup {
                Startup::Hub { .. } => editor.project_picker = picker,
                Startup::Scene(path, session) => {
                    let mut component =
                        Box::new(component_workspace::ComponentWorkspace::new(path, *session));
                    component.attach_gpu_workers(&editor.gpu_workers);
                    component.set_metrics(metrics);
                    component.set_screen_color_renderer(editor.render.clone());
                    component.set_game_metrics(editor.render.as_ref().and_then(|render| {
                        rot_render::view_metrics(render, rot_render::ViewKey::Game)
                    }));
                    component.adopt_workspace(std::mem::replace(
                        &mut editor.workspace,
                        Workspace::detached(),
                    ));
                    editor.component = Some(component);
                }
            }
            Ok(Box::new(Host {
                editor,
                input: Default::default(),
                #[cfg(any(unix, windows))]
                bridge: None,
            }))
        }),
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
fn copy_canopy_sample(source: &std::path::Path, target: &std::path::Path) -> std::io::Result<()> {
    use std::fs;

    fs::create_dir(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let destination = target.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if entry.file_name() != ".rot-cache" {
                copy_canopy_sample(&entry.path(), &destination)?;
            }
        } else if kind.is_file() {
            fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
}

/// Save a test scene as a project scene: its `actions` go to the folder's
/// `.rot-project.json` and the scene file is written without them.
#[cfg(test)]
fn save_scene_in_project(
    scene: &rot_scene::component_scene::ComponentScene,
    path: &std::path::Path,
) {
    if !scene.actions.is_empty() {
        rot_scene::input::write_project_actions(path.parent().unwrap(), &scene.actions).unwrap();
    }
    let mut scene = scene.clone();
    scene.actions.clear();
    scene.save_new(path).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::{component_scene::ComponentScene, Scene, Session};

    #[cfg(unix)]
    #[test]
    fn component_open_finishes_after_the_prior_listener_drains() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Title.scene.json");
        let destination = dir.path().join("Rail.scene.json");
        let session = |path: &std::path::Path, id| {
            let scene = Session::new(Scene::authored_empty(id)).unwrap();
            ComponentScene::from_legacy(&scene)
                .unwrap()
                .save_new(path)
                .unwrap();
            ComponentSession::open(path).unwrap()
        };
        let mut title = session(&source, "title");
        session(&destination, "rail");
        title
            .set_shadow_distance(title.revision(), Some(42.0))
            .unwrap();
        let prior_revision = title.revision();

        let ctx = egui::Context::default();
        let bridge = crate::bridge::Bridge::start(ctx.clone()).unwrap();
        let original = bridge.authority();
        let mut editor = SceneEditor::with_component_for_test(source.clone(), title);
        editor.connection_authority = Some(original.clone());
        let mut host = Host {
            editor,
            input: Default::default(),
            bridge: Some(bridge),
        };
        let directory = project_startup::ProjectDirectory::capture(dir.path()).unwrap();
        let rows = directory
            .scene_rows("Title.scene.json", &Default::default())
            .unwrap();
        let row = rows
            .iter()
            .find(|row| row.filename == "Rail.scene.json")
            .unwrap();
        let mut pin = directory.pin_scene(row);
        let document = pin.load(false).unwrap();
        host.editor
            .open_document(OpenedScene::Picked(pin, Box::new(document)));

        assert!(host.component_replacement_pending());
        assert_eq!(
            host.editor.component.as_ref().unwrap().ai_document(),
            (source.as_path(), "title", prior_revision)
        );
        assert!(original.draining());
        let deadline = Instant::now() + Duration::from_secs(3);
        while host.component_replacement_pending() {
            assert!(
                Instant::now() < deadline,
                "old listener and document boundary must finish"
            );
            host.logic_tick(&ctx);
            std::thread::sleep(Duration::from_millis(1));
        }

        assert_eq!(
            host.editor.component.as_ref().unwrap().ai_document(),
            (destination.as_path(), "rail", 0)
        );
        assert!(!original.live() && !original.draining());
        assert_eq!(
            ComponentSession::open(&source)
                .unwrap()
                .scene()
                .shadow_distance,
            None
        );
    }

    #[test]
    fn open_upgrades_legacy_scenes_in_place_and_fails_closed_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let legacy_path = dir.path().join("legacy.scene.json");
        let mut legacy = Session::new(Scene::demo()).unwrap();
        legacy.save(&legacy_path).unwrap();
        let expected = ComponentScene::from_legacy(&legacy).unwrap();

        let OpenedScene::Components(opened_path, upgraded) =
            OpenedScene::open(&legacy_path).unwrap()
        else {
            panic!("upgraded component scene")
        };
        assert_eq!(opened_path, legacy_path);
        assert_eq!(upgraded.scene(), &expected);
        let canonical_bytes = std::fs::read(&legacy_path).unwrap();
        assert_eq!(ComponentScene::open(&legacy_path).unwrap(), expected);

        let OpenedScene::Components(_, reopened) = OpenedScene::open(&legacy_path).unwrap() else {
            panic!("reopened v23 scene")
        };
        assert_eq!(reopened.scene(), &expected);
        assert_eq!(std::fs::read(&legacy_path).unwrap(), canonical_bytes);

        let future_path = dir.path().join("future.scene.json");
        let future_bytes = String::from_utf8(canonical_bytes)
            .unwrap()
            .replace("\"format_version\": 23", "\"format_version\": 24")
            .into_bytes();
        std::fs::write(&future_path, &future_bytes).unwrap();
        assert!(OpenedScene::open(&future_path).is_err());
        assert_eq!(std::fs::read(&future_path).unwrap(), future_bytes);

        let corrupt_path = dir.path().join("corrupt.scene.json");
        std::fs::write(&corrupt_path, b"{").unwrap();
        assert!(OpenedScene::open(&corrupt_path).is_err());
        assert_eq!(std::fs::read(&corrupt_path).unwrap(), b"{");
    }

    #[test]
    fn apply_theme_tracks_active_component_workspace_theme_and_scale() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Theme.scene.json");
        let legacy = Session::new(Scene::authored_empty("theme")).unwrap();
        ComponentScene::from_legacy(&legacy)
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor = SceneEditor::with_component_for_test(
            path.clone(),
            ComponentSession::open(&path).unwrap(),
        );
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        editor.apply_theme(&ctx);
        assert_eq!(
            crate::editor_theme::style(&ctx),
            crate::editor_theme::Style::Rot
        );
        assert_eq!(ctx.theme(), egui::Theme::Dark);
        assert!((ctx.zoom_factor() - 1.0).abs() < 1e-6);

        let component = editor.component.as_mut().unwrap();
        let mut workspace = component.take_workspace();
        workspace.prefs.style = Some(crate::editor_theme::Style::Plain);
        workspace.prefs.theme = crate::editor_theme::ThemeChoice::Light;
        workspace.prefs.scale = 1.25;
        component.adopt_workspace(workspace);
        editor.apply_theme(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        assert_eq!(
            crate::editor_theme::style(&ctx),
            crate::editor_theme::Style::Plain
        );
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!((ctx.zoom_factor() - 1.25).abs() < 1e-6);
    }
}

#[cfg(test)]
#[path = "scene_editor/walk_controller_test.rs"]
mod walk_controller_test;
