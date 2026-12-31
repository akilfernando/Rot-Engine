//! Apply Import Scripts: ask the project's import scripts about textures and
//! sounds that are already imported, and change them as one batch with one
//! Undo step (`component_asset_batch.rs`). The scripts run on the project
//! worker, so Cancel and the progress in the status bar cover them too.
use super::component_asset_batch::Purpose;
use super::ComponentWorkspace;
use crate::console::Level;
use crate::strings::Text;
use eframe::egui;
use rot_assets::{AssetInfo, AssetKind, PlannedImports};
use std::path::Path;

/// Whether Apply Import Scripts can be chosen, or the reason it can't. None
/// in a project without import scripts, which does not show the command.
pub(super) type Offer = Option<Result<(), Text>>;

/// Refused assets named in the Console; the rest are counted.
const MAX_NAMED: usize = 20;

/// The command in a menu or the Inspector. Returns whether it was chosen.
pub(super) fn item(ui: &mut egui::Ui, offer: Offer) -> bool {
    let Some(offer) = offer else {
        return false;
    };
    let button = egui::Button::new(Text::ApplyImportScripts.plain());
    let response = ui
        .add_enabled(offer.is_ok(), button)
        .on_hover_text(Text::ApplyImportScriptsHint.plain());
    match offer {
        Ok(()) => response.clicked(),
        Err(reason) => {
            response.on_disabled_hover_text(reason.plain());
            false
        }
    }
}

fn applies_to(info: &AssetInfo) -> bool {
    matches!(info.kind, AssetKind::Texture | AssetKind::Sound) && info.source.starts_with("Assets/")
}

impl ComponentWorkspace {
    pub(super) fn import_scripts_offer(&self, blocked: bool) -> Offer {
        if !self.has_import_scripts() {
            return None;
        }
        Some(if self.allowed_import_scripts().is_empty() {
            Err(Text::ImportScriptsNotAllowed)
        } else if self.runtime.in_play_mode() {
            Err(Text::AssetBatchStopPlay)
        } else if self.prefab_stage.is_some() {
            Err(Text::PrefabFinishStage)
        } else if blocked || self.asset_import_busy() || self.authored_edit_pending() {
            Err(Text::AssetOperationBusy)
        } else {
            Ok(())
        })
    }

    /// Whether any of `ids` is a texture or sound with settings of its own.
    pub(super) fn import_scripts_apply_to(&self, ids: &[String]) -> bool {
        self.assets.as_ref().is_some_and(|store| {
            ids.iter()
                .any(|id| store.asset_info(id).is_some_and(applies_to))
        })
    }

    /// The textures and sounds in `folder` and the folders inside it.
    pub(super) fn apply_import_scripts_to_folder(&mut self, folder: &Path) {
        let ids = self.assets.as_ref().map_or_else(Vec::new, |store| {
            store
                .infos()
                .filter(|info| applies_to(info) && Path::new(&info.source).starts_with(folder))
                .map(|info| info.id.clone())
                .collect()
        });
        self.apply_import_scripts(ids);
    }

    pub(super) fn apply_import_scripts(&mut self, ids: Vec<String>) {
        // What made the command available may have changed since.
        let started = match self.import_scripts_offer(false) {
            None => return,
            Some(Err(reason)) => Err(reason.plain().to_owned()),
            Some(Ok(())) if !self.import_scripts_apply_to(&ids) => {
                Err(Text::ImportScriptsNothing.plain().to_owned())
            }
            Some(Ok(())) => self.start_import_scripts(ids),
        };
        self.asset_import_error = started.err();
    }

    fn start_import_scripts(&mut self, ids: Vec<String>) -> Result<(), String> {
        self.start_batch(
            Purpose::Edit(Text::ApplyImportScripts),
            Vec::new(),
            |worker, cancel, progress| worker.apply_import_scripts(ids, cancel, progress),
        )
        .map_err(|(_, message)| message)
    }

    /// Say what the scripts changed, and name what they left.
    pub(super) fn report_import_scripts(&mut self, plan: &PlannedImports, changed: usize) {
        let source = Text::EditorScriptSource.plain();
        for (asset, message) in plan.refused.iter().take(MAX_NAMED) {
            self.console
                .push(Level::Warning, source, format!("{asset}: {message}"));
        }
        let count = |text: Text, count: usize| text.plain().replace("{count}", &count.to_string());
        let more = plan.refused.len().saturating_sub(MAX_NAMED);
        if more > 0 {
            let message = count(Text::ImportScriptsMoreLeft, more);
            self.console.push(Level::Warning, source, message);
        }
        if plan.kept_roles > 0 {
            let message = count(Text::ImportScriptsRolesKept, plan.kept_roles);
            self.console.push(Level::Info, source, message);
        }
        let message =
            count(Text::ImportScriptsApplied, changed).replace("{total}", &plan.asked.to_string());
        self.console.push(Level::Info, source, message);
    }
}
