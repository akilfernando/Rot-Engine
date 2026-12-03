# Preserve recoverable work until the creator resolves it

**Outcome.** A crash leaves a recoverable copy of committed edits. Recoverable raw field text and prefab drafts are offered separately where feasible. Only explicit acceptance or discard retires the original slot, within a documented bound.

**Facts at `4feeb7c3`.** [Scene recovery](../../crates/rot-editor/src/scene_editor.rs) schedules from committed state and publishes a fresh sibling. [ComponentWorkspace](../../crates/rot-editor/src/scene_editor/component_workspace.rs) captures the scene separately from raw Inspector input. [ADR 0039](../decisions/0039-pending-recovery-repair.md) predates the current component authoring model.

1. Map capture, publish, acknowledgment, discard and pruning for ordinary scenes and prefab drafts. Implement explicit acknowledgment after sibling publication. Guard against wrong-document reuse and partial writes. Keep the original project bytes intact.
2. Persist recoverable draft text with its document, target and field identity, separately from validated content. Invalid text must never silently become authored data. Expose recoverable drafts clearly and document unsupported draft types or capacity limits.
3. Exercise a committed edit, unfinished valid and invalid input, prefab draft, failed publication, second crash after publishing a sibling, explicit accept/discard, and full slot storage. Verify source bytes, intended slot lifetime and reopen behavior. Run focused tests and the gate.

**Sample.** Use a throwaway scene and linked prefab. Preserve the native editing workflow and existing bounded recovery store.
