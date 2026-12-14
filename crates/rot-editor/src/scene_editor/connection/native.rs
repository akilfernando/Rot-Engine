//! Human-only controls over Host authority. No CLI/configuration side effects.
use super::*;
use crate::strings::Text;

#[derive(Clone, Default)]
pub(super) struct NativeUi {
    open: bool,
    activity: bool,
    return_focus: Option<egui::Id>,
    panel_focus: Option<egui::Id>,
    preview: Option<Preview>,
    focus_cancel: bool,
    notice: String,
}

/// Local human-visible readback only. These are concurrency guards, never the
/// private Bridge capability. Observing before launch does not select an owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SceneObservation {
    pub(super) session_token: String,
    pub(super) revision: String,
    pub(super) scene_id: String,
    pub(super) incarnation: String,
    pub(super) project_generation: String,
    pub(super) owner: Option<(String, u32)>,
    pub(super) connection_state: &'static str,
}

#[derive(Clone)]
struct Preview {
    observation: SceneObservation,
    incarnation: String,
    generation: String,
    locator: Option<PathBuf>,
    owner: Option<(String, u32)>,
}

impl Host {
    /// Supported local observation, including when no listener/adapter exists.
    /// Does not dispatch a tool, start a listener, approve or claim an owner.
    pub(super) fn native_scene_observation(&self) -> SceneObservation {
        let (scene_id, revision) = self.editor.component.as_ref().map_or(("", 0), |component| {
            let (_, id, revision) = component.ai_document();
            (id, revision)
        });
        SceneObservation {
            session_token: self
                .editor
                .scene_guard_token(&self.editor.connection_incarnation),
            revision: revision.to_string(),
            scene_id: scene_id.to_owned(),
            incarnation: self.editor.connection_incarnation.clone(),
            project_generation: self.editor.connection_generation.clone(),
            owner: self.pending_adapter(),
            connection_state: self.connection_state(),
        }
    }

    fn scene_observation_ui(ui: &mut egui::Ui, observation: &SceneObservation, prefix: &str) {
        ui.label(format!("{prefix}Session: {}", observation.session_token));
        ui.label(format!("{prefix}Scene version: {}", observation.revision));
        ui.label(format!(
            "{prefix}Seen from: {} · {}",
            observation.connection_state,
            observation.owner.as_ref().map_or_else(
                || "No AI app seen yet".into(),
                |(owner, pid)| format!("{owner} · process {pid}")
            )
        ));
        ui.label(Text::ReadOnlySceneIdentifiers.plain());
    }

    fn binding_preview(&self) -> Preview {
        Preview {
            observation: self.native_scene_observation(),
            incarnation: self.editor.connection_incarnation.clone(),
            generation: self.editor.connection_generation.clone(),
            locator: self
                .bridge
                .as_ref()
                .map(crate::bridge::Bridge::locator_path),
            owner: self.pending_adapter(),
        }
    }

    fn confirm_binding(&mut self, preview: Preview, ctx: &egui::Context) -> bool {
        if preview.observation != self.native_scene_observation()
            || preview.incarnation != self.editor.connection_incarnation
            || preview.generation != self.editor.connection_generation
            || preview.locator
                != self
                    .bridge
                    .as_ref()
                    .map(crate::bridge::Bridge::locator_path)
            || preview.owner != self.pending_adapter()
            || self.editor.recovery_transition.is_some()
            || self.editor.close_in_progress()
        {
            return false;
        }
        match preview.owner {
            Some(owner) => self.approve_adapter(&owner),
            None if self.bridge.is_none() => {
                if self.connect_adapter(ctx).is_err() {
                    return false;
                }
                self.editor.ai_listen = true;
                true
            }
            None => false,
        }
    }

