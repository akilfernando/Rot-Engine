use super::*;

impl ComponentWorkspace {
    pub(super) fn capture_profile_exception(&mut self) {
        if let Some(profile) = self
            .runtime
            .take_script_profile_failure(self.profiler.script_epoch())
        {
            self.profiler.capture_script_exception(profile, |id| {
                self.runtime.project_script_source(id).cloned()
            });
        }
    }

    pub(in crate::scene_editor) fn arm_profile_frame(&mut self, id: u64) {
        self.capture_profile_exception();
        self.profiler.arm_present(id);
    }

    pub(super) fn capture_play_profile(&mut self, frame: &crate::behavior_worker::Frame) {
        self.profiler.capture_play(frame, |id| {
            frame
                .scene_visit
                .as_ref()
                .and_then(|visit| visit.sources.as_ref())
                .and_then(|sources| sources.get(id))
                .or_else(|| self.runtime.project_script_source(id))
                .cloned()
        });
    }

    pub(super) fn profiled_script_action(
        &mut self,
        ctx: &egui::Context,
        action: super::super::profiler::ScriptAction,
    ) {
        use super::super::profiler::ScriptAction;
        match action {
            ScriptAction::Owner(id) => {
                if let Some(index) = self
                    .session
                    .scene()
                    .objects
                    .iter()
                    .position(|object| object.id == id)
                {
                    self.select_from_panel(ctx, DeferredSelection::Object(Some(id)));
                    self.show_pane(Pane::Hierarchy, false);
                    self.reveal_hierarchy_ancestors(index);
                    self.hierarchy_focus = Some((index, true));
                }
            }
            ScriptAction::Source {
                label,
                id,
                hash,
                project,
                line,
            } => {
                if let Some(project) = project {
                    #[cfg(target_os = "linux")]
                    {
                        self.open_project_error_source(
                            project.asset_id,
                            project.accepted_hash,
                            line,
                        );
                        return;
                    }
                    #[cfg(not(target_os = "linux"))]
                    if let Some((info, text)) = self
                        .assets
                        .as_ref()
                        .and_then(|assets| assets.ready_script(&project.asset_id))
                    {
                        if info.hash.as_deref() == Some(project.accepted_hash.as_str()) {
                            self.profiler.preview_script(label, line, text.clone());
                            ctx.request_repaint();
                            return;
                        }
                    }
                }
                let scene = self.session.scene();
                let embedded = scene
                    .script_files
                    .get(&id)
                    .map(|script| script.text.as_str())
                    .or_else(|| scene.sources.get(&id).map(|script| script.text.as_str()));
                if let Some(text) = embedded
                    .filter(|text| hash.as_deref() == Some(&rot_behavior::source_hash(text)))
                {
                    self.profiler.preview_script(label, line, text.into());
                    ctx.request_repaint();
                } else {
                    self.console.push(
                        crate::console::Level::Warning,
                        Text::LabelToggleProfiler.plain(),
                        Text::LuaErrorSourceUnavailable.plain(),
                    );
                }
            }
        }
    }
}
