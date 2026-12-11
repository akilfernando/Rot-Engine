# P5B-AGENT-WINDOWS-DOCK — Author a scene from the Agent pane

## Outcome

A Windows creator can open **Window → Agent**, send a prompt through a
native Codex installation and approve the turn once. The edit appears
in the same scene and Undo history as a manual edit. The transcript
shows the reply, and Stop, closing the pane or changing documents ends
the turn's access.

## Why

Windows external apps already edit an approved Rot scene. A creator
using the editor alone still has to switch apps to write and read each
prompt. Reuse the pane and consent flow used in the Linux editor.

## Facts

- `component_dock.rs` and `workspace.rs` already define the Agent pane
  and its Window action. `component_workspace.rs::agent_pane` gathers
  document and selection context. `agent_panel.rs` has the composer,
  setup actions and transcript.
- `connection/panel.rs` binds the turn to the document. The Windows
  fixture verified one-time approval and stale-binding refusal through
  the stock adapter. `agent_panel/process/windows.rs` supervises the
  provider and descendants, and passed native stop and exit checks.
- `agent_panel/conversation/persistence.rs` uses Unix directory and
  locking APIs. Reuse current-document in-memory turns in Windows.
  Keep the persistent conversation action on Linux.
- Checked-in Button Counter has a distinct Marker in Counter and a
  separate Tally scene. The Windows session smoke already launches an
  inspection editor and stock adapter with a disposable profile.

## Do

1. Reuse the native dock, Window menu, action palette, composer and
   transcript on Windows in an ordinary scene. Include selection,
   setup and model choice. Keep Linux paths and layouts working.
2. Use a native absolute `codex.exe` from the configured PATH. Use the
   stock sibling or PATH `rot-mcp.exe`, an isolated non-project working
   directory and the existing restricted provider arguments. Clear
   inherited Rot variables case-insensitively before setting the exact
   locator, binding and token. Retain the working directory for the
   turn and use the Windows job worker for all launches.
3. Use the existing native Allow Once and Deny flow. Bind the pane to
   the live scene and retire its access before Stop, close, disabling
   AI or changing documents can dispatch another edit. Preserve
   independent approved apps and creator Undo.
4. Drive the Windows inspection editor with a disposable Button
   Counter copy. Put a credential-free native provider fixture on the
   private PATH and have it use the actual `rot-mcp.exe --panel`.
   Verify Enter, approval, a guarded Marker move and reply, native
   Undo, Stop before approval and fresh access on the next turn.
   Check regular and compact layout using app-scoped input. Check
   Linux regressions and get independent trust and process review.
5. Update the creator guide with where to open the pane and which
   executable it uses. Separate evidence from the fixture and a
   signed-in stock provider. Run both exact hosted gates.

## Done when

- Windows **Window → Agent** uses the ordinary Send and approval
  path to read and edit the current scene through the stock adapter.
  Native Undo restores the edit. Stop cancels a pending turn and
  another turn requests approval. Existing project files stay intact
  until the creator saves.
- The Windows hosted app-scoped test and Linux Agent regressions pass.
  The pane uses the tested Windows Job Object worker.

## Not now

Windows Claude Code, Prefab Mode turns, asset and Console attachment
entry points, per-scene conversation restoration or persistence.
Signed-in Windows provider qualification needs a signed-in Windows host.
The parity lane owns detachable windows.

Sample is a disposable Button Counter project.
