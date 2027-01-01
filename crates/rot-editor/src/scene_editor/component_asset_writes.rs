//! Deferred asset writes on the active v23 project's worker.
use super::component_sound_audition::SoundSettingsHistory;
use super::ComponentWorkspace;
use crate::bridge::{CommitLease, RequestLease};
#[cfg(any(target_os = "linux", windows))]
use crate::scene_editor::asset_commands;
use crate::scene_editor::{asset_inspection, project_assets::AssetWrite};
use crate::strings::Text;
use eframe::egui;
use rot_assets::{AssetMutation, AssetOutcome, AssetStateIdentity, SoundImportSettings};
use rot_scene::component_scene::ProjectPlayerEdit;
use serde_json::{json, Value};
use std::sync::mpsc::TryRecvError;

pub(super) struct PendingWrite {
    token: String,
    scene_revision: u64,
    catalog: AssetStateIdentity,
    worker: AssetWrite,
    phase: Phase,
    preference: Option<ImportPreference>,
    history: Option<ProjectPlayerEdit>,
    /// A new import while the project's import scripts are not allowed.
    scripts_off: bool,
    app: Option<String>,
}

enum ImportPreference {
    Texture,
    Sound { before: SoundImportSettings },
}

enum Phase {
    Preparing(Option<RequestLease>),
    Publishing(Option<CommitLease>),
}

#[cfg(target_os = "linux")]
pub(in crate::scene_editor) fn supported(op: &str) -> bool {
    matches!(
        op,
        "asset_import" | "asset_refresh" | "asset_texture_settings"
    )
}

/// A `terrain_create` request waiting for the asset worker to write and
/// import the file.
#[cfg(any(target_os = "linux", windows))]
pub(super) struct TerrainReply {
    token: String,
    commit: CommitLease,
    /// The asset and file a `terrain_sculpt` changed.
    pub(super) sculpted: Option<(String, std::path::PathBuf)>,
    /// The AI app that asked, named on its history step.
    pub(super) app: Option<String>,
}

