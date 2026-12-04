# P5B-AI-PLAY-FOCUS — Keep the editing view during AI Play

**Outcome.** A docked or external agent can reset, run, pause, step and
stop a Play session without activating another pane or automatically
claiming Game input. A creator can still start Play from the editor,
with the configured Game switch and maximize behavior, or click into
Game to take over an agent-started run.

**Why.** In the Cart Course trial Codex reset the scene and committed
a step, but Reset opened Game during the turn. The same approved turn
returned the requested paused image while Scene stayed active after
turning off Switch to Game on Play in the disposable test preferences.
An agent can get that feedback without asking the creator to change
their preferences or losing their place.

**Facts checked at `03070236`.**

- [The component MCP path](../../crates/rot-editor/src/scene_editor/component_mcp.rs)
  routes runtime commands to the same asynchronous runtime used by
  [the Play toolbar](../../crates/rot-editor/src/scene_editor/component_chrome.rs).
- [The dock](../../crates/rot-editor/src/scene_editor/component_dock.rs) sees the
  first transition into Play from either source and applies Switch to Game on
  Play. It records the previous pane and requests Game input when it does so.
  Maximize on Play depends on whether Game is the focused view.
- [Runtime commands](../../crates/rot-editor/src/behavior_ui/runtime_debug.rs)
  return an operation receipt. Reset can be superseded before the committed frame
  becomes visible. Native Play can also be started by a remappable shortcut.

**Do, in order.**

1. Reproduce through native Cart Course with the default switch enabled.
   Leave Scene active and approve a disposable agent's reset, step and capture.
   Record which pane is active before and after, the committed run and tick,
   and whether Game took input.
2. Carry the successful Play entry's origin to the dock transition. Native
   Play, including the toolbar shortcut, applies the existing switch and
   restore behavior. MCP entry keeps the current pane, focus and layout.
   Do not add a wire field, preference or new permission. Keep ordinary
   runtime blocking, explicit Game interaction and input ownership.
3. Protect the pending Reset and Stop boundaries. A refused or superseded
   request must not alter the UI behavior of a later native Play. An MCP
   request in a manually started run must not discard its recorded return
   view. Stop of an MCP-started run must leave the creator's most recent
   pane choice in place.
4. Use both the docked and external routes in the disposable project.
   Verify native Play, Game, keyboard reach, Stop and the focus setting.
   Document when the preference applies in Play and build and the AI guide.
   Run the change gate.

**Done when.**

- A real Agent client resets and steps Cart Course with the ordinary
  preferences, gets the paused offscreen Game frame with its run and tick,
  and the test editor still shows Scene and the Agent. External MCP has
  the same behavior and can Stop the run.
- A creator can click into Game and use the existing controls during a
  run started by an agent. Starting and stopping a manual run still follows
  the enabled or disabled preference.
- A regression covers asynchronous entry, failure or supersede, and stopping
  both kinds of entry. A configured manual Play continues to restore its
  prior pane.

**Not now.** Remote keyboard focus controls, setting changes from MCP, a
separate remote runtime, or changes to Play input or authorization.

**Sample.** [Cart Course](../../examples/content/chase-camera/README.md).
