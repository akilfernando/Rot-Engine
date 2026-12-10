# P5B-AI-PROFILER-FRAME — Read the creator's selected Profiler frame

## Outcome

An approved app can discuss the recorded editor frame the creator is
looking at in Profiler using the same track labels, values and units.

## Why

The [Play diagnostics route](../DIRECTION.md#agent-access-through-mcp)
exposes runtime state and screenshots. It cannot read a Profiler frame.
The creator has to copy the measurements before an agent can help
interpret them or compare the effects of an edit.

## Facts

- `rot-editor/src/scene_editor/profiler.rs` owns the `Recorder`. Both the
  overview and Scripts view use `Recorder::selection()` and show the
  selected frame ID. An unset selection follows the latest completed
  frame. The 300-frame ring already stays available after Stop Play and
  Profiler Pause for the open document.
- `rot-render/src/profiler/recorder.rs::EDITOR_TRACKS` supplies the labels,
  units and numeric readers the editor chart uses. GPU timing may be
  measured, unavailable, pending, unresolved at Pause, skipped while
  another readback is busy, failed or absent for a frame with no scene.
- The current MCP catalog has no command to read this recording. An
  ordinary read-only v23 command uses the existing project approval and
  remains readable while the creator pauses AI edits.

## Do

1. Add `editor_profiler_inspect` as an additional `rot_tools` command
   with empty arguments and read-only annotations. Route through the
   existing approved component command path and scene reply envelope.
2. Read one completed frame through the same selection used by the
   Profiler chart. Include recording status, recorded frame count, the
   frame ID as a decimal string, whether it follows latest or is pinned,
   and the six `EDITOR_TRACKS` values with their existing labels and
   units. Use null for a missing number or no frame, and distinguish the
   existing GPU result states. Read the resident sample age if the frame
   has one. Do not record, sample the process, collect GPU work, change
   the selection or start Play from this command.
3. Explain the handoff and the scope of an editor timing sample in the
   Profiler guide and MCP connection guide. Keep the advertised tool list
   below its byte cap.

## Done when

- Test empty, latest and pinned frame replies, missing metrics and GPU
  state. The command accepts only its empty input and needs approval for
  any project data. Test that reads leave recording, selection, Undo and
  project files unchanged, including with AI edits paused.
- In a disposable Canopy Crossing project on private Linux, record in
  the native Profiler, pause and change the selected historical frame.
  Compare the returned ID and at least one available numeric value to
  each selected chart frame. A real approved Codex or Claude Code turn
  uses the additional command to report the selected frame. Verify a
  fresh editor has no previous recording. This is data correspondence,
  with no frame-rate or platform performance claim from injected input.
- Run the affected local gate, native MCP smoke and hosted Linux and
  Windows checks.

## Not now

Starting recordings remotely, returning capture history or per-script
source, changing profiler scheduling, and reading built-game captures.

Sample: Canopy Crossing's `title.scene.json` in the editor.