/// The asset and stroke of a `terrain_sculpt` request: one brush at
/// `center`, or one per point of `stamps`, applied in order.
#[cfg(any(target_os = "linux", windows))]
pub(super) fn sculpt_request(
    args: &Value,
) -> Result<(String, Vec<rot_assets::TerrainBrush>), (String, String)> {
    let invalid = |message: &str| ("invalid_arguments".to_owned(), message.to_owned());
    const REQUIRED: [&str; 7] = [
        "expected_session_token",
        "expected_revision",
        "expected_asset_revision",
        "asset_id",
        "mode",
        "radius",
        "strength",
    ];
    const OPTIONAL: [&str; 7] = [
        "center", "stamps", "height", "layer", "noise", "stamp", "erosion",
    ];
    let map = args
        .as_object()
        .ok_or_else(|| invalid("Expected object arguments"))?;
    if REQUIRED.iter().any(|key| !map.contains_key(*key))
        || map
            .keys()
            .any(|key| !REQUIRED.contains(&key.as_str()) && !OPTIONAL.contains(&key.as_str()))
    {
        return Err(invalid("Unknown or missing argument"));
    }
    let number = |value: &Value| value.as_f64().map(|number| number as f32);
    let asset = map["asset_id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 128)
        .ok_or_else(|| invalid("asset_id must name a terrain mesh asset"))?;
    let mode = map["mode"]
        .as_str()
        .and_then(rot_assets::TerrainBrushMode::from_name)
        .ok_or_else(|| {
            invalid(
                "mode must be raise, lower, smooth, flatten, paint, hole, fill_hole, \
                 noise, stamp or erode",
            )
        })?;
    let mode = super::terrain_shape_request::shape_mode(mode, map)?;
    let mode = match (mode, map.get("layer")) {
        (rot_assets::TerrainBrushMode::Paint { .. }, layer) => {
            rot_assets::TerrainBrushMode::Paint {
                layer: match layer {
                    None => 0,
                    Some(value) => value
                        .as_u64()
                        .filter(|layer| *layer < u64::from(rot_assets::TerrainBrushMode::LAYERS))
                        .ok_or_else(|| invalid("layer must be 0 (the base) to 3"))?
                        as u8,
                },
            }
        }
        (_, Some(_)) => return Err(invalid("layer is only for mode paint")),
        (mode, None) => mode,
    };
    let point = |value: &Value| {
        value
            .as_array()
            .filter(|point| point.len() == 2)
            .and_then(|point| Some([number(&point[0])?, number(&point[1])?]))
    };
    let centers = match (map.get("center"), map.get("stamps")) {
        (Some(center), None) => vec![point(center)
            .ok_or_else(|| invalid("center must be [x, z] in the terrain's own space"))?],
        (None, Some(stamps)) => stamps
            .as_array()
            .filter(|stamps| (1..=rot_assets::MAX_TERRAIN_STROKE).contains(&stamps.len()))
            .and_then(|stamps| stamps.iter().map(point).collect::<Option<Vec<_>>>())
            .ok_or_else(|| {
                invalid("stamps must be 1 to 256 [x, z] centres in the terrain's own space")
            })?,
        _ => return Err(invalid("give either center or stamps")),
    };
    let height = match map.get("height") {
        Some(value) => number(value).ok_or_else(|| invalid("height must be a number"))?,
        None if mode == rot_assets::TerrainBrushMode::Flatten => {
            return Err(invalid("flatten needs a height"))
        }
        None => 0.0,
    };
    let radius = number(&map["radius"]).ok_or_else(|| invalid("radius must be a number"))?;
    let strength = number(&map["strength"]).ok_or_else(|| invalid("strength must be a number"))?;
    let brushes = centers
        .into_iter()
        .map(|center| rot_assets::TerrainBrush {
            mode,
            center,
            radius,
            strength,
            height,
        })
        .collect::<Vec<_>>();
    for brush in &brushes {
        brush
            .validate()
            .map_err(|error| invalid(&error.to_string()))?;
    }
    Ok((asset.to_owned(), brushes))
}

/// The image, if any, and settings of a `terrain_create` request.
#[cfg(any(target_os = "linux", windows))]
fn terrain_request(
    args: &Value,
) -> Result<
    (
        Option<std::path::PathBuf>,
        crate::scene_editor::project_assets::TerrainSettings,
    ),
    (String, String),
> {
    let invalid = |message: &str| ("invalid_arguments".to_owned(), message.to_owned());
    const REQUIRED: [&str; 3] = [
        "expected_session_token",
        "expected_revision",
        "expected_asset_revision",
    ];
    const OPTIONAL: [&str; 5] = ["image", "size", "height", "columns", "rows"];
    let map = args
        .as_object()
        .ok_or_else(|| invalid("Expected object arguments"))?;
    if REQUIRED.iter().any(|key| !map.contains_key(*key))
        || map
            .keys()
            .any(|key| !REQUIRED.contains(&key.as_str()) && !OPTIONAL.contains(&key.as_str()))
    {
        return Err(invalid("Unknown or missing argument"));
    }
    let image = map
        .get("image")
        .map(|image| {
            image
                .as_str()
                .filter(|image| {
                    image.starts_with("Assets/")
                        && rot_assets::AssetStore::project_source_limit(image).is_ok()
                        && matches!(
                            rot_assets::TextureSourceFormat::from_path(std::path::Path::new(image)),
                            Some(
                                rot_assets::TextureSourceFormat::Png
                                    | rot_assets::TextureSourceFormat::Jpeg
                                    | rot_assets::TextureSourceFormat::Tga
                            )
                        )
                })
                .map(std::path::PathBuf::from)
                .ok_or_else(|| invalid("image must be a PNG, JPEG or TGA path under Assets/"))
        })
        .transpose()?;
    let extent = |value: &Value| {
        value
            .as_f64()
            .map(|number| number as f32)
            .filter(|number| rot_assets::TERRAIN_EXTENT.contains(number))
    };
    let samples = |key: &str| match map.get(key) {
        None => Ok(None),
        Some(value) => value
            .as_u64()
            .map(|count| count as usize)
            .filter(|count| (2..=rot_assets::MAX_TERRAIN_SAMPLES).contains(count))
            .map(Some)
            .ok_or_else(|| invalid("columns and rows must be whole numbers in 2..=513")),
    };
    let size = match map.get("size") {
        None => None,
        Some(value) => Some(
            value
                .as_array()
                .filter(|sides| sides.len() == 2)
                .and_then(|sides| Some([extent(&sides[0])?, extent(&sides[1])?]))
                .ok_or_else(|| invalid("size must be [x, z] with each in 0.01..=10000"))?,
        ),
    };
    let height = match map.get("height") {
        None => None,
        Some(value) => {
            Some(extent(value).ok_or_else(|| invalid("height must be in 0.01..=10000"))?)
        }
    };
    Ok((
        image,
        crate::scene_editor::project_assets::TerrainSettings {
            size,
            height,
            columns: samples("columns")?,
            rows: samples("rows")?,
        },
    ))
}

impl ComponentWorkspace {
    #[cfg(target_os = "linux")]
    pub(in crate::scene_editor) fn dispatch_asset_write(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        if op == "asset_texture_settings" && asset_commands::changes_several(args) {
            self.dispatch_asset_batch(token, args, lease);
            return;
        }
        let result = (|| {
            let map = asset_commands::asset_arguments(op, args)?;
            let store = self.guarded_store(token, args)?;
            let mutation = asset_commands::asset_mutation(store, op, args, map)?;
            self.prepare_asset_write(
                mutation,
                asset_commands::named_settings(map),
                lease.deadline(),
            )
        })();
        match result {
            Ok(mut pending) => {
                pending.token = token.into();
                pending.app = lease.client_display_name();
                pending.phase = Phase::Preparing(Some(lease));
                self.ai_asset_write = Some(pending);
            }
            Err(failure) => {
                // A model the watcher already imported is ready to place:
                // name it so the client need not search the catalog.
                let existing = (op == "asset_import" && failure.0 == "asset_error")
                    .then(|| args["source"].as_str())
                    .flatten()
                    .and_then(|source| self.assets.as_ref()?.imported_model(source))
                    .map(|model| model.id.clone());
                let mut response = self.ai_response(token, Err(failure));
                if let Some(id) = existing {
                    response["error"]["model_id"] = json!(id);
                }
                lease.respond(response);
            }
        }
    }

    /// The project assets, when a request's guards name the open scene, its
    /// revision and the asset revision.
    #[cfg(target_os = "linux")]
    pub(super) fn guarded_store(
        &self,
        token: &str,
        args: &Value,
    ) -> Result<&rot_assets::AssetStore, (String, String)> {
        if args["expected_session_token"].as_str() != Some(token) {
            return Err((
                "stale_session".into(),
                "Inspect the open scene again.".into(),
            ));
        }
        let revision = asset_commands::decimal(&args["expected_revision"], "expected_revision")?;
        let asset_revision =
            asset_commands::decimal(&args["expected_asset_revision"], "expected_asset_revision")?;
        if revision != self.session.revision() {
            return Err((
                "stale_revision".into(),
                "Inspect the current scene revision again.".into(),
            ));
        }
        let store = self.assets.as_ref().ok_or_else(|| {
            (
                "assets_unavailable".to_owned(),
                "Wait for the project assets to load.".to_owned(),
            )
        })?;
        if asset_revision != store.revision() {
            return Err((
                "stale_asset_revision".into(),
                "Inspect the project assets again.".into(),
            ));
        }
        Ok(store)
    }

    /// The `.terrain` source behind a mesh asset.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn terrain_source(&self, asset: &str) -> Option<std::path::PathBuf> {
        self.assets
            .as_ref()?
            .asset_info(asset)
            .filter(|info| {
                info.kind == rot_assets::AssetKind::Mesh && info.source.ends_with(".terrain")
            })
            .map(|info| info.source.as_str().into())
    }

    /// `terrain_create`, `terrain_sculpt` and `terrain_settings`: queue the
    /// same asset job as the editor's own command and answer once the file has
    /// imported.
    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn dispatch_terrain_job(
        &mut self,
        token: &str,
        args: &Value,
        lease: RequestLease,
        op: &str,
    ) {
        use crate::scene_editor::project_assets::TerrainEdit;
        enum Asked {
            Create(TerrainEdit),
            Sculpt(String, super::terrain_shape_request::SculptRequest),
            Settings(String, super::terrain_settings_request::SettingsRequest),
        }
        let failed = |code: &str, message: &str| (code.to_owned(), message.to_owned());
        let prepared = (|| {
            let asked = match op {
                "terrain_sculpt" => {
                    let (asset, request) = super::terrain_shape_request::request(args)?;
                    Asked::Sculpt(asset, request)
                }
                "terrain_settings" => {
                    let (object, request) = super::terrain_settings_request::request(args)?;
                    Asked::Settings(object, request)
                }
                _ => {
                    let (image, settings) = terrain_request(args)?;
                    Asked::Create(TerrainEdit::Create { image, settings })
                }
            };
            if args["expected_session_token"].as_str() != Some(token) {
                return Err(failed("stale_session", "Inspect the open scene again."));
            }
            let revision =
                asset_commands::decimal(&args["expected_revision"], "expected_revision")?;
            let asset_revision = asset_commands::decimal(
                &args["expected_asset_revision"],
                "expected_asset_revision",
            )?;
            if revision != self.session.revision() {
                return Err(failed(
                    "stale_revision",
                    "Inspect the current scene revision again.",
                ));
            }
            if self.prefab_stage.is_some() {
                return Err(failed(
                    "prefab_stage_active",
                    Text::PrefabFinishStage.plain(),
                ));
            }
            let store = self.assets.as_ref().ok_or_else(|| {
                failed("assets_unavailable", "Wait for the project assets to load.")
            })?;
            if asset_revision != store.revision() {
                return Err(failed(
                    "stale_asset_revision",
                    "Inspect the project assets again.",
                ));
            }
            if self.asset_worker_busy()
                || self.ai_asset_write.is_some()
                || self.ai_visual_script_write.is_some()
                || self.terrain_reply.is_some()
            {
                return Err(failed("asset_busy", "An asset operation is running."));
            }
            if self.asset_watcher.is_none() {
                return Err(failed(
                    "assets_unavailable",
                    "Wait for the project assets to load.",
                ));
            }
            let catalog = store.state_identity();
            match asked {
                Asked::Create(edit) => Ok((edit, None, None, catalog)),
                Asked::Settings(object, request) => {
                    let (edit, changed, beside) = self.terrain_settings_job(object, request)?;
                    Ok((edit, changed, beside, catalog))
                }
                Asked::Sculpt(asset, request) => {
                    let source = self.terrain_source(&asset).ok_or_else(|| {
                        failed(
                            "invalid_arguments",
                            "asset_id must name a mesh asset made from a .terrain file",
                        )
                    })?;
                    let edit = request.edit(source.clone());
                    Ok((edit, Some((asset, source)), None, catalog))
                }
            }
        })();
        let (action, sculpted, beside, catalog) = match prepared {
            Ok(prepared) => prepared,
            Err(failure) => {
                lease.respond(self.ai_response(token, Err(failure)));
                return;
            }
        };
        let app = lease.client_display_name();
        // Writing the file is the publication; nothing is queued without it.
        let Ok(commit) = lease.try_commit() else {
            return;
        };
        let queued = self
            .asset_watcher
            .as_ref()
            .expect("checked above")
            .edit_terrain(action, catalog);
        match queued {
            Ok(reply) => {
                self.asset_import = Some(reply);
                self.asset_import_error = None;
                if beside.is_some() {
                    self.terrain_placement = Some(None);
                    self.terrain_beside = beside;
                }
                self.terrain_reply = Some(TerrainReply {
                    token: token.into(),
                    commit,
                    sculpted,
                    app,
                });
            }
            Err(error) => {
                commit.complete(self.ai_response(token, Err(failed("asset_error", &error))))
            }
        }
    }

    /// Answer a waiting `terrain_create`, `terrain_sculpt` or
    /// `terrain_settings` with the worker's result; `changed` is false when
    /// the file was already as asked. A terrain that was asked for beside
    /// another is placed first.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn finish_terrain_create(
        &mut self,
        errors: &[String],
        created: Option<(String, std::path::PathBuf)>,
        changed: bool,
    ) {
        let Some(TerrainReply {
            token,
            commit,
            sculpted,
            app,
        }) = self.terrain_reply.take()
        else {
            return;
        };
        let mut placed = None;
        if self.terrain_placement.is_some() {
            let revision = self.session.revision();
            self.place_created_terrain(created.clone());
            if self.session.revision() != revision {
                self.note_ai_edit(revision, Text::TerrainAddNeighbor, app);
                placed = self.selection.iter().next().cloned();
            } else if errors.is_empty() {
                let why = self.error.clone().unwrap_or_default();
                let reply = Err(("not_placed".to_owned(), why));
                commit.complete(self.ai_response(&token, reply));
                return;
            }
        }
        let reply = match (errors.first(), created.or(sculpted)) {
            (None, Some((id, source))) => {
                let mut answer = json!({
                    "asset_id": id,
                    "source": source.to_string_lossy(),
                    "changed": changed,
                    "asset_revision": self
                        .assets
                        .as_ref()
                        .map(|store| store.revision().to_string()),
                });
                if let Some(object) = placed {
                    answer["object_id"] = json!(object);
                }
                Ok(answer)
            }
            (Some(error), _) => Err(("asset_error".to_owned(), error.clone())),
            (None, None) => Err((
                "asset_error".to_owned(),
                "The terrain file was not written.".to_owned(),
            )),
        };
        commit.complete(self.ai_response(&token, reply));
    }

    pub(super) fn queue_texture_settings(
        &mut self,
        id: String,
        settings: rot_assets::TextureImportSettings,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        match self.prepare_asset_write(
            AssetMutation::SetTextureSettings { id, settings },
            Vec::new(),
            deadline,
        ) {
            Ok(pending) => {
                self.ai_asset_write = Some(pending);
                self.asset_import_error = None;
            }
            Err((_, message)) => self.asset_import_error = Some(message),
        }
    }

    pub(super) fn queue_sound_settings(&mut self, id: String, settings: SoundImportSettings) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        match self.prepare_asset_write(
            AssetMutation::SetSoundSettings { id, settings },
            Vec::new(),
            deadline,
        ) {
            Ok(pending) => {
                self.ai_asset_write = Some(pending);
                self.asset_import_error = None;
            }
            Err((_, message)) => self.asset_import_error = Some(message),
        }
    }

    fn prepare_asset_write(
        &self,
        mutation: AssetMutation,
        named: Vec<&'static str>,
        deadline: std::time::Instant,
    ) -> Result<PendingWrite, (String, String)> {
        let failed = |code: &str, message: &str| (code.to_owned(), message.to_owned());
        if self.prefab_stage.is_some() {
            return Err(failed(
                "prefab_stage_active",
                Text::PrefabFinishStage.plain(),
            ));
        }
        if self.ai_asset_write.is_some()
            || self.ai_visual_script_write.is_some()
            || self.asset_worker_busy()
        {
            return Err(failed("asset_busy", "An asset operation is running."));
        }
        if self.ai_transition_pending() || self.authored_edit_pending() {
            return Err(failed(
                "drafts_pending",
                "Finish the pending editor change first.",
            ));
        }
        let store = self
            .assets
            .as_ref()
            .ok_or_else(|| failed("assets_unavailable", "Wait for the project assets to load."))?;
        // Unchanged preferences and catalog-only sources still need confirmation.
        let (history, preference) = if let AssetMutation::SetSoundSettings { id, settings } =
            &mutation
        {
            if !self.input_action_editable() {
                return Err(failed("play_active", Text::AudioStopPlay.plain()));
            }
            let before = store
                .asset_info(id)
                .ok_or_else(|| failed("asset_error", "Sound asset is unavailable."))?;
            let history = if before.source.starts_with("Assets/") {
                SoundSettingsHistory::edit(before, *settings)
                    .map_err(|error| failed("asset_error", &error.to_string()))?
            } else {
                None
            };
            (
                history,
                Some(ImportPreference::Sound {
                    before: before.sound_settings(),
                }),
            )
        } else if let AssetMutation::SetTextureSettings { id, settings } = &mutation {
            if !self.input_action_editable() {
                return Err(failed("play_active", Text::TextureStopPlay.plain()));
            }
            let before = store
                .asset_info(id)
                .ok_or_else(|| failed("asset_error", "Texture asset is unavailable."))?;
            let history = if before.source.starts_with("Assets/") {
                super::component_texture_settings::TextureSettingsHistory::edit(before, *settings)
                    .map_err(|error| failed("asset_error", &error.to_string()))?
            } else {
                None
            };
            (history, Some(ImportPreference::Texture))
        } else {
            (None, None)
        };
        let scene_revision = self.session.revision();
        if history.is_some() {
            if scene_revision == u64::MAX {
                return Err(failed("asset_error", "The scene revision is exhausted."));
            }
            self.session
                .scene()
                .validate()
                .map_err(|error| failed("asset_error", &error.to_string()))?;
        }
        let request = store
            .request_at(store.revision(), mutation)
            .map_err(|error| failed("asset_error", &error.to_string()))?;
        let watcher = self.asset_watcher.as_ref().ok_or_else(|| {
            failed(
                "assets_unavailable",
                "The project asset worker is unavailable.",
            )
        })?;
        // Said in the reply: the app cannot allow the scripts itself.
        let scripts_off = request.is_new_import()
            && self.has_import_scripts()
            && self.allowed_import_scripts().is_empty();
        let worker = watcher
            .write_asset(request, named, deadline)
            .map_err(|error| failed("asset_busy", &error))?;
        Ok(PendingWrite {
            token: String::new(),
            scene_revision,
            catalog: store.state_identity(),
            worker,
            phase: Phase::Preparing(None),
            preference,
            history,
            scripts_off,
            app: None,
        })
    }

    pub(in crate::scene_editor) fn poll_asset_write(&mut self, ctx: &egui::Context, paused: bool) {
        let Some(mut pending) = self.ai_asset_write.take() else {
            return;
        };
        // Snapshots are sent before completion. Take the most recent one
        // before checking an admission token or returning an accepted write.
        self.poll_assets(ctx);
        match pending.phase {
            Phase::Preparing(lease) => {
                if lease.as_ref().is_some_and(RequestLease::is_expired) {
                    return;
                }
                let transition_pending = if lease.is_some() {
                    self.remote_publication_blocked()
                } else {
                    self.ai_transition_pending()
                };
                let refusal = if paused && lease.is_some() {
                    Some(("ai_paused", "The creator paused AI edits."))
                } else if self.session.revision() != pending.scene_revision {
                    Some((
                        "stale_revision",
                        "The scene changed during asset preparation.",
                    ))
                } else if transition_pending
                    || self.authored_edit_pending()
                    || (pending.history.is_some() && self.runtime.in_play_mode())
                {
                    Some(("drafts_pending", "Finish the pending editor change first."))
                } else if self
                    .assets
                    .as_ref()
                    .is_none_or(|store| !store.matches_identity(&pending.catalog))
                {
                    Some((
                        "stale_asset_revision",
                        "The project assets changed during preparation.",
                    ))
                } else {
                    None
                };
                if let Some((code, message)) = refusal {
                    self.asset_prepare_failure(
                        &pending.token,
                        lease,
                        (code.into(), message.into()),
                    );
                    return;
                }
                match pending.worker.prepared.try_recv() {
                    Ok(()) => {
                        let commit = match lease {
                            Some(lease) => match lease.try_commit() {
                                Ok(commit) => Some(commit),
                                Err(_) => return,
                            },
                            None => None,
                        };
                        if pending.worker.publish.try_send(()).is_ok() {
                            pending.phase = Phase::Publishing(commit);
                            self.ai_asset_write = Some(pending);
                            ctx.request_repaint();
                        } else {
                            self.asset_publish_reply(&pending.token, commit, Err(worker_stopped()));
                        }
                    }
                    Err(TryRecvError::Empty) => {
                        pending.phase = Phase::Preparing(lease);
                        self.ai_asset_write = Some(pending);
                    }
                    Err(TryRecvError::Disconnected) => match pending.worker.result.try_recv() {
                        Ok(Err(message)) => self.asset_prepare_failure(
                            &pending.token,
                            lease,
                            ("asset_error".into(), message),
                        ),
                        Err(TryRecvError::Empty) => {
                            pending.phase = Phase::Preparing(lease);
                            self.ai_asset_write = Some(pending);
                        }
                        _ => self.asset_prepare_failure(&pending.token, lease, worker_stopped()),
                    },
                }
            }
            Phase::Publishing(commit) => match pending.worker.result.try_recv() {
                Ok(outcome) => {
                    self.poll_assets(ctx);
                    let reply = outcome
                        .map_err(|message| ("asset_error".into(), message))
                        .and_then(|published| {
                            let outcome = if let Some(preference) = pending.preference {
                                self.accepted_settings(
                                    &published.outcome,
                                    preference,
                                    pending.history.is_some(),
                                )?
                            } else {
                                published.outcome
                            };
                            if let Some(history) = pending.history.take() {
                                self.session
                                    .edit_project_player(
                                        pending.scene_revision,
                                        Text::AssetImportSettings.plain(),
                                        history,
                                        || Ok(()),
                                    )
                                    .map_err(|error| ("asset_error".into(), error.to_string()))?;
                                if commit.is_some() {
                                    self.note_ai_edit(
                                        pending.scene_revision,
                                        Text::AssetImportSettings,
                                        pending.app.take(),
                                    );
                                }
                            }
                            let revision = self
                                .assets
                                .as_ref()
                                .map_or(0, rot_assets::AssetStore::revision);
                            let mut info = json!({"asset_revision":revision.to_string()});
                            if let Some(warning) = published.warning {
                                info["warning"] = json!(warning);
                            }
                            if let Some(settings) = published.script_settings {
                                info["script_settings"] = json!(settings);
                            } else if pending.scripts_off {
                                info["import_scripts"] = json!("not_allowed");
                            }
                            match outcome {
                                AssetOutcome::Asset(asset) => info["asset"] = json!(asset),
                                AssetOutcome::Model(model) => {
                                    info["model"] = asset_inspection::model_summary(&model)
                                }
                            }
                            Ok(info)
                        });
                    self.asset_publish_reply(&pending.token, commit, reply);
                }
                Err(TryRecvError::Empty) => {
                    pending.phase = Phase::Publishing(commit);
                    self.ai_asset_write = Some(pending);
                }
                Err(TryRecvError::Disconnected) => {
                    self.asset_publish_reply(&pending.token, commit, Err(worker_stopped()));
                }
            },
        }
    }

    // The watcher can deliver a newer snapshot before we receive the reply.
    // New image or sound bytes can keep the same preference and its Undo.
    fn accepted_settings(
        &self,
        outcome: &AssetOutcome,
        preference: ImportPreference,
        undo: bool,
    ) -> Result<AssetOutcome, (String, String)> {
        let conflict = |message: &str| ("stale_asset_revision".into(), message.to_owned());
        let changed = || {
            conflict("Could not confirm the import settings. Refresh Assets and check the current settings before retrying.")
        };
        let written = outcome.as_asset().ok_or_else(changed)?;
        let store = self.assets.as_ref().ok_or_else(changed)?;
        let current = store.asset_info(&written.id).ok_or_else(changed)?;
        // Invalid metadata can leave the last good asset in the store. The
        // browser also knows which interpretation has an import diagnostic.
        if self
            .asset_browser
            .registered_status(&written.id, &written.source)
            != Some(&rot_assets::AssetStatus::Ready)
            || current.status != rot_assets::AssetStatus::Ready
            || current.source != written.source
            || current.kind != written.kind
            || current.texture_role != written.texture_role
            || current.texture_settings != written.texture_settings
            || current.sound_settings() != written.sound_settings()
        {
            return Err(changed());
        }
        if let ImportPreference::Sound { before } = preference {
            // Two imports of a sound cannot use the same delivery settings.
            let reserved = self
                .asset_browser
                .issues
                .get(&current.source)
                .is_some_and(|issue| issue.reserved_sound_settings.contains(&before));
            if undo
                && (reserved
                    || store.infos().any(|other| {
                        other.id != current.id
                            && other.source == current.source
                            && other.sound_settings() == before
                    }))
            {
                return Err(conflict("Another import uses the previous sound settings. Rot cannot add Undo for this change. Refresh Assets and check both imports."));
            }
        }
        Ok(AssetOutcome::Asset(current.clone()))
    }

    fn asset_prepare_failure(
        &mut self,
        token: &str,
        lease: Option<RequestLease>,
        failure: (String, String),
    ) {
        if let Some(lease) = lease {
            lease.respond(self.ai_response(token, Err(failure)));
        } else {
            self.asset_import_error = Some(failure.1);
        }
    }

    fn asset_publish_reply(
        &mut self,
        token: &str,
        commit: Option<CommitLease>,
        reply: Result<Value, (String, String)>,
    ) {
        if let Some(commit) = commit {
            commit.complete(self.ai_response(token, reply));
        } else {
            self.asset_import_error = reply.err().map(|(_, message)| message);
        }
    }

    pub(super) fn sound_settings_busy(&self) -> bool {
        self.ai_asset_write.is_some() || self.asset_batch.is_some()
    }

    pub(super) fn asset_publish_pending(&self) -> bool {
        // An editor script must not publish a new path reference while
        // the asset worker is checking or moving a source.
        #[cfg(any(target_os = "linux", windows))]
        if self.asset_move.is_some() {
            return true;
        }
        #[cfg(windows)]
        if self.material_create_publishing() {
            return true;
        }
        if self.script_review_publishing() || self.script_create_publishing() {
            return true;
        }
        self.ai_visual_script_write.is_some()
            || self
                .probe_bake
                .as_ref()
                .is_some_and(super::probe_bake::ProbeBake::publishing)
            || self
                .lighting_bake
                .as_ref()
                .is_some_and(super::lighting_bake::LightingBake::publishing)
            || self
                .ai_asset_write
                .as_ref()
                .is_some_and(|pending| matches!(pending.phase, Phase::Publishing(_)))
            || self
                .ai_music
                .as_ref()
                .is_some_and(super::music_mcp::Pending::publishing)
    }
}

