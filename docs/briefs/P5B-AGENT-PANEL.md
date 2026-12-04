# P5B-AGENT-PANEL — Prompt a local agent beside the viewport

**Outcome.** On Linux, open **Window → Agent** as an ordinary docked panel.
Choose installed Codex or Claude Code, enter a prompt, and watch an approved
agent edit the current project through the usual Rot MCP session. Stop or
close the panel and continue in the Inspector. The first trial uses Cart
Course and keeps the same shared Undo as an external client.

**Why.** A creator should be able to ask for a better view around a corner,
try the edit in Game, and hand the camera back to the agent from one window.

**Facts checked at `12dac6c1`.**

- [Docked panes](../../crates/rot-editor/src/scene_editor/component_dock.rs) and
  [actions](../../crates/rot-editor/src/workspace.rs) already handle visibility,
  saved layout, keyboard focus and the Window menu.
- [The editor](../../crates/rot-editor/src/scene_editor/connection.rs) already
  starts a private bridge, asks for approval, dispatches guarded edits, and
  drains committed publications before scene adoption. The locator filename can
  be reused on a later document. [rot-mcp](../../crates/rot-mcp/src/main.rs)
  accepts an exact locator. The pilot must also pin the bridge binding.
- Installed Codex 0.173.0 supports JSON `exec` with ignored user config and
  ephemeral turns. The installed App Server lacks that isolation switch.
  Claude Code 2.1.335 supports restricted JSON streaming and explicit MCP
  configuration. ACP can carry progress and approvals, and would require
  additional adapters here. [Codex integration surfaces](https://developers.openai.com/blog/codex-as-a-platform)
  · [Claude CLI](https://code.claude.com/docs/en/cli-reference)
  · [ACP agents](https://agentclientprotocol.com/get-started/agents)

**Do, in order.**

1. Use the normal dock and Window action. Show provider availability, active
   scene, optional attached selection, prompt, recent conversation, progress,
   and Stop. Use the text input and focus conventions from UX Standards.
2. Launch an installed CLI on explicit Send. Keep turn history bounded in the
   panel. Run provider I/O in a worker and repaint on events. Pass one Rot MCP
   server to the provider, using only the active editor's exact frozen binding.
   Reuse the ordinary named connection prompt for one-time approval of a fresh
   turn identity. The adapter may wait for approval before forwarding the first
   request. Keep normal guarded edits, Undo and commit receipts.
3. Stop, hide or switch documents by fencing the owned peer and retiring its
   provider process group. Keep completed edits and drain their receipts.
   Display provider failures and actionable missing CLI or sign-in states.
   Use the provider's existing sign-in and an isolated invocation.
4. Compare the panel with an external client on fresh Cart Course copies.
   Ask both supported agents to tune framing while preserving FOV. Inspect the
   actual Game result, Undo, Redo, change the arm by hand, and ask for a second
   edit based on that value. Record timings, approval prompts and window
   switches. Document the feature and provider boundaries.

**Done when.**

- The ordinary Window command, dock layout, prompt and controls work in a
  native workspace-2 trial. Missing or failed providers leave the editor usable.
- A late launch cannot attach to a replacement project. Denial or Stop cannot
  create a fresh edit after the owned turn is revoked. A previous committed
  edit remains available in editor Undo. Existing external MCP still works.
- Two real installed providers make a guarded camera edit on disposable Cart
  Course copies. In a handoff, a later agent reads a manual arm change and
  adjusts the camera while preserving FOV. Verify the visible result, shared
  Undo/Redo and ordinary editing after the panel closes.
- Targeted tests, native MCP smoke, hosted gate, keyboard checks and the
  independent authority review pass. Report timed observations and any
  physical-input or provider coverage left out.

**Not now.** Direct provider file edits, source diff UI, shell tools,
external connector forwarding, saved conversations and Antigravity hosting.
Existing Rot MCP authoring remains available inside the approved turn.

**Sample.** [Cart Course](../../examples/content/chase-camera/README.md).
