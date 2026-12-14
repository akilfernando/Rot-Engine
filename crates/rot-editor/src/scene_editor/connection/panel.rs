//! Route editor-hosted turns through the same named approval and request queue.
use super::*;
use crate::console::ScriptFault;
use crate::scene_editor::agent_panel::{AssetAttachment, Provider, Request, TurnConfig};

impl Host {
    pub(in crate::scene_editor) fn tick_agent_panel(&mut self, ctx: &egui::Context) {
        self.fence_panel_document();
        let Some(component) = &mut self.editor.component else {
            return;
        };
        component.sync_goal();
        let request = component.agent_panel.take_request();
        if component.agent_panel.running_goal_pass()
            && (!component.agent_panel.goal.working() || self.editor.ai_status.paused)
        {
            self.stop_panel_turn();
            return;
        }
        if matches!(request, Some(Request::Stop)) {
            component
                .agent_panel
                .goal
                .interrupt(Text::GoalStopped.plain());
            self.stop_panel_turn();
            return;
        }
        #[cfg(windows)]
        if component.agent_panel.awaiting_asset_admission() {
            let allowed = component.agent_panel.attached_asset().is_some_and(|asset| {
                component
                    .agent_attachment_reference(&asset.key)
                    .is_some_and(|current| asset.matches(current))
            });
            component.agent_panel.admit_asset(allowed);
        }
        let executing = component.agent_panel.running_goal_pass();
        if let Some((finished, completed)) = component.agent_panel.poll() {
            if !completed {
                component.clear_handoff(Some(&finished));
            }
            self.editor.agent_panel_document = None;
            if let Some(bridge) = &self.bridge {
                bridge.end_panel_turn(&finished);
            }
            if executing {
                component.agent_panel.finish_goal_pass(completed);
                component.sync_goal();
                ctx.request_repaint();
                return;
            }
        }

        let Some(component) = &mut self.editor.component else {
            return;
        };
        if request.is_none()
            && !self.input.human_pending
            && component.agent_panel.goal.awaiting_dispatch()
        {
            let result = if self.editor.ai_status.paused
                || self.input.close_requested
                || self.editor.recovery.open
            {
                Err(Text::GoalInterrupted.plain().to_owned())
            } else if let Err(e) = component.verify_goal_dispatch() {
                Err(e)
            } else if let Some((provider, prompt, model)) = component.agent_panel.continuation() {
                self.start_panel_turn(ctx, provider, prompt, None, None, model)
            } else {
                return;
            };
            if let Err(error) = result {
                let component = self.editor.component.as_mut().unwrap();
                component.agent_panel.goal.interrupt(&error);
                component.sync_goal();
            }
            return;
        }
        match request {
            #[cfg(any(target_os = "linux", windows))]
            Some(Request::Conversation(action)) if component.agent_panel_visible() => {
                component.manage_saved_conversation(action);
            }
            Some(Request::Send {
                provider,
                prompt,
                asset,
                fault,
                model,
            }) if component.agent_panel_visible() => {
                if let Err(error) = self.start_panel_turn(
                    ctx,
                    provider,
                    prompt,
                    asset.as_ref(),
                    fault.as_deref(),
                    model,
                ) {
                    self.editor
                        .component
                        .as_mut()
                        .unwrap()
                        .agent_panel
                        .fail(error);
                }
            }
            _ => {}
        }
    }

    pub(in crate::scene_editor) fn fence_panel_document(&mut self) {
        let Some(AgentPanelTurn {
            generation,
            document_epoch,
            ..
        }) = &self.editor.agent_panel_document
        else {
            return;
        };
        let visible_and_allowed = self.editor.component.as_ref().is_some_and(|component| {
            *generation == self.editor.generation
                && *document_epoch == component.document_epoch
                && component.agent_panel_visible()
                && component.ai_listening_allowed()
        });
        if !visible_and_allowed
            || self.editor.recovery_transition.is_some()
            || self.editor.component_recovery_close.is_some()
            || self
                .bridge
                .as_ref()
                .is_none_or(|bridge| !bridge.authority().live())
        {
            self.stop_panel_turn();
        }
    }

