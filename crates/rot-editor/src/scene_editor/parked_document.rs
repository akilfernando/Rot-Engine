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
    /// Stop what belongs to the document being left: a turn of its Agent
    /// pane, its isolation, its terrain tools and a sound being tried.
    pub(super) fn leave_document(&mut self) {
        #[cfg(any(target_os = "linux", windows))]
        self.agent_panel.park_document();
        self.isolation = None;
        #[cfg(any(target_os = "linux", windows))]
        {
            self.close_terrain_shape();
            self.terrain_tool.exit();
        }
        self.sound_audition.stop();
    }

    /// Edit the document in `parked`, and park the one being edited there.
    /// The caller then calls [`Self::reset_document_views`].
    pub(super) fn swap_document(&mut self, parked: &mut ParkedDocument) {
        use std::mem::swap;
        swap(&mut self.session, &mut parked.session);
        #[cfg(any(target_os = "linux", windows))]
        swap(&mut self.agent_panel, &mut parked.agent);
        swap(&mut self.selection, &mut parked.selection);
        swap(&mut self.selection_anchor, &mut parked.selection_anchor);
        // Two scenes can have folders with one ID.
        self.current_folder = None;
        swap(&mut self.asset_browser.selected, &mut parked.selected_asset);
        swap(&mut self.collapsed_objects, &mut parked.collapsed_objects);
        swap(&mut self.scene_view, &mut parked.scene_view);
        swap(&mut self.hierarchy_search, &mut parked.search);
        swap(&mut self.ai_activity, &mut parked.ai_activity);
        swap(&mut self.undo_history, &mut parked.undo_history);
        swap(
            &mut self.applied_material_hashes,
            &mut parked.material_hashes,
        );
        self.isolation = None;
    }

    /// Edit `next` and hand back the document that was being edited.
    pub(super) fn park_document(&mut self, next: ComponentSession) -> ParkedDocument {
        self.leave_document();
        let mut parked = ParkedDocument::opened(next);
        self.swap_document(&mut parked);
        parked
    }

    /// Edit a parked document again. What was edited in its place is gone.
    pub(super) fn restore_document(&mut self, mut parked: ParkedDocument) {
        self.swap_document(&mut parked);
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
