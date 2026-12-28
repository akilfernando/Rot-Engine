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

    /// The Memory tab's requests, and a snapshot waiting for Play. Costs a
    /// few field reads when nothing was asked for.
    pub(in crate::scene_editor) fn service_memory_snapshot(&mut self, ctx: &egui::Context) {
        use super::super::profiler::memory::{Pending, PLAY_WAIT};
        let memory = &mut self.profiler.memory;
        if std::mem::take(&mut memory.take_requested) && memory.pending.is_none() {
            let renderer = self
                .screen_color_renderer
                .as_ref()
                .and_then(rot_render::memory_rows);
            // Sounds are decoded once, by the editor's assets; Play shares them.
            let rows = self
                .assets
                .as_ref()
                .map(|assets| rot_app::memory_snapshot::sound_rows(&assets.sound_snapshots()))
                .unwrap_or_default();
            self.profiler.memory.pending = Some(Pending {
                request: self.runtime.request_memory(),
                started: std::time::Instant::now(),
                resident: super::super::profiler::resident_bytes(),
                renderer,
                rows,
            });
        }
        if std::mem::take(&mut self.profiler.memory.open_requested) {
            let picked = crate::platform::dialogs::pick_file(
                Text::ProfileOpenSnapshot.plain(),
                "Memory Snapshot",
                &["json"],
            );
            if let Some(path) = picked {
                self.profiler.open_snapshot(&path);
            }
        }
        if let Some(id) = self.profiler.memory.reveal.take() {
            let owner = self.assets.as_ref().and_then(|assets| {
                assets
                    .asset_info(&id)
                    .is_none()
                    .then(|| assets.model_mesh_owner(&id).map(|model| model.id.clone()))
                    .flatten()
            });
            let _ = self.asset_browser.reveal(owner.as_deref().unwrap_or(&id));
        }
        let Some(pending) = &self.profiler.memory.pending else {
            return;
        };
        let play = pending
            .request
            .and_then(|request| self.runtime.take_memory(request));
        if pending.request.is_none() || play.is_some() || pending.started.elapsed() >= PLAY_WAIT {
            let browser = &self.asset_browser;
            self.profiler
                .memory
                .finish(play, |id| browser.asset_label(id).map(str::to_owned));
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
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