    fn start_panel_turn(
        &mut self,
        ctx: &egui::Context,
        provider: Provider,
        prompt: String,
        asset: Option<&AssetAttachment>,
        fault: Option<&ScriptFault>,
        model: Option<String>,
    ) -> Result<(), String> {
        let component = self.editor.component.as_ref().unwrap();
        component
            .agent_panel
            .check_brief_document(component.document_epoch, component.ai_document().2)?;
        if component.agent_panel.goal.awaiting_dispatch()
            && (self
                .bridge
                .as_ref()
                .is_none_or(|bridge| !bridge.authority().live())
                || self.editor.agent_panel_document.is_some())
        {
            return Err(Text::GoalInterrupted.plain().into());
        }
        if component.agent_panel.brief_pending() {
            component.verify_goal_dispatch()?;
        }
        if !component.ai_listening_allowed() {
            return Err(Text::AiAccessDisabled.plain().into());
        }
        if !self.editor.ai_listen {
            return Err(Text::AgentListenBeforeSend.plain().into());
        }
        if self.editor.recovery_transition.is_some() || self.editor.close_in_progress() {
            return Err("Wait for the editor to finish changing documents.".into());
        }
        if (!component.agent_panel.goal.awaiting_dispatch()
            && component.agent_panel.attached_asset_key() != asset.map(|asset| &asset.key))
            || asset.is_some_and(|asset| {
                component
                    .agent_attachment_reference(&asset.key)
                    .is_none_or(|current| !asset.matches(current))
            })
        {
            return Err(Text::AgentAssetChanged.plain().into());
        }
        #[cfg(windows)]
        let source_verification = asset
            .map(|asset| {
                component
                    .prepare_agent_asset_source(asset)
                    .ok_or_else(|| Text::AgentAssetChanged.plain().to_owned())
            })
            .transpose()?;
        if (!component.agent_panel.goal.awaiting_dispatch()
            && component.agent_panel.attached_script_fault() != fault)
            || fault.is_some_and(|fault| !component.verify_agent_script_fault(fault))
        {
            return Err(Text::AgentFaultChanged.plain().into());
        }
        let executable = component
            .agent_panel
            .provider_path(provider)
            .ok_or_else(|| format!("Install {} and sign in first.", provider.label()))?
            .to_path_buf();
        let mcp = std::env::current_exe()
            .ok()
            .map(|editor| editor.with_file_name(format!("rot-mcp{}", std::env::consts::EXE_SUFFIX)))
            .filter(|adapter| adapter.is_file())
            .or_else(|| crate::scene_editor::agent_panel::find_executable("rot-mcp"))
            .ok_or_else(|| "Install the Rot MCP adapter with the editor.".to_owned())?;
        // Keep provider project configuration and instructions out of the turn.
        #[cfg(target_os = "linux")]
        let cwd = PathBuf::from("/");
        #[cfg(windows)]
        let cwd = windows_provider_directory(
            component.ai_document().0,
            std::iter::once(std::env::temp_dir())
                .chain(rot_support::platform::dirs::state_dir_raw()),
        )?;
        let nonce = crate::connection::unpredictable().map_err(|error| error.to_string())?;
        let token = crate::connection::unpredictable().map_err(|error| error.to_string())?;
        let provider_id = match provider {
            Provider::Codex => "codex",
            Provider::ClaudeCode => "claude-code",
        };
        let app = format!(
            "{}{provider_id}-{}",
            crate::trust::PANEL_PREFIX,
            &nonce[..24]
        );

        if self.bridge.is_none() {
            self.connect_adapter(ctx)?;
        }
        let bridge = self
            .bridge
            .as_ref()
            .filter(|_| self.editor.ai_listen_scene.as_deref() == self.editor.ai_scene_path())
            .ok_or_else(|| {
                "Wait for the editor to finish connecting to this document.".to_owned()
            })?;
        let binding = bridge
            .begin_panel_turn(app.clone(), token.clone())
            .ok_or_else(|| "Wait for the previous Agent turn to disconnect.".to_owned())?;
        let config = TurnConfig {
            provider,
            model,
            executable,
            mcp,
            cwd,
            locator: bridge.locator_path(),
            binding,
            app: app.clone(),
            token,
            prompt,
            #[cfg(windows)]
            source_verification,
        };
        let component = self.editor.component.as_mut().unwrap();
        if let Err(error) = component.agent_panel.start(config, ctx.clone()) {
            bridge.end_panel_turn(&app);
            return Err(error);
        }
        component.sync_goal();
        self.editor.agent_panel_document = Some(AgentPanelTurn {
            app,
            generation: self.editor.generation,
            document_epoch: component.document_epoch,
        });
        Ok(())
    }

