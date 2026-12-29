//! Create a built-in script template through the Assets worker.
use super::ComponentWorkspace;
use crate::bridge::{CommitLease, RequestLease};
#[cfg(windows)]
use crate::scene_editor::project_assets::CreatedScriptStarter;
#[cfg(target_os = "linux")]
use crate::scene_editor::project_assets::FileAction;
use crate::scene_editor::project_assets::{script_filename, ScriptTemplate};
use crate::scene_editor::project_startup::ProjectDirectory;
use crate::strings::Text;
use eframe::egui;
#[cfg(target_os = "linux")]
use rot_assets::visual_script::source_digest;
use rot_assets::{AssetKind, AssetStateIdentity, AssetStatus};
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};

type CreateError = (String, String);
const CREATE_UNCONFIRMED: &str =
    "The script was written, but Assets could not confirm it. Inspect Assets before retrying.";

pub(super) struct ManualScriptTarget {
    pub(super) project: ProjectDirectory,
    pub(super) parent: PathBuf,
    pub(super) template: ScriptTemplate,
}

enum CreateCaller {
    Manual(ProjectDirectory),
    Approved { token: String, commit: CommitLease },
}

/// A creation the worker is writing and importing.
pub(in crate::scene_editor) struct PendingCreate {
    caller: CreateCaller,
    #[cfg(target_os = "linux")]
    source: PathBuf,
    #[cfg(target_os = "linux")]
    template: ScriptTemplate,
    #[cfg(windows)]
    reply: std::sync::mpsc::Receiver<Result<CreatedScriptStarter, CreateError>>,
}

struct ConfirmedCreate {
    id: String,
    source: String,
    asset_revision: u64,
    digest: String,
}

struct PreparedCreate {
    folder: PathBuf,
    name: String,
    template: ScriptTemplate,
    #[cfg(target_os = "linux")]
    catalog: AssetStateIdentity,
}

fn failure(code: &str, message: impl Into<String>) -> CreateError {
    (code.into(), message.into())
}

fn invalid(message: &str) -> CreateError {
    failure("invalid_arguments", message)
}

