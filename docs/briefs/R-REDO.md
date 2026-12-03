# Preserve Redo when an editor script fails

**Outcome.** A creator can Undo an edit, try an editor tool that fails, and still Redo the original edit.

**Facts at `4feeb7c3`.** Ordinary commits clear Redo in [component_session.rs](../../crates/rot-scene/src/component_session.rs). [editor_scripts.rs](../../crates/rot-editor/src/scene_editor/editor_scripts.rs) undoes the failed script's tail and discards those redo entries. [The existing test](../../crates/rot-editor/src/scene_editor/editor_scripts_tests.rs) expects history to change from (0, 1) to (0, 0) while reporting that nothing changed.

1. Preserve pre-run history for rollback through the shared session. Cover validation errors, runtime failures and a run that cannot be squashed. Keep the existing guarded operations, revision semantics and selection restore.
2. Change the regression to actually Redo the prior command. Check the resulting content, ownership and label for prior human and AI edits. Check a successful multi-edit script remains one Undo step, and standard redo invalidation still occurs after a successful divergent edit.
3. Run the focused editor script and session-history tests plus the ordinary gate. Exercise a failing tool on a disposable project with a pending Redo.

**Sample.** Use the existing two-edits-then-fail fixture. Editor script discovery performance is a separate follow-up.
