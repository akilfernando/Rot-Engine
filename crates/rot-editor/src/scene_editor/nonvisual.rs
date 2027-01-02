//! Owner-thread progress independent of Wayland paint callbacks. No UI runs here.
use super::*;

#[derive(Default)]
pub(super) struct InputGate {
    pub human_pending: bool,
    pub(super) close_requested: bool,
    pub(super) close_handled: bool,
    bridge_serviced: bool,
}

impl InputGate {
    pub fn observe(&mut self, raw: &egui::RawInput, ctx: &egui::Context) {
        // eframe retains these raw events until an actual UI pass. Observe but
        // never consume/replay them; hidden Context::input events/time are stale.
        self.human_pending = !raw.dropped_files.is_empty()
            || raw.events.iter().any(|event| match event {
                egui::Event::WindowFocused(_) | egui::Event::PointerGone => false,
                egui::Event::PointerMoved(_) | egui::Event::MouseMoved(_) => {
                    ctx.input(|i| i.pointer.any_down())
                }
                egui::Event::ModifiersChanged(_) => false,
                _ => true,
            });
        self.close_requested = raw.viewport().close_requested();
        self.close_handled = false;
        self.bridge_serviced = false;
    }
}

impl Host {
    fn collect_native_close(&mut self, ctx: &egui::Context) {
        let retiring =
            self.editor.component_recovery_close.is_some() || self.component_replacement_pending();
        if self.input.close_requested
            && !self.input.close_handled
            && (retiring || self.editor.component.is_some())
        {
            // eframe can close a minimized window after logic alone.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.input.close_handled = true;
            if !retiring && self.editor.component_recovery_worker.is_none() {
                if let Some(component) = &mut self.editor.component {
                    if component.queue_native_close() {
                        ctx.request_repaint();
                    }
                }
            }
        }
        if retiring || self.editor.component_recovery_worker.is_some() {
            return;
        }
        if let Some(component) = &mut self.editor.component {
            if self.input.human_pending {
                component.defer_native_close_for_input();
            }
            component.resolve_native_close_without_ui(ctx);
            if component.take_recovery_close() {
                self.begin_component_close(ctx);
            }
        }
    }