/// The project-relative folder: `Assets` or a folder below it, written with
/// `/` and without `.`, `..`, empty or hidden components.
fn creation_folder(value: Option<&Value>) -> Result<PathBuf, CreateError> {
    let text = match value {
        None => return Ok(PathBuf::from("Assets")),
        Some(value) => value
            .as_str()
            .ok_or_else(|| invalid("folder must be a string."))?,
    };
    let refused = || invalid("folder must be Assets or a folder inside it, such as Assets/Logic.");
    if text.is_empty()
        || text.len() > 256
        || text.contains('\\')
        || text.chars().any(char::is_control)
        || text
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.'))
    {
        return Err(refused());
    }
    let path = PathBuf::from(text);
    let mut components = path.components();
    if components.next() != Some(Component::Normal("Assets".as_ref()))
        || !components.all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(refused());
    }
    Ok(path)
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn script_create_publishing(&self) -> bool {
        self.script_create.is_some()
    }

    pub(in crate::scene_editor) fn manual_script_create_publishing(&self) -> bool {
        self.script_create
            .as_ref()
            .is_some_and(|pending| matches!(pending.caller, CreateCaller::Manual(_)))
    }

    pub(super) fn stop_close_on_creation_failure(&mut self) {
        self.native_close = None;
        if self.close_pending {
            self.close_pending = false;
            self.close_prompt_focused = false;
            self.close_to_hub = false;
        }
    }

    pub(super) fn can_start_asset_creation(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        if self.terrain_reply.is_some() {
            return false;
        }
        self.assets.is_some()
            && self.asset_watcher.is_some()
            && self.prefab_stage.is_none()
            && self.asset_picker.is_none()
            && self.project_settings.is_none()
            && !self.asset_import_busy()
            && !self.authored_edit_pending()
            && !self.ai_transition_pending()
    }

    pub(super) fn validate_manual_script_target(
        &self,
        catalog: &AssetStateIdentity,
        target: &ManualScriptTarget,
    ) -> Result<(), String> {
        target.project.verify()?;
        let store = self
            .assets
            .as_ref()
            .ok_or(Text::AssetProjectUnavailable.plain())?;
        if store.root() != target.project.root() || !store.matches_identity(catalog) {
            return Err(Text::AssetChanged.plain().into());
        }
        if !self.can_start_asset_creation() {
            return Err(Text::AssetOperationBusy.plain().into());
        }
        Ok(())
    }

    pub(super) fn submit_manual_script_create(
        &mut self,
        catalog: AssetStateIdentity,
        target: ManualScriptTarget,
        name: String,
    ) {
        if let Err(error) = self.queue_manual_script_create(catalog, target, name) {
            self.asset_import_error = Some(error);
        }
    }

    fn queue_manual_script_create(
        &mut self,
        catalog: AssetStateIdentity,
        target: ManualScriptTarget,
        name: String,
    ) -> Result<(), String> {
        self.validate_manual_script_target(&catalog, &target)?;
        let ManualScriptTarget {
            project,
            parent,
            template,
        } = target;
        let worker = self.asset_watcher.as_ref().expect("validated worker");
        #[cfg(target_os = "linux")]
        let source = {
            if !project.root().join("Assets").is_dir() {
                return Err(Text::AssetProjectUnavailable.plain().into());
            }
            parent.join(script_filename(&name, template)?)
        };
        #[cfg(target_os = "linux")]
        {
            self.asset_import = Some(worker.file_action(
                FileAction::CreateScript {
                    parent,
                    name,
                    template,
                },
                catalog,
            )?);
        }
        #[cfg(windows)]
        let reply = {
            let prepared = worker
                .prepare_script_starter(
                    self.assets.as_ref().expect("validated catalog"),
                    parent,
                    name,
                    template,
                )
                .map_err(|(_, message)| message)?;
            worker.create_script_starter(prepared)?
        };
        self.asset_import_error = None;
        self.script_create = Some(PendingCreate {
            caller: CreateCaller::Manual(project),
            #[cfg(target_os = "linux")]
            source,
            #[cfg(target_os = "linux")]
            template,
            #[cfg(windows)]
            reply,
        });
        Ok(())
    }

    pub(in crate::scene_editor) fn dispatch_script_create(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        let prepared = match self.prepare_script_create(token, op, args) {
            Ok(prepared) => prepared,
            Err(error) => {
                lease.respond(self.ai_response(token, Err(error)));
                return;
            }
        };
        let worker = self.asset_watcher.as_ref().expect("checked in preparation");
        #[cfg(windows)]
        let prepared = match worker.prepare_script_starter(
            self.assets.as_ref().expect("checked in preparation"),
            prepared.folder,
            prepared.name,
            prepared.template,
        ) {
            Ok(prepared) => prepared,
            Err(error) => {
                lease.respond(self.ai_response(token, Err(error)));
                return;
            }
        };
        // Writing the file is the publication; nothing is queued without it.
        let Ok(commit) = lease.try_commit() else {
            return;
        };
        #[cfg(target_os = "linux")]
        let source = prepared.folder.join(&prepared.name);
        #[cfg(target_os = "linux")]
        let queued = worker.file_action(
            FileAction::CreateScript {
                parent: prepared.folder,
                name: prepared.name,
                template: prepared.template,
            },
            prepared.catalog,
        );
        #[cfg(windows)]
        let queued = worker.create_script_starter(prepared);
        match queued {
            Ok(reply) => {
                #[cfg(target_os = "linux")]
                {
                    self.asset_import = Some(reply);
                }
                self.asset_import_error = None;
                self.script_create = Some(PendingCreate {
                    caller: CreateCaller::Approved {
                        token: token.into(),
                        commit,
                    },
                    #[cfg(target_os = "linux")]
                    source,
                    #[cfg(target_os = "linux")]
                    template: prepared.template,
                    #[cfg(windows)]
                    reply,
                });
            }
            Err(error) => {
                commit.complete(self.ai_response(token, Err(failure("asset_busy", error))))
            }
        }
    }

    fn prepare_script_create(
        &self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Result<PreparedCreate, CreateError> {
        use crate::scene_editor::asset_commands::decimal;

        if args["expected_session_token"].as_str() != Some(token) {
            return Err(failure("stale_session", "Inspect the open scene again."));
        }
        if decimal(&args["expected_revision"], "expected_revision")? != self.session.revision() {
            return Err(failure(
                "stale_revision",
                "Inspect the current scene revision again.",
            ));
        }
        if self.prefab_stage.is_some() {
            return Err(failure(
                "prefab_stage_active",
                crate::strings::Text::PrefabFinishStage.plain(),
            ));
        }
        let busy = self.asset_worker_busy()
            || self.ai_asset_write.is_some()
            || self.ai_visual_script_write.is_some()
            || self.asset_publish_pending();
        #[cfg(any(target_os = "linux", windows))]
        let busy = busy || self.terrain_reply.is_some();
        if busy {
            return Err(failure("asset_busy", "An asset operation is running."));
        }
        if self.ai_transition_pending() || self.authored_edit_pending() {
            return Err(failure(
                "drafts_pending",
                "Finish the pending editor change first.",
            ));
        }
        let (Some(store), Some(_)) = (self.assets.as_ref(), self.asset_watcher.as_ref()) else {
            return Err(failure(
                "assets_unavailable",
                "Wait for the project assets to load.",
            ));
        };
        if decimal(&args["expected_asset_revision"], "expected_asset_revision")? != store.revision()
        {
            return Err(failure(
                "stale_asset_revision",
                "Pass asset_revision from asset_inspect as expected_asset_revision.",
            ));
        }
        let name = args["name"]
            .as_str()
            .ok_or_else(|| invalid("name must be a string."))?;
        let template = match (op, args.get("template").and_then(Value::as_str)) {
            ("visual_script_create", _) => ScriptTemplate::Visual,
            ("lua_script_create", Some("plain")) => ScriptTemplate::Lua,
            ("lua_script_create", Some("walk_controller")) => ScriptTemplate::WalkController,
            _ => return Err(invalid("Choose the plain or walk_controller Lua template.")),
        };
        let leaf = script_filename(name, template).map_err(|error| invalid(&error))?;
        let folder = creation_folder(args.get("folder"))?;
        let source = folder.join(&leaf);
        if self.created_source_present(&source) {
            return Err(failure(
                "asset_exists",
                format!(
                    "{} already exists. Choose another name, or inspect it with asset_inspect.",
                    source.display()
                ),
            ));
        }
        Ok(PreparedCreate {
            folder,
            name: leaf,
            template,
            #[cfg(target_os = "linux")]
            catalog: store.state_identity(),
        })
    }

    /// Whether Assets lists the file, or the file or its sidecar is on disk.
    fn created_source_present(&self, source: &Path) -> bool {
        let Some(store) = self.assets.as_ref() else {
            return false;
        };
        let sidecar = PathBuf::from(format!("{}.rotmeta", source.display()));
        store.infos().any(|info| Path::new(&info.source) == source)
            || [source, sidecar.as_path()]
                .iter()
                .any(|path| store.root().join(path).symlink_metadata().is_ok())
    }

    /// Answer a waiting script creation once the worker has replied.
    /// True when the finished job was that request, so the Assets pane leaves
    /// its own selection alone.
    #[cfg(target_os = "linux")]
    pub(super) fn finish_script_create(
        &mut self,
        ctx: &egui::Context,
        errors: &[String],
        created: Option<&(String, PathBuf)>,
    ) -> bool {
        let Some(PendingCreate {
            caller,
            source,
            template,
        }) = self.script_create.take()
        else {
            return false;
        };
        self.poll_assets(ctx);
        let digest = source_digest(template.source());
        let confirmed = created.filter(|(id, path)| {
            errors.is_empty()
                && *path == source
                && self.assets.as_ref().is_some_and(|store| {
                    store.asset_info(id).is_some_and(|info| {
                        info.kind == AssetKind::Script
                            && info.status == AssetStatus::Ready
                            && Path::new(&info.source) == source
                            && info.hash.as_deref() == Some(digest.as_str())
                    })
                })
        });
        let reply = match confirmed {
            Some((id, path)) => Ok(ConfirmedCreate {
                id: id.clone(),
                source: path.to_string_lossy().into_owned(),
                asset_revision: self.assets.as_ref().expect("confirmed catalog").revision(),
                digest,
            }),
            None if matches!(caller, CreateCaller::Approved { .. })
                && self.created_source_present(&source) =>
            {
                Err(failure(
                    "create_unconfirmed",
                    format!(
                        "{} may have been written, but Assets could not confirm it. \
                     Call asset_inspect before retrying; a retry with this name is refused.",
                        source.display()
                    ),
                ))
            }
            None if matches!(caller, CreateCaller::Manual(_))
                && errors.is_empty()
                && created.is_some() =>
            {
                Err(failure("create_unconfirmed", CREATE_UNCONFIRMED))
            }
            None => Err(failure(
                "asset_error",
                errors
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "The script was not created.".into()),
            )),
        };
        self.complete_script_create(caller, reply);
        true
    }

    /// Report a failed manual publication to a caller that may be retiring
    /// the workspace. The Assets Console keeps its own copy for ordinary UI.
    pub(in crate::scene_editor) fn poll_script_create(
        &mut self,
        ctx: &egui::Context,
    ) -> Option<String> {
        let manual = self.manual_script_create_publishing();
        if self.script_create_publishing() {
            #[cfg(target_os = "linux")]
            self.asset_import_frame(ctx, true);
            #[cfg(windows)]
            self.poll_windows_script_create(ctx);
        }
        if manual && !self.script_create_publishing() {
            return self.asset_import_error.clone();
        }
        None
    }

    #[cfg(windows)]
    fn poll_windows_script_create(&mut self, ctx: &egui::Context) {
        use std::sync::mpsc::TryRecvError;

        let Some(pending) = self.script_create.take() else {
            return;
        };
        let outcome = match pending.reply.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => {
                self.script_create = Some(pending);
                return;
            }
            Err(TryRecvError::Disconnected) => {
                Err(failure("asset_error", "The asset worker stopped."))
            }
        };
        let response = outcome.and_then(|created| {
            self.poll_assets(ctx);
            let current = self.assets.as_ref().filter(|store| {
                store.revision() >= created.asset_revision
                    && store.asset_info(&created.id).is_some_and(|info| {
                        info.kind == AssetKind::Script
                            && info.status == AssetStatus::Ready
                            && info.source == created.source
                            && info.hash.as_deref() == Some(created.digest.as_str())
                    })
            });
            let Some(current) = current else {
                return Err(failure("create_unconfirmed", CREATE_UNCONFIRMED));
            };
            Ok(ConfirmedCreate {
                id: created.id,
                source: created.source,
                asset_revision: current.revision(),
                digest: created.digest,
            })
        });
        self.complete_script_create(pending.caller, response);
    }

    fn complete_script_create(
        &mut self,
        caller: CreateCaller,
        outcome: Result<ConfirmedCreate, CreateError>,
    ) {
        match caller {
            CreateCaller::Manual(project) => {
                self.asset_import_error = outcome
                    .map_err(|(_, message)| message)
                    .and_then(|created| {
                        project.verify()?;
                        if !self.asset_browser.reveal(&created.id) {
                            return Err(Text::AssetChanged.plain().into());
                        }
                        self.show_pane(super::Pane::Assets, false);
                        Ok(())
                    })
                    .err();
                if self.asset_import_error.is_some() {
                    self.stop_close_on_creation_failure();
                }
            }
            CreateCaller::Approved { token, commit } => {
                let reply = outcome.map(|created| {
                    json!({
                        "asset_id": created.id,
                        "source": created.source,
                        "asset_revision": created.asset_revision.to_string(),
                        "source_digest": created.digest,
                    })
                });
                commit.complete(self.ai_response(&token, reply));
            }
        }
    }
}