    pub(in crate::scene_editor) fn native_connection_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let id = egui::Id::unique(("native_ai_connection", &self.editor.connection_incarnation));
        let mut state = ctx
            .data_mut(|data| data.get_temp::<NativeUi>(id))
            .unwrap_or_default();
        let toggled = std::mem::take(&mut self.editor.ai_connection_requested);
        if toggled {
            state.open = !state.open;
            if state.open {
                state.return_focus = ctx.memory(|memory| memory.focused());
            }
            if let Some(component) = &mut self.editor.component {
                component.release_input(&ctx);
            }
        }
        if state.open {
            let available = ui.available_size();
            let side_width = (available.x * 0.34).clamp(310.0, 416.0);
            let dock_id = id.with("dock");
            // Keep at least the editor's supported 960-point width for the dock.
            // The same ID keeps keyboard focus when the panel changes sides.
            let panel = if available.x - side_width >= 960.0 {
                egui::Panel::right(dock_id).exact_size(side_width)
            } else {
                egui::Panel::top(dock_id).exact_size((available.y * 0.52).min(280.0))
            };
            panel
                .resizable(false)
                .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::same(14)))
                .show(ui, |ui| {
                    // Escape clears focus before the UI pass. Only consume it
                    // for a control inside this panel, behind no other popup.
                    if state.preview.is_none()
                        && !egui::Popup::is_any_open(&ctx)
                        && state
                            .panel_focus
                            .is_some_and(|id| ui.memory(|m| m.had_focus_last_frame(id)))
                        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                    {
                        state.open = false;
                        ctx.request_repaint();
                        return;
                    }
                    ui.horizontal(|ui| {
                        ui.heading(if state.activity {
                            Text::AiActivity.plain()
                        } else {
                            Text::AiConnection.plain()
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let close = ui
                                .button(Text::CloseErrorDetails.plain())
                                .on_hover_text(Text::CloseAiConnection.plain());
                            if toggled {
                                close.request_focus();
                            }
                            crate::editor_theme::paint_focus_ring(ui, &close);
                            if close.clicked() {
                                state.open = false;
                                ctx.request_repaint();
                            }
                            let activity = ui.button(if state.activity {
                                Text::AiActivityBack.plain()
                            } else {
                                Text::AiActivity.plain()
                            });
                            crate::editor_theme::paint_focus_ring(ui, &activity);
                            if activity.clicked() {
                                state.activity = !state.activity;
                                activity.request_focus();
                                ctx.request_repaint();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if state.activity {
                        egui::ScrollArea::vertical()
                            .id_salt("recent_activity")
                            .show(ui, |ui| {
                                if let Some(component) = &mut self.editor.component {
                                    component.show_ai_activity(ui);
                                }
                            });
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("connection_settings")
                            .show(ui, |ui| {
                                #[cfg(any(target_os = "linux", windows))]
                                if let Some(component) = &mut self.editor.component {
                                    component.agent_panel.show_goal(ui);
                                    component.show_script_review_entry(ui);
                                    component.show_build_review_entry(ui);
                                    component.show_play_check_refresh_request(ui);
                                    if component.show_scene_request(ui) {
                                        state.open = false;
                                        ctx.request_repaint();
                                    }
                                    if component.show_handoff(ui) {
                                        state.open = false;
                                        state.return_focus = None;
                                        ctx.request_repaint();
                                    }
                                }
                                self.connection_status_ui(ui);
                                self.binding_controls_ui(ui, &mut state);
                            });
                    }
                    state.panel_focus = ui.memory(|m| m.focused()).filter(|id| {
                        ctx.read_response(*id)
                            .is_some_and(|response| ui.max_rect().contains(response.rect.center()))
                    });
                });
        }
        if !state.open {
            state.panel_focus = None;
            state.activity = false;
            state.preview = None;
            if let Some(return_focus) = state.return_focus.take() {
                // Closing the panel must not also activate the restored control.
                ctx.input_mut(|input| {
                    let space = input.key_pressed(egui::Key::Space);
                    input.events.retain(|event| {
                        !(matches!(
                            event,
                            egui::Event::Key {
                                key: egui::Key::Enter | egui::Key::Space,
                                pressed: true,
                                ..
                            }
                        ) || space && matches!(event, egui::Event::Text(text) if text == " "))
                    });
                });
                ctx.memory_mut(|memory| memory.request_focus(return_focus));
            }
        }
        #[cfg(any(target_os = "linux", windows))]
        if let Some(component) = &mut self.editor.component {
            component.show_script_review(&ctx);
        }
        ctx.data_mut(|data| data.insert_temp(id, state));
    }

    pub(super) fn binding_controls_ui(&mut self, ui: &mut egui::Ui, state: &mut NativeUi) {
        let ctx = ui.ctx().clone();
        if let Some((bridge, request)) = self.bridge.as_mut().and_then(|bridge| {
            let request = bridge.browser_request()?;
            Some((bridge, request))
        }) {
            ui.separator();
            ui.heading(Text::NativeApprovePendingBrowserFor.plain());
            ui.label(format!("Browser verification code: {}", &request.id[..12]));
            ui.label(&request.context);
            if request.binding.is_some() {
                ui.label(Text::NativeCompareThisCodeWith.plain());
                ui.label(Text::NativeNativeApprovalLetsThisBrowser.plain());
                ui.label(Text::NativePendingRequestsExpireAfter.plain());
            } else {
                ui.label(Text::NativeCompareThisCodeWith.plain());
                ui.label(Text::NativeApprovalLetsThisBrowser.plain());
                ui.label(Text::NativePendingRequestsExpireAfter.plain());
            }
            if ui.button(Text::AllowBrowserOnce.plain()).clicked()
                && bridge.approve_browser(&request)
            {
                state.open = false;
            }
            if ui.button(Text::DenyPendingBrowser.plain()).clicked() {
                bridge.deny_browser();
            }
        }

        ui.add_space(4.0);
        let allowed = self
            .editor
            .component
            .as_ref()
            .is_some_and(|component| component.ai_listening_allowed());
        let action = if self.bridge.is_none() && allowed {
            Some(Text::AiStartListening)
        } else if self.pending_adapter().is_some() {
            Some(Text::AiReviewRequest)
        } else {
            None
        };
        if let Some(action) = action {
            if crate::editor_theme::primary_button(ui, action.plain()).clicked() {
                state.preview = Some(self.binding_preview());
                state.focus_cancel = true;
                state.notice.clear();
            }
        }
        if self
            .bridge
            .as_ref()
            .is_some_and(|bridge| bridge.authority().live())
        {
            let stop = ui.button(Text::AiStopListening.plain());
            crate::editor_theme::paint_focus_ring(ui, &stop);
            if stop.clicked() {
                state.preview = None;
                self.editor.ai_listen = false;
                self.disconnect_adapter();
            }
        }
        let peers = self
            .bridge
            .as_ref()
            .map(crate::bridge::Bridge::approved_peers)
            .unwrap_or_default();
        let now = std::time::Instant::now();
        for peer in &peers {
            ui.push_id(&peer.key, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let name = ai_indicator::display_peer(peer);
                    if peers.iter().filter(|other| other.app == peer.app).count() > 1 {
                        ui.label(
                            Text::AiAppProcess
                                .plain()
                                .replace("{app}", &name)
                                .replace("{pid}", &peer.key.1.to_string()),
                        );
                    } else {
                        ui.label(name);
                    }
                    let pulse = std::time::Duration::from_millis(1200);
                    let recent = peer
                        .activity
                        .map(|last| now.saturating_duration_since(last))
                        .filter(|elapsed| *elapsed < pulse);
                    if let Some(elapsed) = recent {
                        ctx.request_repaint_after(pulse - elapsed);
                    }
                    ui.weak(if recent.is_some() {
                        Text::AiEditing.plain()
                    } else {
                        Text::Connected.plain()
                    });
                    let disconnect = ui
                        .button(Text::Disconnect.plain())
                        .on_hover_text(Text::AiDisconnectApp.plain());
                    crate::editor_theme::paint_focus_ring(ui, &disconnect);
                    if disconnect.clicked() {
                        self.disconnect_ai_peer(&peer.key);
                    }
                });
            });
        }
        if !peers.is_empty() {
            ui.checkbox(
                &mut self.editor.ai_status.paused,
                Text::PauseAiEdits.plain(),
            );
        }
        if !state.notice.is_empty() {
            ui.label(&state.notice);
        }
        if ui
            .button(Text::ConnectAnAiApp.plain())
            .on_hover_text(Text::NativeAddRotEngineTo.plain())
            .clicked()
        {
            self.editor.ai_apps.show();
        }
        #[cfg(any(target_os = "linux", windows))]
        self.session_grants_ui(ui);
        self.trusted_apps_ui(ui);
        ui.add_space(8.0);
        ui.separator();
        let preferences = if let Some(component) = &mut self.editor.component {
            component.ai_workspace()
        } else {
            &mut self.editor.workspace
        };
        preferences.lua_review_preference(ui);
        let mut allow = preferences.prefs.allow_ai_connections;
        if ui
            .checkbox(&mut allow, Text::AllowAiAppsToConnect.plain())
            .on_hover_text(Text::NativeWhenOffThisEditor.plain())
            .changed()
        {
            preferences.prefs.allow_ai_connections = allow;
            preferences.changed();
            preferences.flush();
            if !allow {
                state.preview = None;
                self.disconnect_adapter();
            }
        }
        // Details for troubleshooting a connection, kept out of the way.
        ui.collapsing(Text::Diagnostics.plain(), |ui| {
            ui.label(format!("Scene file: {}", self.editor.document_label()));
            ui.label(format!(
                "Scene ID: {}",
                self.native_scene_observation().scene_id
            ));
            ui.label(format!(
                "Editor session: {}",
                self.editor.connection_incarnation
            ));
            Self::scene_observation_ui(ui, &self.native_scene_observation(), "");
            if let Some(bridge) = &self.bridge {
                ui.label(format!("Listening at: {}", bridge.locator_path().display()));
            }
            if let Some((_, pid)) = self.pending_adapter() {
                ui.label(format!("AI app process: {pid}"));
            }
        });
        if let Some(preview) = state.preview.clone() {
            egui::Modal::new(egui::Id::unique((
                "ai_binding_consent",
                &preview.incarnation,
            )))
            .show(&ctx, |ui| {
                ui.heading(if preview.owner.is_some() {
                    Text::AllowThisAiApp.plain()
                } else {
                    Text::StartListeningForAiApps.plain()
                });
                ui.label(format!(
                    "It can read and change {} until it disconnects.",
                    self.editor.document_label()
                ));
                if let Some((_, pid)) = &preview.owner {
                    ui.weak(format!("AI app process {pid}"));
                }
                let (cancel, confirm) = ui
                    .horizontal_wrapped(|ui| {
                        let cancel = ui.button(Text::ComponentCancel.plain());
                        let confirm = crate::editor_theme::primary_button(
                            ui,
                            if preview.owner.is_some() {
                                "Allow"
                            } else {
                                "Start"
                            },
                        );
                        (cancel, confirm)
                    })
                    .inner;
                if state.focus_cancel {
                    cancel.request_focus();
                    state.focus_cancel = false;
                }
                let escape = ui
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                if cancel.clicked() || escape {
                    state.preview = None;
                } else if confirm.clicked() {
                    // Taking the frozen preview consumes consent, even on stale refusal.
                    let accepted = self.confirm_binding(state.preview.take().unwrap(), &ctx);
                    state.notice = if accepted {
                        ""
                    } else {
                        Text::NativeTheRequestChangedOr.plain()
                    }
                    .into();
                }
            });
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn closing_connection_with_a_key_does_not_activate_the_restored_control() {
        let mut host = super::super::tests::host("connection-key-handoff");
        let ctx = egui::Context::default();
        let focus = egui::Id::unique("restored_editor_control");
        let draw = |host: &mut Host, events| {
            let mut result = (false, false);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    host.native_connection_ui(ui);
                    let (_, rect) = ui.allocate_space(egui::vec2(80., 24.));
                    let editor_control = ui.interact(rect, focus, egui::Sense::click());
                    result = (editor_control.has_focus(), editor_control.clicked());
                },
            );
            output.textures_delta.clear();
            result
        };
        for key in [egui::Key::Enter, egui::Key::Space] {
            ctx.memory_mut(|memory| memory.request_focus(focus));
            host.editor.ai_connection_requested = true;
            assert_eq!(draw(&mut host, vec![]), (false, false));
            let event = |pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            assert_eq!(draw(&mut host, vec![event(true)]), (true, false));
            draw(&mut host, vec![event(false)]);
        }
        assert!(!host.editor.ai_listen);
        assert!(host.bridge.is_none());
    }

    fn paint(
        host: &mut Host,
        ctx: &egui::Context,
        state: &mut NativeUi,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Pos2)> {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600., 1200.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                host.connection_status_ui(ui);
                host.binding_controls_ui(ui, state);
            },
        );
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) => Some((
                    text.galley.job.text.clone(),
                    text.pos + text.galley.size() * 0.5,
                )),
                _ => None,
            })
            .collect()
    }

    fn click(host: &mut Host, ctx: &egui::Context, state: &mut NativeUi, label: &str) {
        let painted = paint(host, ctx, state, vec![]);
        let pos = painted
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("missing {label}: {painted:?}"))
            .1;
        paint(
            host,
            ctx,
            state,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        paint(
            host,
            ctx,
            state,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }

    fn disk_bytes(host: &Host) -> Vec<u8> {
        let path = host.editor.component.as_ref().unwrap().ai_document().0;
        std::fs::read(path).unwrap()
    }

    #[test]
    fn connection_keeps_the_narrow_dock_and_keyboard_controls_usable() {
        use egui::accesskit::{Role, TreeUpdate};
        use rot_scene::component_scene::{ComponentScene, ObjectNode};
        use rot_scene::{Scene, Session, Transform};

        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::editor_theme::configure(&ctx);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("layout.scene.json");
        let mut scene = ComponentScene::from_legacy(
            &Session::new(Scene::authored_empty("connection-layout")).unwrap(),
        )
        .unwrap();
        scene.objects.push(ObjectNode {
            id: "sun".into(),
            name: "Sun".into(),
            enabled: true,
            parent: None,
            tags: vec![],
            layer: 0,
            layer_generation: 0,
            transform: Transform {
                rotation: [-0.6, -1.1, 0.0],
                ..Default::default()
            },
            components: vec![
                component_inspector::AddComponent::DirectionalLight.instance("sunlight".into())
            ],
        });
        scene.save_new(&path).unwrap();
        let mut host = Host {
            editor: SceneEditor::with_component_for_test(
                path.clone(),
                ComponentSession::open(path).unwrap(),
            ),
            input: Default::default(),
            bridge: None,
        };
        let updated = host.editor.component.as_mut().unwrap().ai_command_from_app(
            "guard",
            "scene_rename",
            &json!({
                "expected_session_token": "guard",
                "expected_revision": "0",
                "object_id": "sun",
                "name": "Edited Sun",
            }),
            Some("Codex".into()),
        );
        assert_eq!(updated["ok"], true, "{updated}");
        let mut draw = |width, height, events| {
            let mut dock_width = 0.0;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, height),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    host.native_connection_ui(ui);
                    dock_width = ui.available_width();
                    let editor = &mut host.editor;
                    let component = editor.component.as_mut().unwrap();
                    component.show(ui, &editor.ai_status, false);
                    if std::mem::take(&mut component.request_connection) {
                        editor.ai_connection_requested = true;
                    }
                },
            );
            output.textures_delta.clear();
            (dock_width, output.platform_output.accesskit_update.unwrap())
        };
        let button_id = |tree: &TreeUpdate, label| {
            tree.nodes
                .iter()
                .find(|(_, node)| node.role() == Role::Button && node.label() == Some(label))
                .unwrap()
                .0
        };
        let assert_clickable = |tree: &TreeUpdate, role, label| {
            let (_, node) = tree
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == role && node.label().or_else(|| node.value()) == Some(label)
                })
                .unwrap_or_else(|| panic!("missing {label}"));
            let bounds = node.bounds().unwrap();
            let rect = egui::Rect::from_min_max(
                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
            );
            assert!(
                ctx.interactive_rects_last_pass().contains(&rect),
                "the full {label} hit box must be clickable: {rect:?}"
            );
        };
        let key = |key, modifiers| {
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]
        };
        let (_, closed) = draw(960.0, 1080.0, vec![]);
        assert_clickable(&closed, Role::Button, Text::ComponentOptions.plain());
        let opener = button_id(&closed, Text::AiConnection.plain());
        draw(
            960.0,
            1080.0,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Focus,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: opener,
                    data: None,
                },
            )],
        );
        draw(960.0, 1080.0, key(egui::Key::Enter, egui::Modifiers::NONE));
        let (width, open) = draw(960.0, 1080.0, vec![]);
        assert_eq!(
            width, 960.0,
            "AI Connection must leave the narrow dock its width"
        );
        assert_clickable(&open, Role::ComboBox, Text::AssetAllTypes.plain());
        assert_clickable(&open, Role::Button, Text::ComponentOptions.plain());
        let close = open.focus;
        assert!(open.nodes.iter().any(
            |(id, node)| *id == close && node.label() == Some(Text::CloseErrorDetails.plain())
        ));
        let (_, tab) = draw(960.0, 1080.0, key(egui::Key::Tab, egui::Modifiers::NONE));
        assert_eq!(tab.focus, button_id(&tab, Text::AiActivity.plain()));
        draw(960.0, 1080.0, key(egui::Key::Enter, egui::Modifiers::NONE));
        let (_, activity) = draw(960.0, 1080.0, vec![]);
        assert_clickable(&activity, Role::Button, "Edited Sun");
        assert_eq!(
            activity.focus,
            button_id(&activity, Text::AiActivityBack.plain())
        );
        let (_, target) = draw(960.0, 1080.0, key(egui::Key::Tab, egui::Modifiers::NONE));
        assert_eq!(target.focus, button_id(&target, "Edited Sun"));
        draw(960.0, 1080.0, key(egui::Key::Enter, egui::Modifiers::NONE));
        draw(960.0, 1080.0, key(egui::Key::Tab, egui::Modifiers::SHIFT));
        draw(960.0, 1080.0, key(egui::Key::Enter, egui::Modifiers::NONE));
        let (width, resized) = draw(1920.0, 1080.0, vec![]);
        assert_eq!(width, 1504.0);
        assert_eq!(resized.focus, tab.focus, "moving the panel must keep focus");
        draw(1920.0, 1080.0, key(egui::Key::Tab, egui::Modifiers::SHIFT));
        assert_eq!(draw(1920.0, 1080.0, vec![]).1.focus, close);
        draw(1920.0, 1080.0, key(egui::Key::Enter, egui::Modifiers::NONE));
        let (width, closed) = draw(1920.0, 1080.0, vec![]);
        assert_eq!(width, 1920.0);
        assert_eq!(closed.focus, opener);
        let inspected = host.editor.component.as_mut().unwrap().ai_command(
            "guard",
            "scene_inspect",
            &json!({}),
        );
        assert_eq!(inspected["result"]["selected_object_ids"], json!(["sun"]));
    }

    #[test]
    fn real_widget_consent_cancels_then_approves_exact_socket_owner_and_disconnects() {
        let ctx = egui::Context::default();
        let mut host = super::super::tests::host("native-consent");
        let before = disk_bytes(&host);
        let mut state = NativeUi::default();
        click(&mut host, &ctx, &mut state, "Start Listening");
        assert!(state.preview.is_some());
        assert!(host.bridge.is_none());
        paint(
            &mut host,
            &ctx,
            &mut state,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(state.preview.is_none());
        assert!(host.bridge.is_none());
        click(&mut host, &ctx, &mut state, "Start Listening");
        click(&mut host, &ctx, &mut state, "Start");
        assert!(state.preview.is_none());
        let locator_path = host.bridge.as_ref().unwrap().locator_path();
        let locator: crate::connection::Locator =
            serde_json::from_slice(&std::fs::read(&locator_path).unwrap()).unwrap();
        let mut stream =
            crate::connection::connect_socket(&locator_path.parent().unwrap().join("editor.sock"))
                .unwrap();
        let owner = crate::connection::unpredictable().unwrap();
        crate::connection::send(
            &mut stream,
            &json!({"wire":crate::connection::WIRE,"hello":owner,"binding":locator.binding()}),
        )
        .unwrap();
        assert_eq!(
            crate::bridge::tests::receive(&mut stream)["state"],
            "approval_required"
        );
        click(&mut host, &ctx, &mut state, "Review Request…");
        click(&mut host, &ctx, &mut state, "Cancel");
        assert!(!host.bridge.as_ref().unwrap().approved());
        click(&mut host, &ctx, &mut state, "Review Request…");
        click(&mut host, &ctx, &mut state, "Allow");
        assert!(state.preview.is_none());
        crate::connection::send(
            &mut stream,
            &json!({"wire":crate::connection::WIRE,"bind":owner}),
        )
        .unwrap();
        assert!(crate::bridge::tests::receive(&mut stream)["capability"].is_string());
        assert_eq!(host.connection_state(), "bound");
        let request = crate::bridge::browser::BrowserRequest {
            id: "a".repeat(64),
            context: "native-consent exact browser/project".into(),
            binding: None,
        };
        assert_eq!(
            host.bridge
                .as_mut()
                .unwrap()
                .request_browser(request.clone()),
            "pending"
        );
        assert!(!host.bridge.as_ref().unwrap().browser_authorized(&request));
        click(&mut host, &ctx, &mut state, "Allow Browser Once");
        assert!(host.bridge.as_ref().unwrap().browser_authorized(&request));
        let wrong_project = crate::bridge::browser::BrowserRequest {
            context: "different-project".into(),
            ..request.clone()
        };
        assert!(!host
            .bridge
            .as_ref()
            .unwrap()
            .browser_authorized(&wrong_project));
        let (_sibling, _) = crate::bridge::tests::approved(host.bridge.as_ref().unwrap());
        assert_eq!(host.bridge.as_ref().unwrap().approved_peers().len(), 2);
        let controls = paint(&mut host, &ctx, &mut state, vec![]);
        assert_eq!(
            controls
                .iter()
                .filter(|(text, _)| text == "Disconnect")
                .count(),
            2
        );
        click(&mut host, &ctx, &mut state, "Disconnect");
        assert_eq!(host.connection_state(), "bound");
        assert_eq!(host.bridge.as_ref().unwrap().approved_peers().len(), 1);
        assert!(!host.bridge.as_ref().unwrap().browser_authorized(&request));
        assert!(locator_path.exists());
        click(&mut host, &ctx, &mut state, "Stop Listening");
        assert_eq!(host.connection_state(), "revoked_draining");
        assert!(!host.editor.connection_authority.as_ref().unwrap().live());
        drop(stream);
        super::super::tests::retire(&mut host, &ctx);
        assert!(!locator_path.exists());
        assert_eq!(before, disk_bytes(&host));
    }

    #[test]
    fn prelaunch_scene_observation_matches_tool_guards_and_paints_without_authority() {
        let ctx = egui::Context::default();
        let mut host = super::super::tests::host("scene-observation");
        let before = disk_bytes(&host);
        let observation = host.native_scene_observation();
        assert!(observation.owner.is_none());
        assert_eq!(observation.connection_state, "retired");
        assert_ne!(observation.session_token, observation.incarnation);
        let token = observation.session_token.clone();
        let inspected =
            host.editor
                .component
                .as_mut()
                .unwrap()
                .ai_command(&token, "scene_inspect", &json!({}));
        assert_eq!(
            inspected["result"]["session_token"],
            observation.session_token
        );
        assert_eq!(inspected["result"]["revision"], observation.revision);
        let mut state = NativeUi::default();
        assert!(!paint(&mut host, &ctx, &mut state, vec![])
            .iter()
            .any(|(text, _)| text.contains(&observation.session_token)));
        click(&mut host, &ctx, &mut state, "Diagnostics");
        click(&mut host, &ctx, &mut state, "Start Listening");
        let painted = paint(&mut host, &ctx, &mut state, vec![]);
        assert!(painted
            .iter()
            .any(|(text, _)| text == &format!("Session: {}", observation.session_token)));
        assert!(painted
            .iter()
            .any(|(text, _)| text == &format!("Scene version: {}", observation.revision)));
        assert!(host.bridge.is_none());
        assert!(host.editor.connection_authority.is_none());
        assert_eq!(before, disk_bytes(&host));
    }

    #[test]
    fn scene_guard_changes_discard_frozen_binding_consent() {
        let ctx = egui::Context::default();
        let mut host = super::super::tests::host("scene-stale");
        let preview = host.binding_preview();
        host.editor.generation += 1;
        assert_ne!(
            preview.observation.session_token,
            host.native_scene_observation().session_token
        );
        assert!(!host.confirm_binding(preview, &ctx));
        let preview = host.binding_preview();
        let token = preview.observation.session_token.clone();
        let result = host.editor.component.as_mut().unwrap().ai_command(
            &token,
            "scene_create",
            &json!({
                "expected_session_token": preview.observation.session_token,
                "expected_revision": preview.observation.revision,
                "object_id": "observation-probe",
                "name": "Probe"
            }),
        );
        assert_eq!(result["ok"], true, "{result}");
        assert!(!host.confirm_binding(preview, &ctx));
        assert!(host.bridge.is_none());
    }

    #[test]
    fn consumed_preview_cannot_approve_replacement_generation_or_owner() {
        let ctx = egui::Context::default();
        let mut host = super::super::tests::host("stale-consent");
        let preview = host.binding_preview();
        host.editor.connection_generation = crate::connection::unpredictable().unwrap();
        assert!(!host.confirm_binding(preview, &ctx));
        assert!(host.bridge.is_none());
        host.connect_adapter(&ctx).unwrap();
        let mut preview = host.binding_preview();
        preview.owner = Some(("not-the-socket-owner".into(), 1));
        assert!(!host.confirm_binding(preview, &ctx));
        assert!(!host.bridge.as_ref().unwrap().approved());
        super::super::tests::retire(&mut host, &ctx);
    }
}