    pub(super) fn stop_panel_turn(&mut self) {
        let Some(AgentPanelTurn { app, .. }) = self.editor.agent_panel_document.take() else {
            return;
        };
        // The workspace may already have swapped panels at a document boundary.
        if let Some(bridge) = &self.bridge {
            bridge.end_panel_turn(&app);
        }
        if let Some(component) = &mut self.editor.component {
            component.clear_script_review_from_app(&app);
            component.clear_build_request(Some(&app));
            component.clear_play_check_refresh_request(Some(&app));
            component.clear_scene_requests(Some(&app));
            component.clear_handoff(Some(&app));
            if component.agent_panel.active_app() == Some(app.as_str()) {
                component.agent_panel.stop();
            }
        }
    }
}

#[cfg(windows)]
fn windows_provider_directory(
    scene: &std::path::Path,
    roots: impl IntoIterator<Item = PathBuf>,
) -> Result<tempfile::TempDir, String> {
    let error = "Rot could not prepare a private working folder for the Agent.";
    let project = component_workspace::project_directory(scene)
        .canonicalize()
        .map_err(|_| error)?;
    for root in roots {
        let Ok(root) = root.canonicalize() else {
            continue;
        };
        if root.starts_with(&project) {
            continue;
        }
        if let Ok(directory) = tempfile::Builder::new()
            .prefix("rot-agent-")
            .tempdir_in(root)
        {
            return Ok(directory);
        }
    }
    Err(error.into())
}

