# Queue dock pane requests during active dock layout

**Outcome.** Opening a pane from the Profiler (or any docked pane) focuses it and preserves both layouts across the next frame and editor reopen, in Edit and Play.

**Facts at `2aafab5e`.** [component_dock.rs](../../crates/rot-editor/src/scene_editor/component_dock.rs) takes `self.dock` out of `ComponentWorkspace` before running `tree.ui(&mut Dock { editor: self, ... }, ui)` and restores `self.dock = Some(tree)` afterward. [component_profiler.rs](../../crates/rot-editor/src/scene_editor/component_profiler.rs) calls `self.show_pane(Pane::Hierarchy, false)` inside `pane_ui`, and [component_workspace.rs](../../crates/rot-editor/src/scene_editor/component_workspace.rs) can dispatch commands from `Pane::Scene`. Seeing `self.dock == None`, `ensure_dock()` reloads `layout.json` from disk, overwrites `self.other_dock`, mutates the reloaded tree, and `dock_ui` then overwrites `self.dock` with the stale `tree` (losing the pane switch while `flush_layout()` persists the clobbered `other_dock`). [component_sequencer.rs](../../crates/rot-editor/src/scene_editor/component_sequencer.rs) already works around this for one pane with `pending_pane`.

1. Track when `dock_ui` holds `self.dock` and queue dock mutations (`show_pane`, `hide_pane`, `toggle_pane`, `switch_layout`, `reset_layout`) while `self.dock` is borrowed out. Apply queued ops at a safe frame boundary right after restoring `self.dock = Some(tree)` (and before `dock_ui` takes the tree), requesting a repaint when ops were queued. Preserve `pane_focus`, `closing_tabs` and `egui_tiles`'s rule against hiding a tile mid-frame.
2. Add a regression test that fails on the original code: trigger `profiled_script_action` (`ScriptAction::Owner`) while `dock_ui` is executing with a hidden `Hierarchy` tab and modified `other_dock`, confirm `Hierarchy` opens and focuses on the next frame, `other_dock` is untouched, and the saved `layout.json` survives reopen in both Edit and Play.
3. Run focused `rot-editor` dock and profiler tests plus `python3 scripts/check.py --base main`.

**Sample.** Use an in-process `egui` `ComponentWorkspace` test with a saved `layout.json`.
