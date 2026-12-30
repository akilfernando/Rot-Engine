//! An asset's address in its Inspector: the name a script loads it by.
use super::asset_panel::Browser;
use crate::scene_editor::project_assets::AssetAddresses;
#[cfg(any(target_os = "linux", windows))]
use crate::strings::Text;
#[cfg(any(target_os = "linux", windows))]
use eframe::egui;

/// What is typed in the Address field, for the asset it belongs to.
#[derive(Default)]
pub(super) struct AddressDraft {
    asset: String,
    /// The address the text started from.
    from: String,
    text: String,
    error: Option<String>,
}

impl Browser {
    /// Take the addresses the sidecars have now. Gives the problems that are
    /// new since the last ones.
    pub(super) fn set_addresses(&mut self, addresses: AssetAddresses) -> Vec<String> {
        let known = &self.addresses.problems;
        let problems = addresses.problems.iter();
        let new = problems
            .filter(|(key, problem)| known.get(*key) != Some(problem))
            .map(|(_, problem)| problem.clone())
            .collect();
        self.addresses = addresses;
        new
    }

    /// The address in the asset's sidecar, usable or not.
    pub(super) fn address_of(&self, id: &str) -> &str {
        self.addresses.written.get(id).map_or("", String::as_str)
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn address_error(&self) -> Option<&str> {
        self.address_draft.error.as_deref()
    }
}

#[cfg(any(target_os = "linux", windows))]
impl super::ComponentWorkspace {
    /// The Address field of the selected asset. Nothing for a kind that
    /// cannot be loaded, unless a file gives it an address to take away.
    pub(super) fn asset_address_controls(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let ids = self.asset_browser.selected_ids();
        let [id] = ids.as_slice() else {
            return;
        };
        let source = self.asset_browser.row_source_for(id);
        let Some(source) = source.filter(|_| self.asset_browser.can_label(&ids)) else {
            return;
        };
        let current = self.asset_browser.address_of(id).to_owned();
        if current.is_empty() && rot_assets::AddressKind::of(&source).is_none() {
            return;
        }
        let ready = !blocked
            && self.prefab_stage.is_none()
            && !self.asset_import_busy()
            && !self.authored_edit_pending();
        let draft = &mut self.asset_browser.address_draft;
        if draft.asset != *id || draft.from != current {
            *draft = AddressDraft {
                asset: id.clone(),
                from: current.clone(),
                text: current.clone(),
                error: None,
            };
        }
        let mut entered = false;
        ui.separator();
        ui.horizontal(|ui| {
            let label = ui.strong(Text::AssetAddress.plain());
            let field = ui.add_enabled(
                ready,
                egui::TextEdit::singleline(&mut draft.text)
                    .id_salt("asset_address_field")
                    .hint_text(Text::AssetAddressHint.plain())
                    .char_limit(rot_assets::MAX_ADDRESS_BYTES)
                    .desired_width(180.0),
            );
            let field = field.labelled_by(label.id);
            if field.changed() {
                draft.error = None;
            }
            entered = field.lost_focus();
            if entered && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                draft.text.clone_from(&current);
                entered = false;
            }
            field
                .on_hover_text(Text::AssetAddressTip.plain())
                .on_disabled_hover_text(Text::AssetAddressTip.plain());
        });
        let typed = draft.text.trim().to_owned();
        if entered && typed != current {
            self.change_address(id, source, current, typed);
        }
        let draft = &self.asset_browser.address_draft;
        let problem = draft.error.as_deref();
        if let Some(problem) = problem.or_else(|| self.asset_browser.addresses.problem_of(id)) {
            ui.colored_label(crate::editor_theme::colors(ui).error, problem);
        }
    }

    fn change_address(&mut self, id: &str, source: String, before: String, typed: String) {
        let checked = if typed.is_empty() {
            Ok(typed)
        } else {
            rot_assets::checked_address(&typed)
                .map_err(|error| error.to_string())
                .and_then(|address| self.address_free(id, address))
        };
        match checked {
            Ok(after) => {
                let edit = rot_assets::ImportEdit {
                    id: id.to_owned(),
                    source,
                    before: rot_assets::ImportValue::Address(before),
                    after: rot_assets::ImportValue::Address(after),
                };
                self.queue_import_edits(Text::AssetAddress, vec![edit]);
            }
            Err(error) => self.asset_browser.address_draft.error = Some(error),
        }
    }

    /// The writer checks this too, against the files themselves.
    fn address_free(&self, id: &str, address: String) -> Result<String, String> {
        let browser = &self.asset_browser;
        let key = rot_assets::address_key(&address);
        let written = browser.addresses.written.iter();
        let other = written
            .filter(|(other, _)| *other != id)
            .find(|(_, written)| rot_assets::address_key(written) == key);
        match other {
            Some((other, _)) => Err(Text::AssetAddressTaken.plain().replace(
                "{asset}",
                &browser.row_source_for(other).unwrap_or(other.clone()),
            )),
            None => Ok(address),
        }
    }
}
