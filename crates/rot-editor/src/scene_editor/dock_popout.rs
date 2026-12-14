//! Pop a pane out into its own native window (P5B-200). A child of
//! `component_dock`, which owns the trees and `layout.json`.
//!
//! A popped-out pane keeps its tile in the dock, hidden, so closing the
//! window shows it again in the same place. The window is an immediate
//! viewport drawn during the main window's pass, so the pane borrows the
//! editor exactly as it does in the dock.
use super::*;

/// One pane in its own window.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::scene_editor) struct PoppedPane {
    pub(super) pane: Pane,
}

#[derive(Default)]
pub(in crate::scene_editor) struct PoppedPanes {
    /// In the order they were popped out.
    pub(super) panes: Vec<PoppedPane>,
}

impl PoppedPanes {
    pub(super) fn contains(&self, pane: Pane) -> bool {
        self.panes.iter().any(|popped| popped.pane == pane)
    }
}
