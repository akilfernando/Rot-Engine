//! An app can offer a registered asset. Only a creator click reveals it.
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
pub(super) struct AssetHandoff {
    pending: Option<Offer>,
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
    catalog: AssetStateIdentity,
    asset_id: String,
    source: String,
}

fn refusal(code: &str, message: &str) -> (String, String) {
    (code.into(), message.into())
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn dispatch_asset_handoff(
        &mut self,
        ctx: &egui::Context,
        token: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        if lease.is_expired() {
            return;
        }
        self.poll_asset_handoff(ctx);
        let offer = match self.prepare_asset_handoff(token, args, &lease) {
            Ok(offer) => offer,
            Err(error) => {
                lease.respond(self.ai_response(token, Err(error)));
                return;
            }
        };
        let response = self.ai_response(
            token,
            Ok(json!({
                "status":"awaiting_creator",
                "asset_id":offer.asset_id,
                "source":offer.source,
                "review":"Show in Assets in Agent or AI Connection"
            })),
        );
        lease.run_immediate(|| {
            self.asset_handoff.pending = Some(offer);
            self.asset_handoff.notice = None;
            self.asset_handoff.next_trust_check = None;
            ctx.request_repaint_after(TRUST_CHECK_INTERVAL);
            response
        });
    }

    fn prepare_asset_handoff(
        &self,
        token: &str,
        args: &Value,
        lease: &RequestLease,
    ) -> Result<Offer, (String, String)> {
        let invalid = || {
            refusal(
                "invalid_arguments",
                "Supply the exact registered asset ID, the scene guards and asset revision.",
            )
        };
        if !args.as_object().is_some_and(|fields| fields.len() == 4) {
            return Err(invalid());
        }
        let asset_id = args["asset_id"]
            .as_str()
            .filter(|id| rot_scene::validate_id(id).is_ok())
            .ok_or_else(invalid)?;
        let revision = super::mcp::decimal(&args["expected_revision"]).ok_or_else(invalid)?;
        let catalog_revision =
            super::mcp::decimal(&args["expected_asset_revision"]).ok_or_else(invalid)?;
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(refusal("stale_session", "Inspect the open scene again."));
        }
        if revision != self.session.revision() {
            return Err(refusal(
                "stale_revision",
                "Inspect the current scene again.",
            ));
        }
        if self.asset_handoff.pending.is_some() {
            return Err(refusal(
                "asset_handoff_busy",
                "Finish or dismiss the previous asset handoff in Rot.",
            ));
        }
        if !self.ai_listening_allowed()
            || self.ai_transition_pending()
            || self.prefab_stage.is_some()
        {
            return Err(refusal(
                "asset_handoff_unavailable",
                "Finish the current editor operation before requesting an asset handoff.",
            ));
        }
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
        let asset = assets.asset_info(asset_id).ok_or_else(|| {
            refusal(
                "asset_not_found",
                "Use an ID from the project's registered assets.",
            )
        })?;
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
            catalog: assets.state_identity(),
            asset_id: asset.id.clone(),
            source: asset.source.clone(),
        })
    }

    fn expired_asset_handoff(&self, offer: &Offer) -> Option<Text> {
        if offer.document_epoch != self.document_epoch
            || self.prefab_stage.is_some()
            || offer.authority.explicitly_disconnected()
            || !self.ai_listening_allowed()
        {
            Some(Text::AiAssetHandoffWithdrawn)
        } else if offer.scene_revision != self.session.revision() {
            Some(Text::AiAssetHandoffSceneChanged)
        } else if !self
            .assets
            .as_ref()
            .is_some_and(|assets| assets.matches_identity(&offer.catalog))
        {
            Some(Text::AiAssetHandoffStale)
        } else {
            None
        }
    }

    pub(in crate::scene_editor) fn poll_asset_handoff(&mut self, ctx: &egui::Context) {
        let Some(offer) = self.asset_handoff.pending.as_ref() else {
            return;
        };
        if let Some(notice) = self.expired_asset_handoff(offer) {
            self.withdraw_asset_handoff(notice);
            return;
        }
        let now = Instant::now();
        if let Some(next) = self
            .asset_handoff
            .next_trust_check
            .filter(|next| *next > now)
        {
            ctx.request_repaint_after(next - now);
            return;
        }
        if !offer.authority.review_origin_valid() {
            self.withdraw_asset_handoff(Text::AiAssetHandoffWithdrawn);
            return;
        }
        self.asset_handoff.next_trust_check = Some(now + TRUST_CHECK_INTERVAL);
        ctx.request_repaint_after(TRUST_CHECK_INTERVAL);
    }

    fn withdraw_asset_handoff(&mut self, notice: Text) {
        self.asset_handoff.pending = None;
        self.asset_handoff.notice = Some(notice.plain().into());
        self.asset_handoff.next_trust_check = None;
    }

    pub(in crate::scene_editor) fn clear_asset_handoff(&mut self, app: Option<&str>) {
        if self
            .asset_handoff
            .pending
            .as_ref()
            .is_some_and(|offer| app.is_none_or(|app| offer.app.as_deref() == Some(app)))
        {
            self.withdraw_asset_handoff(Text::AiAssetHandoffWithdrawn);
        }
    }

    pub(in crate::scene_editor) fn show_asset_handoff(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(offer) = &self.asset_handoff.pending else {
            if let Some(notice) = &self.asset_handoff.notice {
                ui.weak(notice);
            }
            return false;
        };
        let can_reveal = self.can_reveal_asset_handoff();
        let unavailable = if self.assets_hidden_by_maximized_play() {
            Text::AiAssetHandoffPlay
        } else {
            Text::AiAssetHandoffBusy
        };
        let (reveal, dismiss) = ui
            .push_id(("asset_handoff", offer.id), |ui| {
                ui.horizontal_wrapped(|ui| {
                    let reveal = ui
                        .add_enabled(
                            can_reveal,
                            egui::Button::new(Text::AiShowAssetInAssets.plain()),
                        )
                        .on_disabled_hover_text(unavailable.plain());
                    crate::editor_theme::paint_focus_ring(ui, &reveal);
                    let dismiss = ui.button(Text::DismissError.plain());
                    crate::editor_theme::paint_focus_ring(ui, &dismiss);
                    ui.label(&offer.source);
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
            self.asset_handoff.pending = None;
            self.asset_handoff.notice = None;
            self.asset_handoff.next_trust_check = None;
        }
        reveal && self.accept_asset_handoff()
    }

    fn can_reveal_asset_handoff(&self) -> bool {
        !self.inspector_changed()
            && !self.authored_edit_pending()
            && !self.ai_transition_pending()
            && !self.assets_hidden_by_maximized_play()
    }

    fn accept_asset_handoff(&mut self) -> bool {
        if !self.can_reveal_asset_handoff() {
            return false;
        }
        let Some(offer) = self.asset_handoff.pending.take() else {
            return false;
        };
        let notice = if let Some(reason) = self.expired_asset_handoff(&offer) {
            reason
        } else if self.asset_browser.catalog.as_ref() != Some(&offer.catalog) {
            Text::AiAssetHandoffStale
        } else {
            match offer
                .authority
                .admit_local_review(|| self.asset_browser.reveal(&offer.asset_id))
            {
                Some(true) => {
                    self.asset_handoff.notice = None;
                    self.show_pane(Pane::Assets, false);
                    return true;
                }
                Some(false) => Text::AiAssetHandoffStale,
                None => Text::AiAssetHandoffWithdrawn,
            }
        };
        self.withdraw_asset_handoff(notice);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        editor.dispatch_asset_handoff(&egui::Context::default(), "session", &args, lease);
        (reply().expect("asset handoff response"), origin)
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
        editor.clear_asset_handoff(Some("second-app"));
        assert!(editor.asset_handoff.pending.is_some());

        editor.draft.as_mut().unwrap().transform.translation[1] += 1.0;
        let draft = editor.draft.clone();
        assert!(editor.inspector_changed());
        assert!(!editor.accept_asset_handoff());
        assert!(editor.asset_handoff.pending.is_some());
        assert_eq!(editor.draft, draft);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("decoy"));
        editor.rebuild_draft();

        // Ordinary EOF after staging does not withdraw the creator's choice.
        origin.revoke();
        assert!(editor.accept_asset_handoff());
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
        assert!(!editor.accept_asset_handoff());
        assert!(!editor.asset_browser.open);
        assert_ne!(editor.asset_browser.selected.as_deref(), Some("target"));
        assert_eq!(
            editor.asset_handoff.notice.as_deref(),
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
                    editor.show_asset_handoff(ui);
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
                .asset_handoff
                .pending
                .as_ref()
                .map(|offer| offer.asset_id.as_str()),
            Some("target")
        );

        draw(&mut editor, vec![pointer_button(true)]);
        draw(&mut editor, vec![pointer_button(false)]);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("target"));
        assert!(editor.asset_handoff.pending.is_none());
    }
}
