//! Play From Scene View: a start place that changes only the Play snapshot.
//! The session's scene, the live-edit base and the scene a Play reload
//! returns to stay as saved.

use super::{PlayShortcut, RuntimeUi};
use rot_scene::component_scene::{Component, ComponentScene, ObjectNode};

/// Where Play From Scene View starts: the snapshot's replaced values.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlayStart {
    /// Objects whose local transform the snapshot replaces.
    pub transforms: Vec<(String, rot_scene::Transform)>,
    /// A Camera component whose view the snapshot replaces.
    pub camera: Option<(String, rot_scene::component_scene::CameraView)>,
    /// A Console warning, given once when the run starts.
    pub note: Option<&'static str>,
}

impl PlayStart {
    fn apply(&self, scene: &mut ComponentScene) {
        for (id, transform) in &self.transforms {
            if let Some(object) = scene.objects.iter_mut().find(|object| object.id == *id) {
                object.transform = transform.clone();
            }
        }
        let Some((id, view)) = &self.camera else {
            return;
        };
        for component in scene
            .objects
            .iter_mut()
            .flat_map(|object| object.components.iter_mut())
            .filter(|component| component.id == *id)
        {
            if let Component::Camera { view: authored, .. } = &mut component.kind {
                *authored = view.clone();
            }
        }
    }

    /// Apply to Scene keeps the saved transform and camera view of what
    /// this start moved. Returns whether it kept anything.
    pub(crate) fn keep_saved(&self, saved: &ObjectNode, applied: &mut ObjectNode) -> bool {
        let mut kept = false;
        if self.transforms.iter().any(|(id, _)| *id == applied.id)
            && applied.transform != saved.transform
        {
            applied.transform = saved.transform.clone();
            kept = true;
        }
        if let Some((camera, _)) = &self.camera {
            let saved_camera = saved.components.iter().find(|c| c.id == *camera);
            let applied_camera = applied.components.iter_mut().find(|c| c.id == *camera);
            if let (Some(saved), Some(applied)) = (saved_camera, applied_camera) {
                if applied.kind != saved.kind {
                    applied.kind = saved.kind.clone();
                    kept = true;
                }
            }
        }
        kept
    }
}

impl RuntimeUi {
    /// Play From Scene View: the next editor Play starts from `start`.
    pub(crate) fn queue_play_from_view(&mut self, start: PlayStart) {
        self.play_start_request = Some(start);
        self.queue_shortcut(PlayShortcut::Play);
    }

    /// The start the running Play uses, while it is not the saved one.
    pub(crate) fn play_start(&self) -> Option<&PlayStart> {
        self.play_start.as_ref()
    }

    /// An editor Play or Step that enters Play mode takes a queued start, or
    /// goes back to the saved start. True when the run must reset for it.
    pub(super) fn take_play_start(&mut self, recording: bool) -> bool {
        let request = self.play_start_request.take();
        self.play_start = request.filter(|_| !recording);
        self.play_start.is_some()
    }

    /// Stop and a runtime reset through MCP return to the saved start.
    pub(super) fn clear_play_start(&mut self) {
        self.play_start_request = None;
        self.play_start = None;
    }
}

/// The Play snapshot with the current start applied. Takes fields, not the
/// runtime, so the reset's clip decoder can keep its borrow.
pub(super) fn with_play_start(
    start: &mut Option<PlayStart>,
    logs: &mut Vec<rot_behavior::ScriptLog>,
    mut scene: ComponentScene,
) -> ComponentScene {
    let Some(start) = start.as_mut() else {
        return scene;
    };
    start.apply(&mut scene);
    if let Some(note) = start.note.take() {
        logs.push(rot_behavior::ScriptLog {
            binding_id: String::new(),
            object_id: String::new(),
            level: rot_behavior::ScriptLogLevel::Warning,
            message: note.to_owned(),
            location: None,
        });
    }
    scene
}