fn worker_stopped() -> (String, String) {
    (
        "assets_unavailable".into(),
        "The asset worker stopped.".into(),
    )
}

#[cfg(test)]
#[path = "asset_receipt_tests.rs"]
mod receipt_tests;

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::workspace::Action;
    use rot_scene::{
        component_scene::{ComponentScene, ComponentSession, HistoryOrigin},
        Scene, Session,
    };
    use std::{
        fs,
        time::{Duration, Instant},
    };

    #[test]
    fn native_close_with_queued_text_refuses_prepared_assets_but_delivers_committed_receipts() {
        use crate::scene_editor::{Host, SceneEditor};

        for committed in [false, true] {
            let project = tempfile::tempdir().unwrap();
            let path = project.path().join("scene.json");
            ComponentScene::from_legacy(&Session::new(Scene::empty("asset-close")).unwrap())
                .unwrap()
                .save_new(&path)
                .unwrap();
            fs::write(
                project.path().join("Triangle.obj"),
                "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
            )
            .unwrap();
            let mut host = Host {
                editor: SceneEditor::with_component_for_test(
                    path.clone(),
                    ComponentSession::open(&path).unwrap(),
                ),
                input: Default::default(),
                bridge: None,
            };
            let ctx = egui::Context::default();
            let deadline = Instant::now() + Duration::from_secs(10);
            let component = host.editor.component.as_mut().unwrap();
            while component.assets_loading() {
                assert!(Instant::now() < deadline);
                component.poll_assets(&ctx);
                std::thread::sleep(Duration::from_millis(1));
            }
            let args = json!({
                "expected_session_token": "token",
                "expected_revision": component.session.revision().to_string(),
                "expected_asset_revision": component.assets.as_ref().unwrap().revision().to_string(),
                "asset_id": "triangle",
                "source": "Triangle.obj",
            });
            let (lease, mut reply, authority) = crate::bridge::owned_test_lease(deadline);
            component.dispatch_asset_write("token", "asset_import", &args, lease);
            let prepared = &mut component.ai_asset_write.as_mut().unwrap().worker.prepared;
            prepared.recv_timeout(Duration::from_secs(5)).unwrap();
            let (send, replay) = std::sync::mpsc::sync_channel(1);
            send.send(()).unwrap();
            *prepared = replay;
            if committed {
                component.poll_asset_write(&ctx, false);
                assert!(component.asset_publish_pending());
            }
            let mut raw = egui::RawInput {
                focused: false,
                events: vec![egui::Event::Text("Queued local edit".into())],
                ..Default::default()
            };
            let viewport = raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
            viewport.minimized = Some(true);
            viewport.events.push(egui::ViewportEvent::Close);
            eframe::App::raw_input_hook(&mut host, &ctx, &mut raw);
            let output = ctx.run_logic(&raw, |ctx| host.logic_tick(ctx));
            assert!(output.viewport_commands[&egui::ViewportId::ROOT]
                .contains(&egui::ViewportCommand::CancelClose));
            assert!(authority.live(), "the fence should not revoke the caller");
            let terminal = loop {
                if let Some(terminal) = reply() {
                    break terminal;
                }
                assert!(Instant::now() < deadline, "the request never answered");
                host.logic_tick(&ctx);
                std::thread::sleep(Duration::from_millis(1));
            };

            assert_eq!(terminal["ok"], committed, "{terminal}");
            assert_eq!(
                project.path().join("Triangle.obj.rotmeta").exists(),
                committed
            );
            assert!(!host.editor.close_ready_to_exit);
            if committed {
                assert_eq!(terminal["result"]["asset"]["id"], "triangle");
            } else {
                assert_eq!(terminal["error"]["code"], "drafts_pending");
            }
        }
    }

    #[test]
    fn retiring_the_host_cancels_preparation_and_finishes_authorized_publication() {
        use crate::bridge::tests::{approved, frame};
        use crate::scene_editor::{Host, OpenedScene, SceneEditor};

        for (close, authorized) in [(false, false), (false, true), (true, false), (true, true)] {
            let old = tempfile::tempdir().unwrap();
            let next = tempfile::tempdir().unwrap();
            let source = old.path().join("scene.json");
            let destination = next.path().join("scene.json");
            for (path, id) in [(&source, "source"), (&destination, "destination")] {
                ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap())
                    .unwrap()
                    .save_new(path)
                    .unwrap();
            }
            fs::write(
                old.path().join("Triangle.obj"),
                "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
            )
            .unwrap();
            let ctx = egui::Context::default();
            let mut host = Host {
                editor: SceneEditor::with_component_for_test(
                    source.clone(),
                    ComponentSession::open(&source).unwrap(),
                ),
                input: Default::default(),
                bridge: None,
            };
            host.connect_adapter(&ctx).unwrap();
            let (mut client, binding) = approved(host.bridge.as_ref().unwrap());
            let nonce = host.editor.connection_incarnation.clone();
            let token = host.editor.scene_guard_token(&nonce);
            let deadline = Instant::now() + Duration::from_secs(5);
            let workspace = host.editor.component.as_mut().unwrap();
            while workspace.assets_loading() {
                assert!(Instant::now() < deadline);
                workspace.poll_assets(&ctx);
                std::thread::sleep(Duration::from_millis(1));
            }
            let request = frame(
                &binding,
                "asset_import",
                json!({
                    "expected_session_token": token,
                    "expected_revision": workspace.session.revision().to_string(),
                    "expected_asset_revision": workspace.assets.as_ref().unwrap().revision().to_string(),
                    "asset_id": "triangle",
                    "source": "Triangle.obj",
                }),
            );
            crate::connection::send(&mut client, &request).unwrap();
            assert_eq!(
                host.bridge
                    .as_mut()
                    .unwrap()
                    .wait_for_request(deadline)
                    .as_deref(),
                Some("asset_import")
            );
            host.service_bridge(&ctx);
            let workspace = host.editor.component.as_mut().unwrap();
            assert!(
                workspace.ai_asset_write.is_some(),
                "request never reached preparation"
            );
            if authorized {
                while !workspace.asset_publish_pending() {
                    assert!(Instant::now() < deadline);
                    workspace.poll_asset_write(&ctx, false);
                    assert!(
                        workspace.ai_asset_write.is_some(),
                        "request refused before publication"
                    );
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            if close {
                host.disconnect_adapter();
                host.editor.component_recovery_close = Some(host.editor.recovery.retire());
                host.editor.component_close_maintenance(&ctx);
                assert!(!host.editor.close_ready_to_exit);
            } else {
                host.editor
                    .open_document(OpenedScene::open(&destination).unwrap());
                assert!(host.component_replacement_pending());
            }
            assert!(host.editor.connection_draining());
            while host.bridge.is_some()
                || host.component_replacement_pending()
                || (close && !host.editor.close_ready_to_exit)
            {
                assert!(
                    Instant::now() < deadline,
                    "old workspace failed to drain (close={close}, authorized={authorized})"
                );
                host.logic_tick(&ctx);
                std::thread::sleep(Duration::from_millis(1));
            }
            let receipts = host.terminal_connection_receipts();
            assert_eq!(
                receipts.len(),
                usize::from(authorized),
                "close={close}, authorized={authorized}, receipts={receipts:?}, published={}",
                old.path().join("Triangle.obj.rotmeta").exists()
            );
            if authorized {
                assert_eq!(
                    receipts[0]["result"]["asset"]["id"], "triangle",
                    "{receipts:?}"
                );
            }
            assert_eq!(old.path().join("Triangle.obj.rotmeta").exists(), authorized);
            assert!(!next.path().join("Triangle.obj.rotmeta").exists());
            assert_eq!(
                host.editor.component.as_ref().unwrap().ai_document().0,
                if close {
                    source.as_path()
                } else {
                    destination.as_path()
                }
            );
        }
    }

    #[test]
    fn terrain_create_writes_imports_and_answers_with_the_new_mesh() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("terrain")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        fs::create_dir(root.join("Assets")).unwrap();
        // A 4 by 3 colour image whose red rises from left to right.
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 4, 3);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            let row = [0, 9, 9, 85, 9, 9, 170, 9, 9, 255, 9, 9];
            writer.write_image_data(&row.repeat(3)).unwrap();
        }
        fs::write(root.join("Assets/Hills.png"), &png).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let limit = || Instant::now() + Duration::from_secs(10);
        let deadline = limit();
        while editor.assets_loading() {
            assert!(Instant::now() < deadline, "assets never loaded");
            editor.poll_assets(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        let call = |editor: &mut ComponentWorkspace, edit: &dyn Fn(&mut Value)| {
            let mut args = json!({
                "expected_session_token":"test-token",
                "expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string(),
                "image":"Assets/Hills.png",
            });
            edit(&mut args);
            let (lease, mut reply, _authority) =
                crate::bridge::owned_test_lease_from_app(limit(), Some("codex-mcp-client"));
            editor.dispatch_terrain_job("test-token", &args, lease, "terrain_create");
            let deadline = limit();
            loop {
                if let Some(answer) = reply() {
                    break answer;
                }
                assert!(Instant::now() < deadline, "terrain_create never answered");
                editor.asset_import_frame(&ctx, false);
                editor.poll_assets(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let terrains = || {
            let mut found: Vec<_> = fs::read_dir(root.join("Assets"))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .filter(|name| name.ends_with(".terrain"))
                .collect();
            found.sort();
            found
        };

        // Every refusal answers without writing a file.
        for (edit, code) in [
            (
                Box::new(|args: &mut Value| args["expected_session_token"] = json!("old"))
                    as Box<dyn Fn(&mut Value)>,
                "stale_session",
            ),
            (
                Box::new(|args: &mut Value| args["expected_revision"] = json!("99")),
                "stale_revision",
            ),
            (
                Box::new(|args: &mut Value| args["expected_asset_revision"] = json!("99")),
                "stale_asset_revision",
            ),
            (
                Box::new(|args: &mut Value| args["image"] = json!("Assets/Missing.png")),
                "asset_error",
            ),
            (
                Box::new(|args: &mut Value| args["image"] = json!("Other/Hills.png")),
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["image"] = json!("Assets/../Hills.png")),
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["image"] = json!("Assets/Hills.obj")),
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["size"] = json!([0, 8])),
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["size"] = json!([8])),
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["height"] = json!(1.0e9)),
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["columns"] = json!(1)),
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["rows"] = json!(514)),
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["rows"] = json!(2.5)),
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["sculpt"] = json!(true)),
                "invalid_arguments",
            ),
        ] {
            let answer = call(&mut editor, edit.as_ref());
            assert_eq!(answer["ok"], false, "{answer}");
            assert_eq!(answer["error"]["code"], code, "{answer}");
            assert!(terrains().is_empty(), "{code} wrote {:?}", terrains());
        }

        let made = call(&mut editor, &|args| {
            args["size"] = json!([32, 16]);
            args["height"] = json!(5);
            args["columns"] = json!(5);
            args["rows"] = json!(4);
        });
        assert_eq!(made["ok"], true, "{made}");
        let result = &made["result"];
        assert_eq!(result["source"], "Assets/Hills.terrain", "{made}");
        assert_eq!(terrains(), ["Hills.terrain"]);
        let terrain =
            rot_assets::Terrain::parse(&fs::read(root.join("Assets/Hills.terrain")).unwrap())
                .unwrap();
        assert_eq!(
            (terrain.size, terrain.height, terrain.columns, terrain.rows),
            ([32.0, 16.0], 5.0, 5, 4)
        );
        assert_eq!(terrain.heights[..5], [0, 16384, 32768, 49151, 65535]);
        let store = editor.assets.as_ref().unwrap();
        let id = result["asset_id"].as_str().unwrap();
        let info = store.asset_info(id).expect("the reply's asset exists");
        assert_eq!(
            (info.kind, &info.status, info.source.as_str()),
            (
                rot_assets::AssetKind::Mesh,
                &rot_assets::AssetStatus::Ready,
                "Assets/Hills.terrain"
            )
        );
        assert_eq!(store.mesh_snapshots()[id].vertices.len(), 20);
        assert_eq!(result["asset_revision"], store.revision().to_string());
        assert_eq!(editor.session.revision(), 0, "the scene is untouched");

        // The asset can be placed at once with the revision the reply gave.
        let created = editor.ai_command(
            "test-token",
            "scene_create",
            &json!({
                "expected_session_token":"test-token",
                "expected_revision":editor.session.revision().to_string(),
                "object_id":"ground", "name":"Ground",
            }),
        );
        assert_eq!(created["ok"], true, "{created}");
        let object = "ground";
        let placed = editor.ai_command(
            "test-token",
            "scene_mesh",
            &json!({
                "expected_session_token":"test-token",
                "expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":result["asset_revision"],
                "object_id":object, "asset_id":id,
            }),
        );
        assert_eq!(placed["ok"], true, "{placed}");

        // A second request refuses to overwrite the file.
        let again = call(&mut editor, &|_| {});
        assert_eq!(again["ok"], false, "{again}");
        assert_eq!(again["error"]["code"], "asset_error", "{again}");
        assert!(
            again["error"]["message"]
                .as_str()
                .unwrap()
                .contains("already exists"),
            "{again}"
        );
        assert_eq!(
            rot_assets::Terrain::parse(&fs::read(root.join("Assets/Hills.terrain")).unwrap())
                .unwrap(),
            terrain
        );

        // terrain_sculpt lowers the high corner; the object's mesh follows.
        let sculpt = |editor: &mut ComponentWorkspace, edit: &dyn Fn(&mut Value)| {
            let mut args = json!({
                "expected_session_token":"test-token",
                "expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string(),
                "asset_id":id, "mode":"lower", "center":[16, -8], "radius":4, "strength":2,
            });
            edit(&mut args);
            let (lease, mut reply, _authority) =
                crate::bridge::owned_test_lease_from_app(limit(), Some("codex-mcp-client"));
            editor.dispatch_terrain_job("test-token", &args, lease, "terrain_sculpt");
            let deadline = limit();
            loop {
                if let Some(answer) = reply() {
                    break answer;
                }
                assert!(Instant::now() < deadline, "terrain_sculpt never answered");
                editor.asset_import_frame(&ctx, false);
                editor.poll_assets(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let file = || fs::read(root.join("Assets/Hills.terrain")).unwrap();
        let before = file();
        for (edit, code) in [
            (
                Box::new(|args: &mut Value| args["asset_id"] = json!("nothing"))
                    as Box<dyn Fn(&mut Value)>,
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["mode"] = json!("dig")),
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["mode"] = json!("flatten")),
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["strength"] = json!(0)),
                "invalid_arguments",
            ),
            (
                Box::new(|args: &mut Value| args["expected_asset_revision"] = json!("99")),
                "stale_asset_revision",
            ),
            (
                Box::new(|args: &mut Value| args["center"] = json!([500, 0])),
                "asset_error",
            ),
        ] {
            let refused = sculpt(&mut editor, &*edit);
            assert_eq!(refused["ok"], false, "{code}: {refused}");
            assert_eq!(refused["error"]["code"], code, "{refused}");
            assert_eq!(file(), before, "{code} changed the file");
        }
        let lowered = sculpt(&mut editor, &|_| {});
        assert_eq!(lowered["ok"], true, "{lowered}");
        assert_eq!(lowered["result"]["asset_id"], id, "{lowered}");
        assert_eq!(lowered["result"]["source"], "Assets/Hills.terrain");
        let store = editor.assets.as_ref().unwrap();
        assert_eq!(
            lowered["result"]["asset_revision"],
            store.revision().to_string()
        );
        let after = rot_assets::Terrain::parse(&file()).unwrap();
        assert!(
            (after.height_at(4, 0) - 3.0).abs() < 1e-3,
            "{}",
            after.height_at(4, 0)
        );
        let changed = (0..20)
            .filter(|&i| after.heights[i] != terrain.heights[i])
            .count();
        assert_eq!(changed, 1, "only the sample under the brush moved");
        let corner = store.mesh_snapshots()[id].vertices[4].position;
        assert!((corner[1] - 3.0).abs() < 1e-3, "{corner:?}");

        // terrain_sculpt paints layer 2 onto that one sample; the heights stay.
        let lowered_bytes = file();
        for (edit, what) in [
            (
                Box::new(|args: &mut Value| args["layer"] = json!(1)) as Box<dyn Fn(&mut Value)>,
                "a layer for lower",
            ),
            (
                Box::new(|args: &mut Value| {
                    args["mode"] = json!("paint");
                    args["strength"] = json!(1);
                    args["layer"] = json!(4);
                }),
                "layer 4",
            ),
        ] {
            let refused = sculpt(&mut editor, &*edit);
            assert_eq!(
                refused["error"]["code"], "invalid_arguments",
                "{what}: {refused}"
            );
            assert_eq!(file(), lowered_bytes, "{what} changed the file");
        }
        let painted = sculpt(&mut editor, &|args| {
            args["mode"] = json!("paint");
            args["strength"] = json!(1);
            args["layer"] = json!(2);
        });
        assert_eq!(painted["ok"], true, "{painted}");
        let layered = rot_assets::Terrain::parse(&file()).unwrap();
        assert_eq!(layered.heights, after.heights);
        let weights = layered.weights.expect("the file now holds weights");
        assert_eq!(weights[4], [0, 255, 0]);
        assert!(
            weights
                .iter()
                .enumerate()
                .all(|(index, share)| index == 4 || *share == [0; 3]),
            "{weights:?}"
        );
        let store = editor.assets.as_ref().unwrap();
        let colors = store.mesh_snapshots()[id].colors.clone().expect("colours");
        assert_eq!(colors[4], [0, u16::MAX, 0, u16::MAX]);
    }

    #[test]
    fn terrain_sculpt_stamps_make_one_stroke_and_refuse_center_beside_them() {
        let base = json!({
            "expected_session_token":"t", "expected_revision":"0",
            "expected_asset_revision":"0", "asset_id":"hills", "mode":"raise",
            "radius":4, "strength":2,
        });
        let with = |edit: &dyn Fn(&mut Value)| {
            let mut args = base.clone();
            edit(&mut args);
            sculpt_request(&args)
        };
        // One center is a stroke of one stamp, as before.
        let (asset, one) = with(&|args| args["center"] = json!([1, 2])).unwrap();
        assert_eq!(asset, "hills");
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].center, [1.0, 2.0]);
        // stamps share every other brush field and keep their order.
        let (_, stroke) = with(&|args| {
            args["mode"] = json!("paint");
            args["strength"] = json!(0.5);
            args["layer"] = json!(2);
            args["stamps"] = json!([[0, 0], [1.5, -2], [3, 0]]);
        })
        .unwrap();
        assert_eq!(
            stroke.iter().map(|brush| brush.center).collect::<Vec<_>>(),
            [[0.0, 0.0], [1.5, -2.0], [3.0, 0.0]]
        );
        assert!(stroke.iter().all(|brush| brush.mode
            == rot_assets::TerrainBrushMode::Paint { layer: 2 }
            && brush.radius == 4.0
            && brush.strength == 0.5));
        let full = vec![json!([0, 0]); rot_assets::MAX_TERRAIN_STROKE];
        assert_eq!(
            with(&|args| args["stamps"] = json!(full)).unwrap().1.len(),
            256
        );
        for (edit, what) in [
            (
                Box::new(|args: &mut Value| {
                    args["center"] = json!([0, 0]);
                    args["stamps"] = json!([[0, 0]]);
                }) as Box<dyn Fn(&mut Value)>,
                "center and stamps",
            ),
            (Box::new(|_: &mut Value| {}), "neither center nor stamps"),
            (
                Box::new(|args: &mut Value| args["stamps"] = json!([])),
                "no stamps",
            ),
            (
                Box::new(|args: &mut Value| {
                    args["stamps"] = json!(vec![json!([0, 0]); 257]);
                }),
                "257 stamps",
            ),
            (
                Box::new(|args: &mut Value| args["stamps"] = json!([[0, 0], [1]])),
                "a short point",
            ),
            (
                Box::new(|args: &mut Value| args["stamps"] = json!([[0, "1"]])),
                "a text coordinate",
            ),
            (
                Box::new(|args: &mut Value| args["stamps"] = json!([0, 1])),
                "a bare point",
            ),
        ] {
            let refused = with(&*edit).expect_err(what);
            assert_eq!(refused.0, "invalid_arguments", "{what}: {refused:?}");
        }
    }

    #[test]
    fn native_and_approved_sound_edits_share_chronological_undo() {
        use rot_assets::{SoundEncoding, SoundLoadType};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("sound-edits")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        fs::create_dir(root.join("Assets")).unwrap();
        fs::write(
            root.join("Assets/beep.wav"),
            b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0@\x1f\0\0\x80>\0\0\x02\0\x10\0data\x02\0\0\0\0\0",
        ).unwrap();
        let sidecar = root.join("Assets/beep.wav.rotmeta");
        fs::write(&sidecar, br#"{"id":"beep"}"#).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let wait = |editor: &mut ComponentWorkspace,
                    mut done: Box<dyn FnMut(&ComponentWorkspace) -> bool>| {
            let limit = Instant::now() + Duration::from_secs(5);
            while !done(editor) {
                assert!(
                    Instant::now() < limit,
                    "waiting for accepted sound settings"
                );
                editor.poll_asset_write(&ctx, false);
                editor.poll_assets(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&mut editor, Box::new(|editor| !editor.assets_loading()));
        let high = SoundImportSettings {
            encoding: SoundEncoding::FlacHigh,
            ..Default::default()
        };
        let economy = SoundImportSettings {
            load_type: Some(SoundLoadType::Streaming),
            encoding: SoundEncoding::FlacEconomy,
            beat: None,
        };
        let has_settings = |settings| {
            Box::new(move |editor: &ComponentWorkspace| {
                !editor.sound_settings_busy()
                    && editor
                        .assets
                        .as_ref()
                        .unwrap()
                        .asset_info("beep")
                        .unwrap()
                        .sound_settings()
                        == settings
            })
        };
        editor.queue_sound_settings("beep".into(), high);
        wait(&mut editor, has_settings(high));
        assert_eq!(editor.session.revision(), 1);
        assert!(!editor.session.is_dirty());
        editor.command(Action::CreateEmpty);
        assert!(editor.session.is_dirty());
        let args = json!({
            "expected_session_token":"test-token",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string(),
            "asset_id":"beep", "sound_compression":"flac",
            "sound_quality":"economy", "sound_load_type":"streaming"
        });
        assert_eq!(editor.recent_ai_asset_edit(), None);
        let (lease, mut reply, _authority) = crate::bridge::owned_test_lease_from_app(
            Instant::now() + Duration::from_secs(5),
            Some("codex-mcp-client"),
        );
        editor.dispatch_asset_write("test-token", "asset_refresh", &args, lease);
        wait(&mut editor, has_settings(economy));
        assert_eq!(reply().unwrap()["ok"], true);
        assert_eq!(editor.session.revision(), 3);
        assert_eq!(editor.session.history_position(), (3, 3));
        assert_eq!(
            editor.session.history_action(0).unwrap().origin,
            HistoryOrigin::Editor
        );
        let published = editor.session.history_action(2).unwrap();
        assert_eq!(published.origin, HistoryOrigin::Ai);
        assert_eq!(published.label, Some(Text::AssetImportSettings.plain()));
        assert_eq!(
            editor.recent_ai_asset_edit(),
            Some(("Codex", 3, [].as_slice()))
        );
        editor.prefab_history(3, true).unwrap();
        wait(&mut editor, has_settings(high));
        assert_eq!(editor.session.scene().objects.len(), 1);
        editor.prefab_history(4, true).unwrap();
        assert_eq!(editor.session.scene().objects.len(), 0);
        editor.prefab_history(5, true).unwrap();
        wait(&mut editor, has_settings(SoundImportSettings::default()));
        editor.prefab_history(6, false).unwrap();
        wait(&mut editor, has_settings(high));

        fs::write(
            &sidecar,
            br#"{"id":"beep","sound_encoding":"flac_balanced"}"#,
        )
        .unwrap();
        assert!(editor.prefab_history(7, true).is_err());
        assert_eq!(editor.session.revision(), 7);
        assert!(fs::read_to_string(&sidecar)
            .unwrap()
            .contains("flac_balanced"));
    }

    #[test]
    fn v23_asset_publication_requires_current_document_catalog_and_connection() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path();
        let path = project.join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("assets")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        fs::write(
            project.join("Triangle.obj"),
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        fs::create_dir(project.join("Assets")).unwrap();
        fs::write(
            project.join("Assets/Missing.obj.rotmeta"),
            r#"{"id":"reserved"}"#,
        )
        .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let deadline = || Instant::now() + Duration::from_secs(5);
        let await_frame = |limit| {
            assert!(Instant::now() < limit, "asset worker did not finish");
            std::thread::sleep(Duration::from_millis(5));
        };
        let limit = deadline();
        while editor.assets_loading() {
            editor.poll_assets(&ctx);
            await_frame(limit);
        }
        let arguments = |editor: &ComponentWorkspace, id| {
            json!({
                "expected_session_token":"test-token",
                "expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string(),
                "asset_id":id,
                "source":"Triangle.obj",
            })
        };
        let run_until_reply =
            |editor: &mut ComponentWorkspace, reply: &mut dyn FnMut() -> Option<Value>| {
                let limit = deadline();
                loop {
                    editor.poll_asset_write(&ctx, false);
                    if let Some(result) = reply() {
                        return result;
                    }
                    await_frame(limit);
                }
            };
        let assert_clean = || {
            assert!(!project.join(".rot-assets.json").exists());
            assert!(!project.join(".rot-cache").exists());
            assert!(!project.join("Triangle.obj.rotmeta").exists());
        };

        let (lease, mut reply) = crate::bridge::preparing_test_lease(deadline());
        let mut wrong_catalog = arguments(&editor, "triangle");
        wrong_catalog["expected_asset_revision"] = json!("100");
        editor.dispatch_asset_write("test-token", "asset_import", &wrong_catalog, lease);
        assert_eq!(reply().unwrap()["error"]["code"], "stale_asset_revision");
        assert_clean();

        let (lease, mut reply) = crate::bridge::preparing_test_lease(deadline());
        editor.dispatch_asset_write(
            "test-token",
            "asset_import",
            &arguments(&editor, "triangle"),
            lease,
        );
        editor
            .ai_asset_write
            .as_ref()
            .unwrap()
            .worker
            .prepared
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        editor.command(Action::CreateEmpty);
        assert_eq!(
            run_until_reply(&mut editor, &mut reply)["error"]["code"],
            "stale_revision"
        );
        assert_clean();

        let (lease, _reply, authority) = crate::bridge::owned_test_lease(deadline());
        editor.dispatch_asset_write(
            "test-token",
            "asset_import",
            &arguments(&editor, "triangle"),
            lease,
        );
        editor
            .ai_asset_write
            .as_ref()
            .unwrap()
            .worker
            .prepared
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        authority.revoke();
        editor.poll_asset_write(&ctx, false);
        assert!(editor.ai_asset_write.is_none());
        assert_clean();

        let (lease, mut reply) = crate::bridge::preparing_test_lease(deadline());
        editor.dispatch_asset_write(
            "test-token",
            "asset_import",
            &arguments(&editor, "reserved"),
            lease,
        );
        let result = run_until_reply(&mut editor, &mut reply);
        assert!(
            result["error"]["message"]
                .as_str()
                .unwrap()
                .contains("reserved by another sidecar"),
            "{result}"
        );
        assert_clean();

        let (lease, mut reply) = crate::bridge::preparing_test_lease(deadline());
        editor.dispatch_asset_write(
            "test-token",
            "asset_import",
            &arguments(&editor, "triangle"),
            lease,
        );
        let result = run_until_reply(&mut editor, &mut reply);
        assert_eq!(result["result"]["asset"]["id"], "triangle", "{result}");
        assert_eq!(result["result"]["asset_revision"], "1");
        assert!(editor.meshes.contains_key("triangle"));
        let sidecar = fs::read_to_string(project.join("Triangle.obj.rotmeta")).unwrap();
        assert!(sidecar.contains("triangle"));
        assert!(sidecar.contains("flat"));
    }

    #[test]
    fn importing_a_model_the_watcher_imported_names_the_ready_model() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path();
        let path = project.join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("assets")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        fs::create_dir(project.join("Assets")).unwrap();
        fs::copy(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../rot-assets/tests/fixtures/fbx/skinned_arm.fbx"
            ),
            project.join("Assets/Arm.fbx"),
        )
        .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let limit = Instant::now() + Duration::from_secs(10);
        while editor.assets_loading()
            || editor.assets.as_ref().is_none_or(|s| s.models().len() == 0)
        {
            editor.poll_assets(&ctx);
            assert!(
                Instant::now() < limit,
                "the watcher did not import the model"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let store = editor.assets.as_ref().unwrap();
        let existing = store.models().next().unwrap().id.clone();
        let revision = store.revision();
        for asset_id in ["arm-again", existing.as_str()] {
            let (lease, mut reply) =
                crate::bridge::preparing_test_lease(Instant::now() + Duration::from_secs(5));
            editor.dispatch_asset_write(
                "test-token",
                "asset_import",
                &json!({
                    "expected_session_token":"test-token",
                    "expected_revision":editor.session.revision().to_string(),
                    "expected_asset_revision":revision.to_string(),
                    "asset_id":asset_id,
                    "source":"Assets/Arm.fbx",
                }),
                lease,
            );
            let result = reply().unwrap();
            let error = &result["error"];
            assert_eq!(error["model_id"], existing.as_str(), "{result}");
            assert!(
                error["message"]
                    .as_str()
                    .unwrap()
                    .contains("ready to place"),
                "{result}"
            );
        }
        assert_eq!(editor.assets.as_ref().unwrap().revision(), revision);
    }
}
