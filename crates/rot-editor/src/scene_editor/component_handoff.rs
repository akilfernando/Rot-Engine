//! An app can offer an asset or scene object for the creator to reveal.
use super::{component_dock::Pane, ComponentWorkspace};
use crate::bridge::{Authority, RequestLease};
use crate::strings::Text;
use eframe::egui;
use rot_assets::AssetStateIdentity;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const TRUST_CHECK_INTERVAL: Duration = Duration::from_millis(500);
static NEXT_OFFER_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub(super) struct Handoff {
    pending: Option<Offer>,
    // Keep the origin through withdrawal so the notice follows the same route.
    agent_epoch: Option<u64>,
    notice: Option<String>,
    next_trust_check: Option<Instant>,
}

struct Offer {
    id: u64,
    authority: Authority,
    app: Option<String>,
    label: String,
    document_epoch: u64,
    scene_revision: u64,
    target: Target,
}

enum Target {
    Asset {
        catalog: AssetStateIdentity,
        id: String,
        source: String,
    },
    Object {
        id: String,
        path: String,
    },
}

impl Offer {
    fn is_object(&self) -> bool {
        matches!(&self.target, Target::Object { .. })
    }

    fn withdrawn(&self) -> Text {
        if self.is_object() {
            Text::AiObjectHandoffWithdrawn
        } else {
            Text::AiAssetHandoffWithdrawn
        }
    }

    fn scene_changed(&self) -> Text {
        if self.is_object() {
            Text::AiObjectHandoffSceneChanged
        } else {
            Text::AiAssetHandoffSceneChanged
        }
    }
}