#[cfg(all(test, windows))]
#[test]
fn windows_provider_directory_skips_roots_inside_the_project() {
    let project = tempfile::tempdir().unwrap();
    let inside = project.path().join("temp");
    std::fs::create_dir(&inside).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let scene = project.path().join("counter.scene.json");
    assert!(windows_provider_directory(&scene, [inside.clone()]).is_err());
    let cwd =
        windows_provider_directory(&scene, [inside.clone(), outside.path().to_owned()]).unwrap();
    assert!(cwd
        .path()
        .starts_with(outside.path().canonicalize().unwrap()));
    assert_eq!(std::fs::read_dir(inside).unwrap().count(), 0);
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::scene_editor::agent_panel::{
        AssetAttachmentCategory, AssetAttachmentKey, AssetReference,
    };
    use rot_assets::{AssetStore, MaterialFile, PrefabFile};
    use rot_scene::component_scene::{ComponentScene, PrefabSource};
    use std::collections::BTreeMap;

    #[test]
    fn script_fault_is_rechecked_before_starting_a_provider() {
        let mut host = super::super::tests::host("panel-script-fault");
        host.editor.ai_listen = true;
        let component = host.editor.component.as_mut().unwrap();
        component.ai_workspace().prefs.allow_ai_connections = true;
        let (path, scene, _) = component.ai_document();
        let root = path.parent().unwrap();
        let source = "Assets/Walk.lua";
        let source_path = root.join(source);
        std::fs::create_dir_all(root.join("Assets")).unwrap();
        std::fs::write(&source_path, "return {}\n").unwrap();
        let mut store = AssetStore::open(root).unwrap();
        store.import("walk", source).unwrap();
        let fault = ScriptFault {
            document_epoch: component.document_epoch,
            scene_id: scene.into(),
            source: crate::scene_editor::script_assets::ProjectSource {
                asset_id: "walk".into(),
                source: source.into(),
                accepted_hash: store.asset_info("walk").unwrap().hash.clone().unwrap(),
            },
            line: 23,
            message: "attempt to call a nil value".into(),
        };
        *component.test_parts().1 = Some(store);
        assert!(component.agent_panel.attach_script_fault(fault.clone()));
        let send = |host: &mut Host, fault: Option<&ScriptFault>| {
            host.start_panel_turn(
                &egui::Context::default(),
                Provider::Codex,
                "Read the attached fault".into(),
                None,
                fault,
                None,
            )
        };
        assert_eq!(
            send(&mut host, Some(&fault)),
            Err("Install Codex and sign in first.".into())
        );

        std::fs::write(&source_path, "return { changed = true }\n").unwrap();
        let component = host.editor.component.as_ref().unwrap();
        assert!(component.agent_script_fault_current(&fault));
        assert_eq!(
            send(&mut host, Some(&fault)),
            Err(Text::AgentFaultChanged.plain().into())
        );
        std::fs::write(&source_path, "return {}\n").unwrap();

        let component = host.editor.component.as_mut().unwrap();
        component.document_epoch += 1;
        assert!(!component.agent_script_fault_current(&fault));
        assert_eq!(
            send(&mut host, Some(&fault)),
            Err(Text::AgentFaultChanged.plain().into())
        );

        let component = host.editor.component.as_mut().unwrap();
        let mut stale = fault;
        stale.document_epoch = component.document_epoch;
        stale.source.accepted_hash = "00".repeat(32);
        assert!(!component.agent_script_fault_current(&stale));
        assert!(component.agent_panel.attach_script_fault(stale.clone()));
        assert_eq!(
            send(&mut host, Some(&stale)),
            Err(Text::AgentFaultChanged.plain().into())
        );
        assert!(host.bridge.is_none());
        assert!(host.editor.agent_panel_document.is_none());
    }

    #[test]
    fn a_removed_attachment_refuses_send_before_starting_the_provider() {
        let mut host = super::super::tests::host("panel-asset-removed");
        host.editor.ai_listen = true;
        let component = host.editor.component.as_mut().unwrap();
        component.ai_workspace().prefs.allow_ai_connections = true;
        let root = component.ai_document().0.parent().unwrap();
        std::fs::create_dir_all(root.join("Assets")).unwrap();
        std::fs::write(
            root.join("Assets/Rail.obj"),
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        let mut store = AssetStore::open(root).unwrap();
        store.import("rail", "Assets/Rail.obj").unwrap();
        let attachment = AssetAttachment::from_reference(
            AssetReference::find(
                Some(&store),
                &BTreeMap::new(),
                None,
                None,
                "rail",
                AssetAttachmentCategory::Imported,
            )
            .unwrap(),
        );
        assert!(component.agent_panel.attach_asset(attachment.key.clone()));
        assert_eq!(
            host.start_panel_turn(
                &egui::Context::default(),
                Provider::Codex,
                "Use the attached asset".into(),
                Some(&attachment),
                None,
                None,
            ),
            Err(Text::AgentAssetChanged.plain().into())
        );
        assert_eq!(
            host.start_panel_turn(
                &egui::Context::default(),
                Provider::Codex,
                "Send without any asset".into(),
                None,
                None,
                None,
            ),
            Err(Text::AgentAssetChanged.plain().into())
        );
        assert!(host.bridge.is_none());
        assert!(host.editor.agent_panel_document.is_none());
    }

    #[test]
    fn prefab_attachment_is_rechecked_before_any_provider_or_bridge_start() {
        let mut host = super::super::tests::host("panel-prefab-replaced");
        host.editor.ai_listen = true;
        let id = "fixture-prefab";
        let scene = ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
        )
        .unwrap();
        let bytes = PrefabSource::from_selection(&scene, &scene.objects[0].id)
            .unwrap()
            .bytes()
            .unwrap();
        let file =
            |source: &str| PrefabFile::from_bytes(id.into(), source.into(), bytes.clone().into());

        let component = host.editor.component.as_mut().unwrap();
        component.ai_workspace().prefs.allow_ai_connections = true;
        let store = AssetStore::open(component.ai_document().0.parent().unwrap()).unwrap();
        *component.test_parts().1 = Some(store);
        component.test_adopt_prefabs(vec![file("Assets/Lantern.prefab")]);

        let attachment = AssetAttachment::from_reference(
            component
                .agent_asset_reference(id, AssetAttachmentCategory::Prefab)
                .unwrap(),
        );
        assert!(component.agent_panel.attach_asset(attachment.key.clone()));
        let ctx = egui::Context::default();
        let send = |host: &mut Host| {
            host.start_panel_turn(
                &ctx,
                Provider::Codex,
                "Use the attached prefab".into(),
                Some(&attachment),
                None,
                None,
            )
        };
        // The provider cache has never been initialized in this test.
        assert_eq!(
            send(&mut host),
            Err("Install Codex and sign in first.".into())
        );

        let component = host.editor.component.as_mut().unwrap();
        assert!(component
            .agent_panel
            .attach_asset(AssetAttachmentKey::asset(
                id.into(),
                AssetAttachmentCategory::Imported,
            )));
        let changed = || Err(Text::AgentAssetChanged.plain().into());
        assert_eq!(send(&mut host), changed());

        let component = host.editor.component.as_mut().unwrap();
        assert!(component.agent_panel.attach_asset(attachment.key.clone()));
        component.test_adopt_prefabs(vec![file("Assets/Replacement/Lantern.prefab")]);
        assert_eq!(send(&mut host), changed());

        let component = host.editor.component.as_mut().unwrap();
        component.test_adopt_prefabs(Vec::new());
        assert_eq!(send(&mut host), changed());
        assert!(host.bridge.is_none());
        assert!(host.editor.agent_panel_document.is_none());
    }

    #[test]
    fn material_attachment_rechecks_source_and_resolution_before_provider_start() {
        let mut host = super::super::tests::host("panel-material-replaced");
        host.editor.ai_listen = true;
        let id = "material-fixture";
        let material = |source: &str, bytes: &[u8]| {
            MaterialFile::from_bytes(id.into(), source.into(), bytes.into())
        };
        let solid = include_bytes!(
            "../../../../../examples/content/material-instances/Assets/Materials/Painted Metal.material.json"
        );
        let broken_instance = include_bytes!(
            "../../../../../examples/content/material-instances/Assets/Materials/Worn Red.material.json"
        );
        let source = "Assets/Paint.material.json";
        let component = host.editor.component.as_mut().unwrap();
        component.ai_workspace().prefs.allow_ai_connections = true;
        let store = AssetStore::open(component.ai_document().0.parent().unwrap()).unwrap();
        *component.test_parts().1 = Some(store);
        assert!(component
            .test_adopt_materials(vec![material(source, solid)])
            .is_empty());
        let attachment = AssetAttachment::from_reference(
            component
                .agent_asset_reference(id, AssetAttachmentCategory::Material)
                .unwrap(),
        );
        assert!(component.agent_panel.attach_asset(attachment.key.clone()));
        let ctx = egui::Context::default();
        let send = |host: &mut Host| {
            host.start_panel_turn(
                &ctx,
                Provider::Codex,
                "Apply my material".into(),
                Some(&attachment),
                None,
                None,
            )
        };
        assert_eq!(
            send(&mut host),
            Err("Install Codex and sign in first.".into())
        );
        let changed = || Err(Text::AgentAssetChanged.plain().into());
        for (files, broken) in [
            (
                vec![material("Assets/Moved/Paint.material.json", solid)],
                false,
            ),
            (vec![material(source, broken_instance)], true),
            (vec![], false),
        ] {
            let issues = host
                .editor
                .component
                .as_mut()
                .unwrap()
                .test_adopt_materials(files);
            assert_eq!(!issues.is_empty(), broken);
            assert_eq!(send(&mut host), changed());
        }
        assert!(host.bridge.is_none());
        assert!(host.editor.agent_panel_document.is_none());
    }

    #[test]
    fn sending_cannot_reenable_external_listening() {
        let mut host = super::super::tests::host("panel-off");
        host.editor.ai_listen = false;
        host.editor
            .component
            .as_mut()
            .unwrap()
            .ai_workspace()
            .prefs
            .allow_ai_connections = true;
        assert_eq!(
            host.start_panel_turn(
                &egui::Context::default(),
                Provider::Codex,
                "Test".into(),
                None,
                None,
                None,
            ),
            Err("Choose Start Listening in AI Connection first.".into())
        );
        assert!(host.bridge.is_none());
        assert!(host.editor.agent_panel_document.is_none());
    }
}
