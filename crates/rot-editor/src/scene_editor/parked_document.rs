//! A scene's editing state while another document is edited in its place.
//! Prefab Mode parks its scene here, and so does a switch to another open
//! scene.
use super::*;

pub(super) struct ParkedDocument {
    pub(super) session: ComponentSession,
    #[cfg(any(target_os = "linux", windows))]
    pub(super) agent: crate::scene_editor::agent_panel::AgentPanel,
    selection: HashSet<String>,
    selection_anchor: Option<String>,
    selected_asset: Option<String>,
    pub(super) collapsed_objects: HashSet<String>,
    pub(super) scene_view: SceneViewState,
    search: component_hierarchy_search::Search,
    pub(super) ai_activity: component_ai_activity::RecentActivity,
    undo_history: component_undo_history::UndoHistory,
    pub(super) material_hashes: BTreeMap<String, String>,
}

impl ParkedDocument {
    /// A document that was opened and not edited yet.
    pub(super) fn opened(session: ComponentSession) -> Self {
        Self {
            session,
            #[cfg(any(target_os = "linux", windows))]
            agent: Default::default(),
            selection: HashSet::new(),
            selection_anchor: None,
            selected_asset: None,
            collapsed_objects: HashSet::new(),
            scene_view: SceneViewState::default(),
            search: Default::default(),
            ai_activity: Default::default(),
            undo_history: Default::default(),
            material_hashes: BTreeMap::new(),
        }
    }
}

impl ComponentWorkspace {
    /// Edit `next` and hand back the document that was being edited. A turn
    /// of its Agent pane stops. The caller chooses the selection and the
    /// view, then calls [`Self::reset_document_views`].
    pub(super) fn park_document(&mut self, next: ComponentSession) -> ParkedDocument {
        #[cfg(any(target_os = "linux", windows))]
        self.agent_panel.park_document();
        // Isolation belongs to the document it was made in.
        self.isolation = None;
        #[cfg(target_os = "linux")]
        self.terrain_tool.exit();
        self.sound_audition.stop();
        ParkedDocument {
            session: std::mem::replace(&mut self.session, next),
            #[cfg(any(target_os = "linux", windows))]
            agent: std::mem::take(&mut self.agent_panel),
            selection: std::mem::take(&mut self.selection),
            selection_anchor: self.selection_anchor.take(),
            selected_asset: self.asset_browser.selected.take(),
            collapsed_objects: std::mem::take(&mut self.collapsed_objects),
            scene_view: std::mem::take(&mut self.scene_view),
            search: std::mem::take(&mut self.hierarchy_search),
            ai_activity: std::mem::take(&mut self.ai_activity),
            undo_history: std::mem::take(&mut self.undo_history),
            material_hashes: std::mem::take(&mut self.applied_material_hashes),
        }
    }

    /// Edit a parked document again. What was edited in its place is gone
    /// unless the caller parked it.
    pub(super) fn restore_document(&mut self, parked: ParkedDocument) {
        self.session = parked.session;
        #[cfg(any(target_os = "linux", windows))]
        {
            self.agent_panel = parked.agent;
        }
        self.selection = parked.selection;
        self.selection_anchor = parked.selection_anchor;
        self.asset_browser.selected = parked.selected_asset;
        self.collapsed_objects = parked.collapsed_objects;
        self.scene_view = parked.scene_view;
        self.isolation = None;
        self.hierarchy_search = parked.search;
        self.ai_activity = parked.ai_activity;
        self.undo_history = parked.undo_history;
        self.applied_material_hashes = parked.material_hashes;
    }

    /// Another document is edited now: every view starts from it, and an
    /// agent's request made for the document just left is refused.
    pub(super) fn reset_document_views(&mut self) {
        self.document_epoch = self.document_epoch.wrapping_add(1);
        #[cfg(any(target_os = "linux", windows))]
        self.asset_browser.clear_pending_agent_attachment();
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        self.runtime.invalidate_authored_fault_run();
        self.hierarchy_search_index = Default::default();
        self.hierarchy_search_reveal = None;
        self.selection_after_property = None;
        // The lock named objects in the document just left.
        self.inspector_lock = None;
        self.rejected_camera_output_revision = None;
        self.camera_authoring = Default::default();
        self.material_usage = Default::default();
        self.asset_uses = None;
        self.error = None;
        self.refresh();
    }
}