    pub(super) fn logic_tick(&mut self, ctx: &egui::Context) {
        if self.editor.close_ready_to_exit {
            return;
        }
        self.collect_native_close(ctx);
        #[cfg(any(target_os = "linux", windows))]
        self.tick_agent_panel(ctx);
        #[cfg(any(target_os = "linux", windows))]
        let retiring =
            self.editor.component_recovery_close.is_some() || self.component_replacement_pending();
        #[cfg(any(target_os = "linux", windows))]
        if let Some(component) = &mut self.editor.component {
            let error = component.poll_script_create(ctx);
            #[cfg(windows)]
            let error = error.or_else(|| component.poll_material_create(ctx));
            if let Some(error) = error {
                if retiring {
                    self.editor.retiring_asset_error = Some(error);
                }
            }
            if retiring || component.waiting_to_close() {
                component.asset_import_frame(ctx, true);
            }
            component.poll_script_review(ctx, self.editor.ai_status.paused);
            component.poll_handoff(ctx);
        }
        #[cfg(any(target_os = "linux", windows))]
        if self.editor.component_recovery_close.is_some() || self.component_replacement_pending() {
            if let Some(component) = self
                .editor
                .component
                .as_mut()
                .filter(|component| component.requested_build_draining())
            {
                component.poll_build();
            }
        }
        #[cfg(any(unix, windows))]
        {
            self.poll_connection(ctx);
            if self
                .bridge
                .as_ref()
                .is_some_and(|bridge| !bridge.authority().live())
                || self
                    .editor
                    .component
                    .as_ref()
                    .is_some_and(|component| component.waiting_to_close())
            {
                self.poll_ai_publications(ctx);
                // A publication can release the last obligation this tick.
                // Transfer its receipt before recovery adopts or exits.
                self.poll_connection(ctx);
            }
        }
        // The preceding eframe paint attempt has submitted its uploads, even
        // when surface acquisition failed. Hidden logic can retire GPU owners.
        if let Some(render) = &self.editor.render {
            let live_views = self
                .editor
                .component
                .as_deref()
                .map_or(&[][..], |workspace| workspace.live_views());
            if let Err(error) = rot_render::maintain_views(render, ctx, live_views) {
                self.editor.error = format!("GPU asset maintenance failed: {error}");
            }
        }
        if self.editor.component_recovery_close.is_some() {
            self.editor.recovery.poll(ctx);
            self.editor.component_close_maintenance(ctx);
            return;
        }
        if self.input.close_requested
            && !self.input.close_handled
            && self.editor.component.is_none()
        {
            self.editor.close_ready_to_exit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.editor.recovery.poll(ctx);
        self.editor.poll_other_recovery(ctx);
        self.editor.process_recovery_ack();
        if self.component_replacement_pending() {
            return;
        }
        if let Some(component) = &mut self.editor.component {
            #[cfg(any(unix, windows))]
            component.poll_ai_scene_list();
            #[cfg(any(target_os = "linux", windows))]
            component.poll_ai_uses();
            #[cfg(any(target_os = "linux", windows))]
            component.poll_scene_requests(ctx, self.editor.ai_status.paused);
            component.poll_runtime(ctx);
            #[cfg(any(target_os = "linux", windows))]
            component.poll_build();
            #[cfg(any(unix, windows))]
            component.retire_ai_capture();
            if !self.input.human_pending && !self.editor.recovery.open {
                self.service_bridge(ctx);
            }
            self.editor.recovery_maintenance(ctx);
        }
        self.collect_native_close(ctx);
    }

    pub(super) fn service_bridge(&mut self, ctx: &egui::Context) {
        // Resolve the panel's Stop or close from this UI pass before dispatch.
        #[cfg(any(target_os = "linux", windows))]
        self.tick_agent_panel(ctx);
        #[cfg(not(any(unix, windows)))]
        let _ = ctx;
        #[cfg(any(unix, windows))]
        self.poll_connection(ctx);
        if self.input.close_requested
            || self
                .editor
                .component
                .as_ref()
                .is_some_and(|component| component.waiting_to_close())
        {
            return;
        }
        #[cfg(any(unix, windows))]
        self.keep_listening(ctx);
        #[cfg(unix)]
        self.grant_trusted_app();
        if self.input.bridge_serviced {
            return;
        }
        #[cfg(any(unix, windows))]
        if self.input.human_pending && !self.ai_waited_enough(ctx) {
            return;
        }
        self.input.bridge_serviced = true;
        #[cfg(any(unix, windows))]
        {
            self.poll_ai_publications(ctx);
            self.dispatch_ai_requests(ctx);
        }
    }

    /// The old workspace must finish previously authorized publication even
    /// when a close or replacement has disabled request dispatch.
    #[cfg(any(unix, windows))]
    fn poll_ai_publications(&mut self, ctx: &egui::Context) {
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = ctx;
        let Some(component) = &mut self.editor.component else {
            return;
        };
        #[cfg(any(target_os = "linux", windows))]
        {
            component.poll_asset_write(ctx, self.editor.ai_status.paused);
            component.poll_import_edits(ctx);
            component.poll_music_request(ctx, self.editor.ai_status.paused);
            component.poll_probe_bake(ctx, self.editor.ai_status.paused);
            component.poll_lighting_bake(ctx, self.editor.ai_status.paused);
            component.poll_visual_script_write(ctx);
        }
        #[cfg(unix)]
        {
            let grant = component
                .pending_save_peer()
                .and_then(|key| self.editor.ai_trust.save_grant(&key));
            component.poll_save(grant, self.editor.ai_status.paused);
        }
    }

    /// While the creator is mid-gesture or typing, an AI request waits up to a
    /// second; then it runs (and is refused if a drag is still going).
    #[cfg(any(unix, windows))]
    fn ai_waited_enough(&mut self, ctx: &egui::Context) -> bool {
        if self.bridge.as_mut().and_then(|b| b.waiting()).is_none() {
            self.editor.ai_wait = None;
            return false;
        }
        let since = *self
            .editor
            .ai_wait
            .get_or_insert_with(std::time::Instant::now);
        let waited = since.elapsed() >= std::time::Duration::from_secs(1);
        if !waited {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        waited
    }

    /// Serve AI requests: several per frame while they keep arriving, within a
    /// few milliseconds.
    #[cfg(any(unix, windows))]
    fn dispatch_ai_requests(&mut self, ctx: &egui::Context) {
        let budget = std::time::Instant::now() + std::time::Duration::from_millis(4);
        let mut served = 0;
        while let Some(bridge) = &mut self.bridge {
            let op = if served == 0 {
                bridge.waiting()
            } else {
                bridge.wait_for_request(budget)
            };
            if op.is_none() {
                break;
            }
            self.editor.ai_wait = None;
            self.dispatch_one_ai_request(ctx);
            // An external peer can enter or leave Prefab Mode within this batch.
            #[cfg(any(target_os = "linux", windows))]
            self.fence_panel_document();
            served += 1;
            if std::time::Instant::now() >= budget {
                break;
            }
        }
        if served > 0 {
            ctx.request_repaint();
        }
    }

    #[cfg(any(unix, windows))]
    fn dispatch_one_ai_request(
        &mut self,
        #[cfg_attr(windows, allow(unused_variables))] ctx: &egui::Context,
    ) {
        if let Some(bridge) = &mut self.bridge {
            bridge.dispatch_request(|nonce, op, args, mut lease| {
                if self.editor.ai_status.paused && !ai_indicator::read_only(op) {
                    // rot-mcp holds the call and asks again until resumed.
                    lease.respond(json!({"ok":false,"error":{"code":"ai_paused","message":"The creator paused AI edits."}}));
                    return;
                }
                let token = self.editor.scene_guard_token(nonce);
                let generation = self.editor.generation;
                let Some(component) = &mut self.editor.component else {
                    lease.respond(json!({"ok":false,"error":{"code":"scene_unavailable","message":"Open a scene before sending scene commands."}}));
                    return;
                };
                lease.track_work(ai_indicator::reports_edit(op));
                let authority = lease.authority();
                #[cfg(any(target_os = "linux", windows))]
                if op == rot_support::agent_brief::PROGRESS {
                    let owner=authority.as_ref().and_then(|a|a.client_name());
                    lease.run_immediate(||{
                        let result=component.agent_panel.goal_progress(owner.as_deref(),&token,component.ai_document().2,&args);
                        component.ai_response(&token,result)
                    });
                    return;
                }
                #[cfg(any(target_os = "linux", windows))]
                if component.agent_panel.goal_pass_ended() && !ai_indicator::read_only(op)
                    && authority.as_ref().and_then(|a|a.client_name()).as_deref()==component.agent_panel.active_app() {
                    lease.respond(component.ai_response(&token,Err(("pass_ended".into(),"End this turn. The editor has the result.".into()))));
                    return;
                }
                #[cfg(any(target_os = "linux", windows))]
                if op == rot_support::agent_brief::REQUEST || (component.agent_panel.brief_pending() && !ai_indicator::read_only(op)) {
                    let owner = authority.as_ref().and_then(|a| a.client_name());
                    if op == rot_support::agent_brief::REQUEST {
                        lease.run_immediate(|| {
                            let result = component.agent_panel.propose_brief(owner.as_deref(), &token,
                                component.document_epoch, component.ai_document().2, &args);
                            component.ai_response(&token,result)
                        });
                        return;
                    }
                    if owner.is_some() && owner.as_deref() == component.agent_panel.active_app() {
                        lease.respond(component.ai_response(&token,Err(("awaiting_answers".into(),"End the turn and wait for Start.".into()))));
                        return;
                    }
                }
                #[cfg(any(target_os = "linux", windows))]
                if op == "asset_find_uses" {
                    component.dispatch_ai_uses(ctx,&token,&args,lease);
                    return;
                }
                if op == "project_scene_list" {
                    component.dispatch_ai_scene_list(ctx, &token, &args, lease);
                    return;
                }
                if matches!(op, "asset_reveal_request" | "scene_object_reveal_request") {
                    #[cfg(any(target_os = "linux", windows))]
                    component.dispatch_handoff(ctx, &token, op, &args, lease);
                    #[cfg(not(any(target_os = "linux", windows)))]
                    {
                        let message = if op == "scene_object_reveal_request" {
                            "Object reveal requests are available in the Linux and Windows editors. Select the object in Hierarchy here."
                        } else {
                            "Asset reveal requests are available in the Linux and Windows editors. Select the asset in Assets here."
                        };
                        lease.respond(json!({"ok":false,"error":{
                            "code":"unsupported_platform", "message":message
                        }}));
                    }
                    return;
                }
                if op == "project_scene_create_request" {
                    #[cfg(any(target_os = "linux", windows))]
                    component.dispatch_scene_create(ctx, &token, &args, lease);
                    #[cfg(not(any(target_os = "linux", windows)))]
                    lease.respond(json!({"ok":false,"error":{
                        "code":"unsupported_platform",
                        "message":"New scene requests are available in the Linux and Windows editors. Use File → New Scene here."
                    }}));
                    return;
                }
                if op == "project_scene_open_request" {
                    #[cfg(any(target_os = "linux", windows))]
                    component.dispatch_scene_open(ctx, &token, &args, lease);
                    #[cfg(not(any(target_os = "linux", windows)))]
                    lease.respond(json!({"ok":false,"error":{
                        "code":"unsupported_platform",
                        "message":"Scene open requests are available in the Linux and Windows editors. Use File → Project Scenes here."
                    }}));
                    return;
                }
                if matches!(op, "creation_build_request" | "creation_build_request_inspect") {
                    #[cfg(any(target_os = "linux", windows))]
                    if op == "creation_build_request" {
                        component.dispatch_build_request(&token, &args, lease);
                    } else {
                        lease.respond(component.inspect_build_request(&token, &args));
                    }
                    #[cfg(not(any(target_os = "linux", windows)))]
                    lease.respond(json!({"ok":false,"error":{
                        "code":"unsupported_platform",
                        "message":"Build requests are available in the Linux and Windows editors. Use File → Build here."
                    }}));
                    return;
                }
                if op == "play_check_refresh_request" {
                    #[cfg(any(target_os = "linux", windows))]
                    component.dispatch_play_check_refresh(ctx, &token, &args, lease);
                    #[cfg(not(any(target_os = "linux", windows)))]
                    lease.respond(json!({"ok":false,"error":{
                        "code":"unsupported_platform",
                        "message":"Reviewed refresh requests are available in the Linux and Windows editors. Use Window → Play Checks here."
                    }}));
                    return;
                }
                if op == "visual_script_source_propose" {
                    #[cfg(any(target_os = "linux", windows))]
                    component.dispatch_script_proposal(
                        super::project_assets::ReviewedScriptKind::VisualScript,
                        ctx,
                        &token,
                        &args,
                        lease,
                    );
                    #[cfg(not(any(target_os = "linux", windows)))]
                    lease.respond(json!({"ok":false,"error":{
                        "code":"unsupported_platform",
                        "message":"Reviewed Visual Script proposals are available in the Linux and Windows editors."
                    }}));
                    return;
                }
                if matches!(op, "lua_script_source_inspect" | "lua_script_source_propose") {
                    #[cfg(any(target_os = "linux", windows))]
                    if op == "lua_script_source_inspect" {
                        if !lease.is_expired() {
                            lease.respond(component.inspect_lua_source(&token, &args));
                        }
                    } else {
                        component.dispatch_script_proposal(
                            super::project_assets::ReviewedScriptKind::Lua,
                            ctx,
                            &token,
                            &args,
                            lease,
                        );
                    }
                    #[cfg(not(any(target_os = "linux", windows)))]
                    lease.respond(json!({"ok":false,"error":{
                        "code":"unsupported_platform",
                        "message":"Reviewed Lua proposals are available in the Linux and Windows editors."
                    }}));
                    return;
                }
                #[cfg(unix)]
                if matches!(op, "scene_save" | "scene_persistence_inspect") {
                    let grant = authority.as_ref().and_then(crate::bridge::Authority::key)
                        .and_then(|key| self.editor.ai_trust.save_grant(&key));
                    if op == "scene_save" {
                        component.dispatch_save(ctx, &token, args, grant, lease);
                    } else {
                        lease.respond(component.inspect_persistence(&token, &args, grant));
                    }
                    return;
                }
                #[cfg(any(target_os = "linux", windows))]
                match op {
                    "visual_script_source_inspect" => {
                        if !lease.is_expired() {
                            lease.respond(component.inspect_visual_script_source(&token, &args));
                        }
                        return;
                    }
                    "visual_script_source_replace" => {
                        component.dispatch_visual_script_replace(&token, &args, lease);
                        return;
                    }
                    _ => {}
                }
                #[cfg(target_os = "linux")]
                if super::component_workspace::asset_writes::supported(op) {
                    component.dispatch_asset_write(&token, op, &args, lease);
                    return;
                }
                #[cfg(any(target_os = "linux", windows))]
                if matches!(op, "lua_script_create" | "visual_script_create") {
                    component.dispatch_script_create(&token, op, &args, lease);
                    return;
                }
                #[cfg(target_os = "linux")]
                if op == "asset_import_scale" {
                    let response = component.dispatch_asset_project_op(&token, op, &args);
                    if !lease.is_expired() {
                        lease.respond(response);
                    }
                    return;
                }
                #[cfg(not(any(target_os = "linux", windows)))]
                if matches!(op, "lua_script_create" | "visual_script_create") {
                    lease.respond(json!({"ok":false,"error":{"code":"unsupported_platform","message":"Script starter creation is available in the Linux and Windows editors."}}));
                    return;
                }
                #[cfg(any(target_os = "linux", windows))]
                if matches!(op, "terrain_create" | "terrain_sculpt" | "terrain_settings") {
                    component.dispatch_terrain_job(&token, &args, lease, op);
                    return;
                }
                #[cfg(any(target_os = "linux", windows))]
                if super::component_workspace::music_mcp::supported(op) {
                    component.dispatch_music_request(ctx, &token, op, &args, lease);
                    return;
                }
                #[cfg(any(target_os = "linux", windows))]
                if op == "scene_reflection_probe_bake" {
                    component.dispatch_probe_bake(ctx, &token, &args, lease);
                    return;
                }
                #[cfg(any(target_os = "linux", windows))]
                if op == "scene_light_probe_bake" {
                    component.dispatch_light_probe_bake(ctx, &token, &args, lease);
                    return;
                }
                #[cfg(any(target_os = "linux", windows))]
                if op == "scene_lighting_bake" {
                    component.dispatch_lighting_bake(ctx, &token, &args, lease);
                    return;
                }
                #[cfg(windows)]
                if op == "scene_material_set" && args.get("parent").is_some() {
                    component.dispatch_material_create(&token, &args, lease);
                    return;
                }
                let app = lease.client_display_name();
                lease.run_immediate(|| {
                    if matches!(
                        op,
                        "viewport_inspect"
                            | "viewport_frame"
                            | "viewport_capture_start"
                            | "viewport_capture_inspect"
                            | "viewport_capture_pick"
                    ) {
                        if let Some(authority) = &authority {
                            component.ai_capture_command(authority, &token, op, &args)
                        } else {
                            json!({"ok":false,"error":{"code":"unauthorized","message":"AI connection ended."}})
                        }
                    } else {
                        let epoch = component.document_epoch;
                        let mut response = component.ai_command_from_app(&token, op, &args, app);
                        #[cfg(any(target_os = "linux", windows))]
                        if component.agent_panel.running_goal_pass() && response["ok"]==true
                            && component.agent_panel.goal_owner(authority.as_ref().and_then(|a|a.client_name()).as_deref()) {
                            component.track_goal_revision(true);
                            component.agent_panel.observe_goal_operation(op,&mut response["result"]);
                        }
                        if component.document_epoch != epoch {
                            response["result"]["session_token"] = json!(SceneEditor::document_guard_token(nonce, generation, component.document_epoch));
                        }
                        response
                    }
                });
            });
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use rot_scene::component_scene::{ComponentScene, ComponentSession};

    fn v23_host(id: &str) -> (tempfile::TempDir, Host) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::authored_empty(id)).unwrap(),
        )
        .unwrap();
        scene.id = id.to_owned();
        scene.save_new(&path).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        (
            dir,
            Host {
                editor: SceneEditor::with_component_for_test(path, session),
                input: Default::default(),
                bridge: None,
            },
        )
    }

    #[test]
    fn paused_ai_holds_writes_and_permits_read_only_inspections() {
        let ctx = egui::Context::default();
        let (dir, mut host) = v23_host("paused-ai");
        host.editor.ai_status.paused = true;
        let (bridge, mut inspect) = crate::bridge::queued_test_bridge(
            json!({"operation":"scene_inspect","arguments":{}}),
            Instant::now() + Duration::from_secs(10),
        );
        host.bridge = Some(bridge);
        host.service_bridge(&ctx);
        assert_eq!(inspect().unwrap()["ok"], true);

        #[cfg(target_os = "linux")]
        {
            std::fs::create_dir_all(dir.path().join("Assets")).unwrap();
            std::fs::write(dir.path().join("Assets/Example.lua"), "return {}").unwrap();
            let (store, _) = rot_assets::AssetStore::open_project(dir.path()).unwrap();
            let id = store
                .infos()
                .find(|info| info.source == "Assets/Example.lua")
                .unwrap()
                .id
                .clone();
            *host.editor.component.as_mut().unwrap().test_parts().1 = Some(store);
            assert!(!ai_indicator::reports_edit("asset_find_uses"));
            assert!(ai_indicator::reports_edit("asset_import_scale"));
            let deadline = Instant::now() + Duration::from_secs(8);
            let (bridge, mut reply) = crate::bridge::queued_test_bridge(
                json!({"operation":"asset_find_uses","arguments":{"asset_id":id}}),
                deadline,
            );
            host.bridge = Some(bridge);
            host.input.bridge_serviced = false;
            host.service_bridge(&ctx);
            let report = loop {
                host.editor.component.as_mut().unwrap().poll_ai_uses();
                if let Some(value) = reply() {
                    break value;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            };
            assert_eq!(report["result"]["asset_id"], id, "{report}");
            assert_eq!(report["result"]["partial"], false);
        }

        let token = host
            .editor
            .scene_guard_token(&host.editor.connection_incarnation);
        let (bridge, mut write) = crate::bridge::queued_test_bridge(
            json!({"operation":"scene_display_set","arguments":{
                "expected_session_token":token,"expected_revision":"0",
                "display":{"type":"legacy_sdr"}}}),
            Instant::now() + Duration::from_secs(10),
        );
        host.bridge = Some(bridge);
        host.input.bridge_serviced = false;
        host.service_bridge(&ctx);
        assert_eq!(write().unwrap()["error"]["code"], "ai_paused");
    }

    #[test]
    fn input_gate_holds_bridge_while_human_input_or_close_is_pending() {
        let ctx = egui::Context::default();
        let (_dir, mut host) = v23_host("input-gate");
        let token = host
            .editor
            .scene_guard_token(&host.editor.connection_incarnation);
        let (bridge, mut observe) = crate::bridge::queued_test_bridge(
            json!({"operation":"scene_display_set","arguments":{
                "expected_session_token":token,"expected_revision":"0",
                "display":{"type":"legacy_sdr"}}}),
            Instant::now() + Duration::from_secs(10),
        );
        host.bridge = Some(bridge);
        let raw = egui::RawInput {
            events: vec![egui::Event::Text("typing".into())],
            ..Default::default()
        };
        host.input.observe(&raw, &ctx);
        host.service_bridge(&ctx);
        assert!(observe().is_none(), "human typing holds AI writes");

        let mut close_raw = egui::RawInput::default();
        close_raw
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        host.input.observe(&close_raw, &ctx);
        host.service_bridge(&ctx);
        assert!(observe().is_none(), "close request holds AI writes");
    }
}
