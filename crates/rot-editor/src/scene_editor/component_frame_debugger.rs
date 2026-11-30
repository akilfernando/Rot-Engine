use super::*;

impl ComponentWorkspace {
    pub(super) fn observe_frame_debugger(&mut self, frame: Option<&crate::behavior_worker::Frame>) {
        if !self.frame_debugger.active() {
            return;
        }
        self.frame_debugger
            .observe(super::super::frame_debugger::Scope {
                revision: self.session.revision(),
                assets: self
                    .runtime_asset_revision
                    .or_else(|| self.assets.as_ref().map(rot_assets::AssetStore::revision)),
                play: frame.map(|frame| (frame.key, frame.visit_number(), frame.scene.id.clone())),
            });
    }

    pub(super) fn frame_debugger_ui(&mut self, ui: &mut egui::Ui) {
        let meshes = &self.asset_browser;
        let assets = self.assets.as_ref();
        let authored = &self.session.scene().materials;
        let playing = self
            .runtime
            .displayed_frame()
            .map(|frame| &frame.scene.materials);
        self.frame_debugger.ui(
            ui,
            |id| meshes.imported_mesh_label(id).map(str::to_owned),
            |id| {
                playing
                    .and_then(|materials| materials.get(id))
                    .or_else(|| authored.get(id))
                    .and_then(|material| material.name.clone())
                    .or_else(|| {
                        assets
                            .and_then(|assets| assets.asset_info(id))
                            .map(|info| info.source.clone())
                    })
            },
        );
    }
}