fn refusal(code: &str, message: &str) -> (String, String) {
    (code.into(), message.into())
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn dispatch_handoff(
        &mut self,
        ctx: &egui::Context,
        token: &str,
        op: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        if lease.is_expired() {
            return;
        }
        self.poll_handoff(ctx);
        let offer = match self.prepare_handoff(token, op, args, &lease) {
            Ok(offer) => offer,
            Err(error) => {
                lease.respond(self.ai_response(token, Err(error)));
                return;
            }
        };
        let agent_epoch = offer
            .app
            .as_deref()
            .is_some_and(crate::trust::is_panel_name)
            .then_some(offer.document_epoch);
        let review_panel = if agent_epoch.is_some() {
            "Agent"
        } else {
            "AI Connection"
        };
        let result = match &offer.target {
            Target::Asset { id, source, .. } => json!({
                "status":"awaiting_creator",
                "asset_id":id,
                "source":source,
                "review":format!("Choose Show in Assets in {review_panel}.")
            }),
            Target::Object { id, path } => json!({
                "status":"awaiting_creator",
                "object_id":id,
                "path":path,
                "review":format!("Choose Show in Hierarchy in {review_panel}.")
            }),
        };
        let response = self.ai_response(token, Ok(result));
        lease.run_immediate(|| {
            self.handoff = Handoff {
                pending: Some(offer),
                agent_epoch,
                ..Default::default()
            };
            ctx.request_repaint_after(TRUST_CHECK_INTERVAL);
            response
        });
    }

    fn prepare_handoff(
        &self,
        token: &str,
        op: &str,
        args: &Value,
        lease: &RequestLease,
    ) -> Result<Offer, (String, String)> {
        let object = op == "scene_object_reveal_request";
        let (id_field, fields, instructions) = if object {
            (
                "object_id",
                3,
                "Supply the exact object ID and scene guards.",
            )
        } else {
            (
                "asset_id",
                4,
                "Supply the exact registered asset ID, the scene guards and asset revision.",
            )
        };
        let invalid = || refusal("invalid_arguments", instructions);
        if !args
            .as_object()
            .is_some_and(|values| values.len() == fields)
        {
            return Err(invalid());
        }
        let id = args[id_field]
            .as_str()
            .filter(|id| rot_scene::validate_id(id).is_ok())
            .ok_or_else(invalid)?;
        let revision = super::mcp::decimal(&args["expected_revision"]).ok_or_else(invalid)?;
        let catalog_revision = if object {
            None
        } else {
            Some(super::mcp::decimal(&args["expected_asset_revision"]).ok_or_else(invalid)?)
        };
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(refusal("stale_session", "Inspect the open scene again."));
        }
        if revision != self.session.revision() {
            return Err(refusal(
                "stale_revision",
                "Inspect the current scene again.",
            ));
        }
        if self.handoff.pending.is_some() {
            let code = if object {
                "object_handoff_busy"
            } else {
                "asset_handoff_busy"
            };
            return Err(refusal(
                code,
                "Finish or dismiss the current handoff in AI Connection.",
            ));
        }
        if !self.ai_listening_allowed()
            || self.ai_transition_pending()
            || self.prefab_stage.is_some()
        {
            return Err(if object {
                refusal(
                    "object_handoff_unavailable",
                    "Finish the current editor operation before requesting an object handoff.",
                )
            } else {
                refusal(
                    "asset_handoff_unavailable",
                    "Finish the current editor operation before requesting an asset handoff.",
                )
            });
        }
        let target = if let Some(catalog_revision) = catalog_revision {
            let assets = self.assets.as_ref().ok_or_else(|| {
                refusal(
                    "assets_unavailable",
                    "Wait for the project's asset catalog.",
                )
            })?;
            if assets.revision() != catalog_revision {
                return Err(refusal(
                    "stale_asset_revision",
                    Text::AiAssetHandoffStale.plain(),
                ));
            }
            let asset = assets.asset_info(id).ok_or_else(|| {
                refusal(
                    "asset_not_found",
                    "Use an ID from the project's registered assets.",
                )
            })?;
            Target::Asset {
                catalog: assets.state_identity(),
                id: asset.id.clone(),
                source: asset.source.clone(),
            }
        } else {
            let index = self
                .session
                .scene()
                .objects
                .iter()
                .position(|object| object.id == id)
                .ok_or_else(|| {
                    refusal("object_not_found", "Use an object ID from the open scene.")
                })?;
            Target::Object {
                id: id.to_owned(),
                path: self.object_handoff_path(index),
            }
        };
        let authority = lease
            .authority()
            .ok_or_else(|| refusal("authority_required", "Approve the app in AI Connection."))?;
        let label = lease
            .client_display_name()
            .unwrap_or_else(|| "AI app".into());
        Ok(Offer {
            id: NEXT_OFFER_ID.fetch_add(1, Ordering::Relaxed),
            app: authority.client_name(),
            authority,
            label,
            document_epoch: self.document_epoch,
            scene_revision: revision,
            target,
        })
    }

    fn object_handoff_path(&self, index: usize) -> String {
        let objects = &self.session.scene().objects;
        let mut ancestors = std::iter::successors(Some(index), |&index| self.parents[index]);
        let mut names: Vec<String> = ancestors
            .by_ref()
            .take(8)
            .map(|index| {
                objects[index]
                    .name
                    .chars()
                    .filter(|character| !character.is_control())
                    .take(80)
                    .collect()
            })
            .collect();
        if ancestors.next().is_some() {
            names.push("…".into());
        }
        names.reverse();
        names.join(" / ")
    }

    fn expired_handoff(&self, offer: &Offer) -> Option<Text> {
        if offer.document_epoch != self.document_epoch
            || self.prefab_stage.is_some()
            || offer.authority.explicitly_disconnected()
            || !self.ai_listening_allowed()
        {
            Some(offer.withdrawn())
        } else if offer.scene_revision != self.session.revision() {
            Some(offer.scene_changed())
        } else {
            match &offer.target {
                Target::Asset { catalog, .. }
                    if !self
                        .assets
                        .as_ref()
                        .is_some_and(|assets| assets.matches_identity(catalog)) =>
                {
                    Some(Text::AiAssetHandoffStale)
                }
                _ => None,
            }
        }
    }

    pub(in crate::scene_editor) fn poll_handoff(&mut self, ctx: &egui::Context) {
        let Some(offer) = self.handoff.pending.as_ref() else {
            return;
        };
        if let Some(notice) = self.expired_handoff(offer) {
            self.withdraw_handoff(notice);
            return;
        }
        let now = Instant::now();
        if let Some(next) = self.handoff.next_trust_check.filter(|next| *next > now) {
            ctx.request_repaint_after(next - now);
            return;
        }
        if !offer.authority.review_origin_valid() {
            self.withdraw_handoff(offer.withdrawn());
            return;
        }
        self.handoff.next_trust_check = Some(now + TRUST_CHECK_INTERVAL);
        ctx.request_repaint_after(TRUST_CHECK_INTERVAL);
    }

    fn withdraw_handoff(&mut self, notice: Text) {
        self.handoff.pending = None;
        self.handoff.notice = Some(notice.plain().into());
        self.handoff.next_trust_check = None;
    }

    pub(in crate::scene_editor) fn clear_handoff(&mut self, app: Option<&str>) {
        if let Some(offer) = self
            .handoff
            .pending
            .as_ref()
            .filter(|offer| app.is_none_or(|app| offer.app.as_deref() == Some(app)))
        {
            self.withdraw_handoff(offer.withdrawn());
        }
    }

    pub(super) fn show_agent_handoff(&mut self, ui: &mut egui::Ui) -> bool {
        self.handoff.agent_epoch == Some(self.document_epoch)
            && self.ai_listening_allowed()
            && self.show_handoff(ui)
    }

    pub(in crate::scene_editor) fn show_handoff(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(offer) = &self.handoff.pending else {
            if let Some(notice) = &self.handoff.notice {
                ui.weak(notice);
            }
            return false;
        };
        let can_reveal = self.can_reveal_handoff(offer, ui.ctx());
        let maximized = self.assets_hidden_by_maximized_play();
        let (title, path, unavailable) = match &offer.target {
            Target::Asset { source, .. } => (
                Text::AiShowAssetInAssets,
                source,
                if maximized {
                    Text::AiAssetHandoffPlay
                } else {
                    Text::AiAssetHandoffBusy
                },
            ),
            Target::Object { path, .. } => (
                Text::AiShowObjectInHierarchy,
                path,
                if maximized {
                    Text::AiObjectHandoffPlay
                } else {
                    Text::AiObjectHandoffBusy
                },
            ),
        };
        let (reveal, dismiss) = ui
            .push_id(("handoff", offer.id), |ui| {
                ui.horizontal_wrapped(|ui| {
                    let reveal = ui
                        .add_enabled(can_reveal, egui::Button::new(title.plain()))
                        .on_disabled_hover_text(unavailable.plain());
                    crate::editor_theme::paint_focus_ring(ui, &reveal);
                    let dismiss = ui.button(Text::DismissError.plain());
                    crate::editor_theme::paint_focus_ring(ui, &dismiss);
                    let name = ui.label(path);
                    if let Target::Object { id, .. } = &offer.target {
                        name.on_hover_text(id);
                    }
                    ui.weak(
                        Text::AiAssetHandoffBy
                            .plain()
                            .replace("{app}", &offer.label),
                    );
                    (reveal.clicked(), dismiss.clicked())
                })
                .inner
            })
            .inner;
        if dismiss {
            self.handoff = Handoff::default();
        }
        reveal && self.accept_handoff(ui.ctx())
    }

    fn can_reveal_handoff(&self, offer: &Offer, ctx: &egui::Context) -> bool {
        !self.inspector_changed()
            && !self.authored_edit_pending()
            && !self.ai_transition_pending()
            && !self.assets_hidden_by_maximized_play()
            && (!offer.is_object()
                || (!super::component_field::owns_input(ctx)
                    && self.selection_after_property.is_none()
                    && self.hierarchy_rename.is_none()
                    && !self
                        .live_inspector_frame()
                        .is_some_and(|frame| self.live_inspector.has_pending_edit(frame.key))))
    }

    fn accept_handoff(&mut self, ctx: &egui::Context) -> bool {
        if !self
            .handoff
            .pending
            .as_ref()
            .is_some_and(|offer| self.can_reveal_handoff(offer, ctx))
        {
            return false;
        }
        let Some(offer) = self.handoff.pending.take() else {
            return false;
        };
        let notice = if let Some(reason) = self.expired_handoff(&offer) {
            reason
        } else {
            match &offer.target {
                Target::Asset { catalog, .. }
                    if self.asset_browser.catalog.as_ref() != Some(catalog) =>
                {
                    Text::AiAssetHandoffStale
                }
                _ => match offer.authority.admit_local_review(|| match &offer.target {
                    Target::Asset { id, .. } => self.asset_browser.reveal(id),
                    Target::Object { id, .. } => {
                        self.select_and_reveal_hierarchy(id.clone(), ctx);
                        true
                    }
                }) {
                    Some(true) => {
                        self.handoff = Handoff::default();
                        if !offer.is_object() {
                            self.show_pane(Pane::Assets, false);
                        }
                        return true;
                    }
                    Some(false) => Text::AiAssetHandoffStale,
                    None => offer.withdrawn(),
                },
            }
        };
        self.withdraw_handoff(notice);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Action;
    use rot_assets::AssetStore;
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};
    use std::fs;
    use std::path::Path;

    fn adopt_catalog(editor: &mut ComponentWorkspace, store: AssetStore) {
        editor
            .asset_browser
            .refresh(&store, Vec::new(), &[], &[], &[]);
        editor.assets = Some(store);
    }

    fn workspace(root: &Path) -> ComponentWorkspace {
        let path = root.join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut store = AssetStore::open(root).unwrap();
        for (id, folder) in [("decoy", "Alternate"), ("target", "Tuning")] {
            let source = format!("Assets/{folder}/Step Right.obj");
            fs::create_dir_all(root.join("Assets").join(folder)).unwrap();
            fs::write(root.join(&source), "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
            store.import(id, &source).unwrap();
        }
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        adopt_catalog(&mut editor, store);
        editor.asset_browser.selected = Some("decoy".into());
        editor.asset_browser.open = false;
        editor
    }

    fn submit(editor: &mut ComponentWorkspace, app: &str, id: &str) -> (Value, Authority) {
        let args = json!({
            "asset_id":id,
            "expected_session_token":"session",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string()
        });
        let (lease, mut reply, origin) = crate::bridge::owned_test_lease_from_app(
            Instant::now() + Duration::from_secs(5),
            Some(app),
        );
        editor.dispatch_handoff(
            &egui::Context::default(),
            "session",
            "asset_reveal_request",
            &args,
            lease,
        );
        (reply().expect("asset handoff response"), origin)
    }

    fn object_workspace(root: &Path) -> ComponentWorkspace {
        let path = root.join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].name = "Menu".into();
        scene.objects[1].name = "Low".into();
        scene.objects[1].parent = Some("left".into());
        scene.objects[2].name = "Low".into();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.select(Some("right".into()));
        editor.toggle_disclosure(0);
        editor
    }

    fn submit_object(editor: &mut ComponentWorkspace) -> Value {
        let args = json!({
            "object_id":"center",
            "expected_session_token":"session",
            "expected_revision":editor.session.revision().to_string()
        });
        let (lease, mut reply, _) = crate::bridge::owned_test_lease_from_app(
            Instant::now() + Duration::from_secs(5),
            Some("test-app"),
        );
        editor.dispatch_handoff(
            &egui::Context::default(),
            "session",
            "scene_object_reveal_request",
            &args,
            lease,
        );
        reply().expect("object handoff response")
    }

    #[test]
    fn object_offer_preserves_selection_and_draft_until_creator_reveals() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = object_workspace(root.path());
        let ctx = egui::Context::default();
        let original = editor.session.scene().clone();
        let revision = editor.session.revision();
        let staged = submit_object(&mut editor);
        assert_eq!(staged["result"]["status"], "awaiting_creator");
        assert_eq!(staged["result"]["object_id"], "center");
        assert_eq!(staged["result"]["path"], "Menu / Low");
        assert_eq!(editor.selection, ["right".to_owned()].into());
        assert!(editor.collapsed_objects.contains("left"));
        assert!(editor.hierarchy_search_reveal.is_none());
        editor.clear_handoff(Some("other-app"));

        editor.draft.as_mut().unwrap().transform.translation[1] += 1.0;
        let draft = editor.draft.clone();
        assert!(!editor.accept_handoff(&ctx));
        assert_eq!(editor.selection, ["right".to_owned()].into());
        assert_eq!(editor.draft, draft);
        editor.rebuild_draft();

        assert!(editor.accept_handoff(&ctx));
        assert_eq!(editor.selection, ["center".to_owned()].into());
        assert_eq!(editor.hierarchy_search_reveal.as_deref(), Some("center"));
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(editor.session.scene(), &original);
        assert!(!editor.session.is_dirty());
    }

    #[test]
    fn deleting_the_target_invalidates_a_waiting_object_offer() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = object_workspace(root.path());
        let staged = submit_object(&mut editor);
        assert_eq!(staged["ok"], true, "{staged}");
        editor.select(Some("center".into()));
        editor.command(Action::Delete);
        editor.select(Some("right".into()));

        assert!(!editor.accept_handoff(&egui::Context::default()));
        assert_eq!(editor.selection, ["right".to_owned()].into());
        assert!(editor.hierarchy_search_reveal.is_none());
        assert_eq!(
            editor.handoff.notice.as_deref(),
            Some(Text::AiObjectHandoffSceneChanged.plain())
        );
        assert_eq!(
            submit_object(&mut editor)["error"]["code"],
            "object_not_found"
        );
    }

    #[test]
    fn only_docked_offers_and_notices_appear_in_the_originating_agent_document() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = workspace(root.path());
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let visible = |editor: &mut ComponentWorkspace, label: &str| {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                editor.show_agent_handoff(ui);
            });
            output.textures_delta.clear();
            output
                .platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some(label) || node.value() == Some(label))
        };
        for (app, docked, panel) in [
            ("codex", false, "AI Connection"),
            ("rot-panel-codex-000000000000000000000001", true, "Agent"),
        ] {
            let (reply, _) = submit(&mut editor, app, "target");
            assert_eq!(
                reply["result"]["review"],
                format!("Choose Show in Assets in {panel}.")
            );
            assert_eq!(
                visible(&mut editor, Text::AiShowAssetInAssets.plain()),
                docked
            );
            editor.clear_handoff(Some(app));
            let reason = Text::AiAssetHandoffWithdrawn.plain();
            assert_eq!(editor.handoff.notice.as_deref(), Some(reason));
            assert_eq!(visible(&mut editor, reason), docked);
            editor.document_epoch += 1;
            assert!(!visible(&mut editor, reason));
        }
    }

    #[test]
    fn creator_reveal_uses_exact_id_and_preserves_the_inspector_draft() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = workspace(root.path());
        let original = editor.session.scene().clone();
        let selection = editor.selection.clone();
        let revision = editor.session.revision();
        let (staged, origin) = submit(&mut editor, "first-app", "target");
        assert_eq!(staged["result"]["status"], "awaiting_creator");
        assert_eq!(staged["result"]["source"], "Assets/Tuning/Step Right.obj");
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("decoy"));
        assert!(!editor.asset_browser.open);
        let (busy, _) = submit(&mut editor, "second-app", "decoy");
        assert_eq!(busy["error"]["code"], "asset_handoff_busy");
        editor.clear_handoff(Some("second-app"));
        assert!(editor.handoff.pending.is_some());

        editor.draft.as_mut().unwrap().transform.translation[1] += 1.0;
        let draft = editor.draft.clone();
        assert!(editor.inspector_changed());
        assert!(!editor.accept_handoff(&egui::Context::default()));
        assert!(editor.handoff.pending.is_some());
        assert_eq!(editor.draft, draft);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("decoy"));
        editor.rebuild_draft();

        // Ordinary EOF after staging does not withdraw the creator's choice.
        origin.revoke();
        assert!(editor.accept_handoff(&egui::Context::default()));
        assert!(editor.asset_browser.open);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("target"));
        assert_eq!(editor.selection, selection);
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(editor.session.scene(), &original);
        assert!(!editor.session.is_dirty());
    }

    #[test]
    fn same_numeric_revision_in_a_new_catalog_cannot_reveal_a_pending_asset() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = workspace(root.path());
        let (staged, _) = submit(&mut editor, "test-app", "target");
        assert_eq!(staged["ok"], true, "{staged}");
        let replacement = AssetStore::open(root.path()).unwrap();
        assert_eq!(
            replacement.revision(),
            editor.assets.as_ref().unwrap().revision()
        );
        adopt_catalog(&mut editor, replacement);
        let (fresh, _) = submit(&mut editor, "test-app", "target");
        assert_eq!(fresh["ok"], true, "{fresh}");
        adopt_catalog(&mut editor, AssetStore::open(root.path()).unwrap());
        assert!(!editor.accept_handoff(&egui::Context::default()));
        assert!(!editor.asset_browser.open);
        assert_ne!(editor.asset_browser.selected.as_deref(), Some("target"));
        assert_eq!(
            editor.handoff.notice.as_deref(),
            Some(Text::AiAssetHandoffStale.plain())
        );
    }

    #[test]
    fn releasing_the_pointer_on_a_replacement_offer_keeps_it_pending() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = workspace(root.path());
        let (staged, _) = submit(&mut editor, "test-app", "decoy");
        assert_eq!(staged["ok"], true, "{staged}");
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.enable_accesskit();
        let draw = |editor: &mut ComponentWorkspace, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 700.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_handoff(ui);
                },
            );
            output.textures_delta.clear();
            output
        };
        let initial = draw(&mut editor, Vec::new());
        let tree = initial.platform_output.accesskit_update.unwrap();
        let (_, button) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(Text::AiShowAssetInAssets.plain()))
            .unwrap();
        let bounds = button.bounds().unwrap();
        let position = egui::pos2(
            ((bounds.x0 + bounds.x1) / 2.0) as f32,
            ((bounds.y0 + bounds.y1) / 2.0) as f32,
        );
        let pointer_button = |pressed| egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(
            &mut editor,
            vec![egui::Event::PointerMoved(position), pointer_button(true)],
        );
        adopt_catalog(&mut editor, AssetStore::open(root.path()).unwrap());
        editor.asset_browser.selected = Some("decoy".into());
        let (replacement, _) = submit(&mut editor, "test-app", "target");
        assert_eq!(replacement["ok"], true, "{replacement}");
        draw(&mut editor, vec![pointer_button(false)]);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("decoy"));
        assert_eq!(
            editor
                .handoff
                .pending
                .as_ref()
                .and_then(|offer| match &offer.target {
                    Target::Asset { id, .. } => Some(id.as_str()),
                    Target::Object { .. } => None,
                }),
            Some("target")
        );

        draw(&mut editor, vec![pointer_button(true)]);
        draw(&mut editor, vec![pointer_button(false)]);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("target"));
        assert!(editor.handoff.pending.is_none());
    }
}