#[cfg(test)]
#[path = "component_script_create/manual_tests.rs"]
mod manual_tests;

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use rot_scene::{
        component_scene::{ComponentScene, ComponentSession},
        Scene, Session,
    };
    use std::fs;
    use std::time::{Duration, Instant};

    /// A change to otherwise valid arguments.
    type Edit<'a> = dyn Fn(&mut Value) + 'a;

    fn limit() -> Instant {
        Instant::now() + Duration::from_secs(10)
    }

    fn call(editor: &mut ComponentWorkspace, ctx: &egui::Context, args: &Value) -> Value {
        let (lease, mut reply, _authority) =
            crate::bridge::owned_test_lease_from_app(limit(), Some("claude-code"));
        let op = if args.get("template").is_some() {
            "lua_script_create"
        } else {
            "visual_script_create"
        };
        editor.dispatch_script_create("test-token", op, args, lease);
        let deadline = limit();
        loop {
            if let Some(answer) = reply() {
                break answer;
            }
            assert!(Instant::now() < deadline, "script creation never answered");
            editor.asset_import_frame(ctx, false);
            editor.poll_assets(ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn guards(editor: &ComponentWorkspace, name: &str) -> Value {
        json!({
            "expected_session_token":"test-token",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string(),
            "name":name,
        })
    }

    /// Every file below a folder, as sorted relative paths.
    fn files(root: &Path) -> Vec<String> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.symlink_metadata().unwrap().is_dir() {
                    walk(root, &path, out);
                } else {
                    out.push(path.strip_prefix(root).unwrap().display().to_string());
                }
            }
        }
        let mut out = Vec::new();
        walk(root, root, &mut out);
        out.sort();
        out
    }

    #[test]
    fn lua_creation_confirms_the_selected_native_template() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("walk")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let saved_scene = fs::read(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let deadline = limit();
        while editor.assets_loading() {
            assert!(Instant::now() < deadline, "assets did not load");
            editor.poll_assets(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        for (name, value, native) in [
            ("Walk", "walk_controller", ScriptTemplate::WalkController),
            ("Door", "plain", ScriptTemplate::Lua),
        ] {
            let selected = editor.asset_browser.selected.clone();
            let mut args = guards(&editor, name);
            args["template"] = json!(value);
            let created = call(&mut editor, &ctx, &args);
            assert_eq!(created["ok"], true, "{created}");
            let result = &created["result"];
            let source = format!("Assets/{name}.lua");
            let template = native.source();
            assert_eq!(result["source"], source);
            assert_eq!(result["source_digest"], source_digest(template));
            let id = result["asset_id"].as_str().unwrap();
            let store = editor.assets.as_ref().unwrap();
            assert_eq!(result["asset_revision"], store.revision().to_string());
            assert_eq!(store.asset_info(id).unwrap().status, AssetStatus::Ready);
            assert_eq!(store.script(id), Some(template));
            assert_eq!(editor.asset_browser.selected, selected);
            assert_eq!(editor.session.revision(), 0);
            let file = dir.path().join(&source);
            assert_eq!(fs::read(&file).unwrap(), template.as_bytes());

            let stale = call(&mut editor, &ctx, &args);
            assert_eq!(stale["error"]["code"], "stale_asset_revision", "{stale}");
            args["expected_asset_revision"] = result["asset_revision"].clone();
            let retry = call(&mut editor, &ctx, &args);
            assert_eq!(retry["error"]["code"], "asset_exists", "{retry}");
            assert_eq!(fs::read(&file).unwrap(), template.as_bytes());
            editor.asset_browser.selected = Some(id.to_owned());
        }
        assert_eq!(fs::read(path).unwrap(), saved_scene);
    }

    #[test]
    fn admitted_lua_starter_drains_while_the_editor_is_closing() {
        use crate::scene_editor::{Host, SceneEditor};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("closing")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut host = Host {
            editor: SceneEditor::with_component_for_test(
                path.clone(),
                ComponentSession::open(&path).unwrap(),
            ),
            input: Default::default(),
            bridge: None,
        };
        let editor = host.editor.component.as_mut().unwrap();
        let ctx = egui::Context::default();
        let deadline = limit();
        while editor.assets_loading() {
            assert!(Instant::now() < deadline, "assets did not load");
            editor.poll_assets(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut args = guards(editor, "CloseStarter");
        args["template"] = json!("plain");
        let (lease, mut response, _authority) =
            crate::bridge::owned_test_lease_from_app(limit(), Some("claude-code"));
        editor.dispatch_script_create("test-token", "lua_script_create", &args, lease);
        assert!(editor.asset_publish_pending());
        host.editor.component_recovery_close = Some(host.editor.recovery.retire());
        let deadline = limit();
        while !host.editor.close_ready_to_exit {
            host.logic_tick(&ctx);
            assert!(
                Instant::now() < deadline,
                "the closing editor did not drain creation"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let result = response().unwrap();
        assert_eq!(result["result"]["source"], "Assets/CloseStarter.lua");
    }

    #[test]
    fn visual_script_create_matches_assets_create_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let outside = dir.path().join("outside");
        fs::create_dir_all(root.join("Assets/Logic")).unwrap();
        fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("Assets/Escape")).unwrap();
        fs::write(root.join("Assets/Taken.vscript"), "{\"events\":[]}\n").unwrap();
        let path = root.join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("create")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let deadline = limit();
        while editor.assets_loading() {
            assert!(Instant::now() < deadline, "assets never loaded");
            editor.poll_assets(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        let before = files(dir.path());

        // Refusals answer before anything is written.
        let refusals: [(&Edit<'_>, &str); 12] = [
            (
                &|a| a["expected_session_token"] = json!("old"),
                "stale_session",
            ),
            (&|a| a["expected_revision"] = json!("99"), "stale_revision"),
            (
                &|a| a["expected_asset_revision"] = json!("99"),
                "stale_asset_revision",
            ),
            (&|a| a["name"] = json!("Taken"), "asset_exists"),
            (&|a| a["name"] = json!("Taken.vscript"), "asset_exists"),
            (&|a| a["name"] = json!("../Spin"), "invalid_arguments"),
            (&|a| a["name"] = json!("/tmp/Spin"), "invalid_arguments"),
            (&|a| a["name"] = json!(".Spin"), "invalid_arguments"),
            (&|a| a["folder"] = json!("Assets/.."), "invalid_arguments"),
            (&|a| a["folder"] = json!("/Assets"), "invalid_arguments"),
            (&|a| a["folder"] = json!("Scenes"), "invalid_arguments"),
            (
                &|a| a["folder"] = json!(outside.to_str().unwrap()),
                "invalid_arguments",
            ),
        ];
        for (edit, code) in refusals {
            let mut args = guards(&editor, "Spin");
            edit(&mut args);
            let answer = call(&mut editor, &ctx, &args);
            assert_eq!(answer["error"]["code"], code, "{answer}");
            if code == "stale_asset_revision" {
                // A client guessed "0"; the refusal says where to read it.
                assert!(
                    answer["error"]["message"]
                        .as_str()
                        .is_some_and(|text| text.contains("asset_inspect")),
                    "{answer}"
                );
            }
            assert_eq!(files(dir.path()), before, "{code} wrote a file");
        }
        assert_eq!(
            fs::read_to_string(root.join("Assets/Taken.vscript")).unwrap(),
            "{\"events\":[]}\n"
        );

        // A symlinked folder that leaves the project is refused by the worker.
        let mut args = guards(&editor, "Spin");
        args["folder"] = json!("Assets/Escape");
        let answer = call(&mut editor, &ctx, &args);
        assert_eq!(answer["ok"], false, "{answer}");
        assert!(fs::read_dir(&outside).unwrap().next().is_none());

        // The accepted file is the Assets > Create template, imported.
        let selected = editor.asset_browser.selected.clone();
        let mut args = guards(&editor, "Spin");
        args["folder"] = json!("Assets/Logic");
        let made = call(&mut editor, &ctx, &args);
        assert_eq!(made["ok"], true, "{made}");
        let result = &made["result"];
        assert_eq!(result["source"], "Assets/Logic/Spin.vscript");
        let text = fs::read_to_string(root.join("Assets/Logic/Spin.vscript")).unwrap();
        assert_eq!(
            text,
            crate::scene_editor::project_assets::VISUAL_SCRIPT_TEMPLATE
        );
        assert_eq!(result["source_digest"], source_digest(&text));
        let store = editor.assets.as_ref().unwrap();
        assert_eq!(result["asset_revision"], store.revision().to_string());
        let info = store
            .asset_info(result["asset_id"].as_str().unwrap())
            .unwrap();
        assert_eq!(info.source, "Assets/Logic/Spin.vscript");
        assert_eq!(info.status, AssetStatus::Ready);
        // Not the creator's selection, and not a scene Undo step.
        assert_eq!(editor.asset_browser.selected, selected);
        assert_eq!(result["revision"], editor.session.revision().to_string());

        // The same source_digest pins an immediate replace.
        let inspected = editor
            .inspect_visual_script_source("test-token", &json!({"asset_id":result["asset_id"]}));
        assert_eq!(
            inspected["result"]["source_digest"],
            result["source_digest"]
        );
        assert_eq!(
            inspected["result"]["asset_revision"],
            result["asset_revision"]
        );

        // A retry after an unknown outcome never replaces the file, whether
        // it arrives while the first is running or after it finished.
        use std::os::unix::fs::MetadataExt;
        let identity = |path: &Path| {
            let meta = fs::symlink_metadata(path).unwrap();
            (
                meta.ino(),
                meta.mtime(),
                meta.mtime_nsec(),
                meta.ctime_nsec(),
            )
        };
        let spin_file = root.join("Assets/Logic/Spin.vscript");
        let spin_identity = identity(&spin_file);
        let (first, mut first_reply, _a) =
            crate::bridge::owned_test_lease_from_app(limit(), Some("claude-code"));
        let mut twin = guards(&editor, "Twin");
        editor.dispatch_script_create("test-token", "visual_script_create", &twin, first);
        let (second, mut second_reply, _b) =
            crate::bridge::owned_test_lease_from_app(limit(), Some("claude-code"));
        editor.dispatch_script_create("test-token", "visual_script_create", &twin, second);
        assert_eq!(second_reply().unwrap()["error"]["code"], "asset_busy");
        let deadline = limit();
        let answer = loop {
            if let Some(answer) = first_reply() {
                break answer;
            }
            assert!(Instant::now() < deadline, "first create never answered");
            editor.asset_import_frame(&ctx, false);
            editor.poll_assets(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(answer["ok"], true, "{answer}");
        twin["expected_asset_revision"] = json!(answer["result"]["asset_revision"]);
        let twin_file = root.join("Assets/Twin.vscript");
        let twin_identity = identity(&twin_file);
        let retried = call(&mut editor, &ctx, &twin);
        assert_eq!(retried["error"]["code"], "asset_exists", "{retried}");
        let mut spin = guards(&editor, "Spin");
        spin["folder"] = json!("Assets/Logic");
        assert_eq!(
            call(&mut editor, &ctx, &spin)["error"]["code"],
            "asset_exists"
        );
        assert_eq!(identity(&spin_file), spin_identity);
        assert_eq!(identity(&twin_file), twin_identity);
    }

    /// A Visual Script with a function, made by an AI app with create, then
    /// replace and propose; a call to a missing function is refused with
    /// its path and leaves the file as it was.
    #[test]
    fn create_replace_and_propose_accept_a_function_and_refuse_a_missing_one() {
        use crate::scene_editor::project_assets::ReviewedScriptKind;
        const WITH_FUNCTION: &str = r#"{
  "functions": [
    {
      "name": "bump",
      "inputs": [{ "name": "by", "type": "number" }],
      "actions": [
        { "do": "move", "by": [{ "input": "by" }, 0, 0], "per_second": false }
      ]
    }
  ],
  "events": [
    {
      "on": "start",
      "actions": [
        { "do": "run_function", "function": "bump", "inputs": [{ "name": "by", "value": 1 }] }
      ]
    }
  ]
}
"#;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("Assets")).unwrap();
        let path = root.join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("functions")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let deadline = limit();
        while editor.assets_loading() {
            assert!(Instant::now() < deadline, "assets never loaded");
            editor.poll_assets(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        let args = guards(&editor, "Mover");
        let made = call(&mut editor, &ctx, &args);
        assert_eq!(made["ok"], true, "{made}");
        let id = made["result"]["asset_id"].as_str().unwrap().to_owned();
        let file = root.join("Assets/Mover.vscript");
        let replace = |editor: &mut ComponentWorkspace, text: &str| {
            let pinned = editor
                .inspect_visual_script_source("test-token", &json!({"asset_id": id}))["result"]
                .clone();
            let (lease, mut reply, _origin) =
                crate::bridge::owned_test_lease_from_app(limit(), Some("claude-code"));
            editor.dispatch_visual_script_replace(
                "test-token",
                &json!({
                    "asset_id": id,
                    "expected_session_token": "test-token",
                    "expected_revision": editor.session.revision().to_string(),
                    "expected_asset_revision": pinned["asset_revision"],
                    "expected_source_digest": pinned["source_digest"],
                    "text": text,
                }),
                lease,
            );
            let deadline = limit();
            loop {
                if let Some(answer) = reply() {
                    break answer;
                }
                assert!(Instant::now() < deadline, "replace never answered");
                editor.poll_visual_script_write(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let replaced = replace(&mut editor, WITH_FUNCTION);
        assert_eq!(replaced["ok"], true, "{replaced}");
        assert_eq!(fs::read_to_string(&file).unwrap(), WITH_FUNCTION);
        let missing = WITH_FUNCTION.replace(r#""function": "bump""#, r#""function": "jump""#);
        let refused = replace(&mut editor, &missing);
        assert_eq!(refused["ok"], false, "{refused}");
        let message = refused["error"]["message"].as_str().unwrap_or_default();
        assert!(
            message.contains("events[0].actions[0].function: no function named \"jump\""),
            "{refused}"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), WITH_FUNCTION);

        // A proposal with a function is checked and waits for review; one
        // with a missing function is refused with the same path.
        let propose = |editor: &mut ComponentWorkspace, text: &str| {
            let pinned = editor
                .inspect_visual_script_source("test-token", &json!({"asset_id": id}))["result"]
                .clone();
            let (lease, mut reply, _origin) =
                crate::bridge::owned_test_lease_from_app(limit(), Some("claude-code"));
            editor.dispatch_script_proposal(
                ReviewedScriptKind::VisualScript,
                &ctx,
                "test-token",
                &json!({
                    "asset_id": id,
                    "expected_session_token": "test-token",
                    "expected_revision": editor.session.revision().to_string(),
                    "expected_asset_revision": pinned["asset_revision"],
                    "expected_source_digest": pinned["source_digest"],
                    "text": text,
                }),
                lease,
            );
            let deadline = limit();
            loop {
                if let Some(answer) = reply() {
                    break answer;
                }
                assert!(Instant::now() < deadline, "proposal never answered");
                editor.poll_script_review(&ctx, false);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let twice = WITH_FUNCTION.replace(r#""value": 1"#, r#""value": 2"#);
        let proposed = propose(&mut editor, &twice);
        assert_eq!(
            proposed["result"]["status"], "awaiting_review",
            "{proposed}"
        );
        editor.clear_script_review();
        let refused = propose(&mut editor, &missing);
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(
            refused["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .contains("events[0].actions[0].function: no function named \"jump\""),
            "{refused}"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), WITH_FUNCTION);
    }

    #[test]
    fn creation_folders_stay_inside_assets() {
        assert_eq!(creation_folder(None).unwrap(), Path::new("Assets"));
        for good in ["Assets", "Assets/Logic", "Assets/Logic/Doors"] {
            assert_eq!(
                creation_folder(Some(&json!(good))).unwrap(),
                Path::new(good)
            );
        }
        for bad in [
            json!(""),
            json!("/Assets"),
            json!("/etc"),
            json!("Assets/../.."),
            json!("Assets/.."),
            json!("Assets/./Logic"),
            json!("Assets//Logic"),
            json!("Assets/"),
            json!("Assets\\Logic"),
            json!("Assets/.hidden"),
            json!("Other"),
            json!("assets"),
            json!("Assets/Lo\ngic"),
            json!(7),
        ] {
            assert!(creation_folder(Some(&bad)).is_err(), "{bad}");
        }
    }
}
