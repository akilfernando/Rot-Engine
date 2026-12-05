# P5B-AI-PLAYER-HISTORY-CONFLICT — Identify Player settings conflicts in history

**Outcome.** The creator and a connected app can tell why Undo or Redo
stopped when someone changed the project’s Player settings in between.

**Why.** An old AI edit must leave a later manual edit intact. On stock,
native Redo did so, but told the creator to reopen Project Startup. No
Project Startup panel was involved in the attempted Redo.

**Facts on `8c6b3004`.** Player settings edits share the authoring
history. `component_player::publish_history` loads the current project
descriptor and asks `Observation::replace_player_window` to compare and
replace the Player profile under the existing lock. A mismatch uses
the shared Project Startup message. History applies the file operation
before it advances the cursor or revision. `project_player_edit` already
reports `stale_player_profile` when its inspected profile changed.

**Do, in order.**

1. On stock, make a guarded Player title change through MCP and Undo it
   in the editor. Give the disposable project descriptor a different
   Player title and version. Try Redo through the native menu and MCP.
   Record the diagnostic, file bytes, revision and pending history.
2. Route a Player history conflict to a short Player-specific message in
   native history and `stale_player_profile` through MCP. The message
   should point to reviewing the current Player settings. Preserve the
   locked comparison, the later authored settings and the history
   position. Keep other history and project errors on their current
   paths.
3. Repeat both Redo paths with the same manual conflict. Reopen the
   project and verify it sees the manually authored profile. Restore the
   expected Player profile alongside an unrelated valid project setting
   and show that Redo succeeds while preserving the unrelated setting.
   Add a focused regression and run the gate.

**Sample.** Use a complete disposable Graphics Settings copy. Keep the
open scene, scripts, assets and the stock sample unchanged.

**Done when.** Both workflows identify the Player settings conflict,
the manual values and pending history survive, and the normal Redo can
still run when the expected profile matches.

**Later.** Reconciliation and diagnostics for other project file
history types.
