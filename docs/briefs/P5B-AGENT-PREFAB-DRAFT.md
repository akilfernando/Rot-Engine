# P5B-AGENT-PREFAB-DRAFT — Use Agent in Prefab Mode

## Facts

- The Canopy Crossing trial entered Prefab Mode through `scene_prefab open`.
  The scene's Agent turn stopped and the pane became unavailable. An
  approved external app can already use MCP while the prefab is open.
- `component_prefab_stage.rs` parks the scene workspace and increments
  `document_epoch` on entry and exit. Saving within Prefab Mode keeps the
  draft and epoch. The host scene continues to identify the MCP listener.
- `connection/panel.rs` gives each Linux Agent turn a temporary app name
  and single-use approval prompt. `nonvisual.rs` fences the turn after
  every dispatched request and before dispatch after a native change.
  `end_panel_turn` revokes the named peer and outstanding requests.
- The active document's inspection and edit guards already work in
  Prefab Mode. The approved app still has the existing project access.
  In the dock, saved conversations currently address a saved scene.

## Steps

1. Keep the Agent dock available. Show the prefab name in the pane, in
   the turn context and at approval. Keep the existing project access
   description and Allow Once.
2. Park the scene's conversation on entry. Use a fresh conversation for
   each prefab visit and restore the scene's composer and conversation
   on exit. Keep scene conversation file actions out of Prefab Mode.
3. Stop the previous process, retire its named MCP capability and drop
   its unsent requests whenever the editor crosses the document boundary.
   Keep the existing save, discard, undo and external-app behavior.

## Checks

- Cover native and MCP stage transitions, existing scene conversation
  restoration, stale requests, and same-prefab saves in targeted tests.
- In a disposable copy of Nested Prefabs, let a real approved Linux
  Agent enter a prefab during a scene turn. Verify the scene turn ends,
  the new pane names the prefab and a fresh prompt needs Allow Once.
  Edit a value in the draft. Verify the asset on disk before Save
  Prefab, then confirm the shared value in the scene and Undo it there.
  Check a second visit starts fresh.
- Run the affected editor and bridge tests and the repository gate. Use a
  read-only independent review for the document and approval boundary.
