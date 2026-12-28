//! The Inspector for several assets selected together.
use super::ComponentWorkspace;
use crate::strings::Text;
use eframe::egui;

impl ComponentWorkspace {
    pub(super) fn several_assets_inspector(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let kinds = self.asset_browser.selected_kinds();
        let total: usize = kinds.iter().map(|(_, count)| count).sum();
        ui.strong(
            Text::AssetsSelected
                .plain()
                .replace("{count}", &total.to_string()),
        );
        for (kind, count) in &kinds {
            ui.label(format!("{kind} · {count}"));
        }
        #[cfg(any(target_os = "linux", windows))]
        self.asset_label_controls(ui, blocked);
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = blocked;
    }
}
