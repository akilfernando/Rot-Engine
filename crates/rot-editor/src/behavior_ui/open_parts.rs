//! The scenes open beside the active one, which Play starts with it.
use super::RuntimeUi;
use rot_scene::component_scene::ComponentScene;
use std::sync::Arc;

/// Another open scene as the editor shows it.
#[derive(Clone, Debug)]
pub(crate) struct OpenPart {
    pub file: String,
    /// The open document and its revision: another content has other numbers.
    pub version: (u64, u64),
    pub scene: Arc<ComponentScene>,
}

/// What the next run starts with, and what the current one started with.
#[derive(Default)]
pub(super) struct OpenParts {
    next: Vec<OpenPart>,
    running: Vec<(u64, u64)>,
    /// A Play Check is being recorded: it runs the active scene alone.
    alone: bool,
}

impl OpenParts {
    pub(super) fn next(&self) -> &[OpenPart] {
        if self.alone {
            &[]
        } else {
            &self.next
        }
    }

    pub(super) fn set_alone(&mut self, alone: bool) {
        self.alone = alone;
    }

    pub(super) fn started(&mut self) {
        self.running = self.next().iter().map(|part| part.version).collect();
    }

    /// Whether the scenes open now are the ones the run has.
    pub(super) fn is_current(&self) -> bool {
        self.running.len() == self.next.len()
            && self
                .running
                .iter()
                .zip(&self.next)
                .all(|(running, next)| *running == next.version)
    }
}

impl RuntimeUi {
    pub(crate) fn set_open_parts(&mut self, parts: Vec<OpenPart>) {
        self.open_parts.next = parts;
        self.open_parts.alone = false;
    }
}
