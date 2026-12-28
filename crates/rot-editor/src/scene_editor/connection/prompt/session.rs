//! A grant applies only to fresh, authenticated turns launched by this editor.
use super::*;
use crate::scene_editor::{agent_panel::Provider, project_startup::ProjectDirectory};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::scene_editor) struct Grant {
    pub(super) provider: Provider,
    project: ProjectDirectory,
}

impl Host {
    pub(super) fn panel_scope(&self, app: &str) -> Option<Grant> {
        let turn = self.editor.agent_panel_document.as_ref()?;
        let component = self.editor.component.as_ref()?;
        let panel = &component.agent_panel;
        let provider = panel.active_provider()?;
        if !provider.owns_panel(app)
            || turn.app != app
            || panel.active_app() != Some(app)
            || turn.generation != self.editor.generation
            || turn.document_epoch != component.document_epoch
            || !component.ai_listening_allowed()
            || !component.agent_panel_visible()
            || self.editor.recovery_transition.is_some()
            || self.editor.close_in_progress()
        {
            return None;
        }
        let project = component.play_check_project().ok()?;
        Some(Grant { project, provider })
    }

    pub(super) fn admit_session_peer(&mut self, key: &PeerKey, app: &str, create: bool) -> bool {
        let Some(scope) = self.panel_scope(app) else {
            return false;
        };
        if (!create && !self.editor.ai_trust.sessions.contains(&scope))
            || scope.project.verify().is_err()
        {
            return false;
        }
        // Recheck the exact pending peer, registered app and secret together
        // under the existing bridge policy lock. Never write external trust.
        if !self
            .bridge
            .as_ref()
            .is_some_and(|b| b.approve_panel_peer(key, app))
        {
            return false;
        }
        if create && !self.editor.ai_trust.sessions.contains(&scope) {
            self.editor.ai_trust.sessions.push(scope);
        }
        true
    }

    fn revoke_session(&mut self, grant: &Grant) {
        self.editor.ai_trust.sessions.retain(|entry| entry != grant);
        let Some(component) = self
            .editor
            .component
            .as_mut()
            .filter(|c| c.play_check_project().as_ref().ok() == Some(&grant.project))
        else {
            return;
        };
        component.clear_provider_script_review(grant.provider);
        component.agent_panel.goal.revoke_provider(grant.provider);
        if component.agent_panel.active_provider() == Some(grant.provider) {
            self.stop_panel_turn();
        }
    }

    pub(in crate::scene_editor) fn session_grants_ui(&mut self, ui: &mut egui::Ui) {
        if self.editor.ai_trust.sessions.is_empty() {
            return;
        }
        ui.strong(Text::AiSessionGrants.plain());
        let mut revoke = None;
        for (index, grant) in self.editor.ai_trust.sessions.iter().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let path = grant.project.root();
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    ui.label(
                        Text::AiSessionProject
                            .plain()
                            .replace("{provider}", grant.provider.label())
                            .replace("{project}", &name),
                    )
                    .on_hover_text(path.display().to_string());
                    if ui.button(Text::Revoke.plain()).clicked() {
                        revoke = Some(grant.clone());
                    }
                })
            });
        }
        if let Some(grant) = revoke {
            self.revoke_session(&grant);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_is_limited_to_this_provider_directory_and_editor_session() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("A");
        std::fs::create_dir(&dir).unwrap();
        let project = ProjectDirectory::capture(&dir).unwrap();
        let grant = Grant {
            project,
            provider: Provider::Codex,
        };
        let mut trust = TrustUi::default();
        trust.sessions.push(grant.clone());
        assert!(!trust.sessions.contains(&Grant {
            provider: Provider::ClaudeCode,
            ..grant.clone()
        }));
        assert!(!trust.sessions.contains(&Grant {
            project: ProjectDirectory::capture(root.path()).unwrap(),
            ..grant.clone()
        }));
        assert!(TrustUi::default().sessions.is_empty());
        assert!(!grant.provider.owns_panel("codex"));
        assert!(!grant.provider.owns_panel("rot-panel-codex-invalid"));
        std::fs::rename(&dir, root.path().join("B")).unwrap();
        std::fs::create_dir(&dir).unwrap();
        assert!(grant.project.verify().is_err());
        assert!(!trust.sessions.contains(&Grant {
            project: ProjectDirectory::capture(&dir).unwrap(),
            ..grant
        }));
    }
}
