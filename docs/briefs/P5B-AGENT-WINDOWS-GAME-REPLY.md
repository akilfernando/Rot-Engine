# P5B-AGENT-WINDOWS-GAME-REPLY

**Outcome.** A creator can ask docked Codex for a Game capture on Windows,
see the image alongside its reply and open it with the keyboard or pointer.

**Why.** The Windows Agent dock can edit an open scene. Its creator needs
to see the result in the same pane before deciding what to change next.

**Facts.** The stock adapter's `viewport_screenshot` already returns
Game PNGs on Windows. The editor validates the peer, capture and scene
before `component_capture.rs` returns a ready receipt. The Linux Agent
hook matches the active turn's editor-issued app identity. It retains the
latest bounded PNG from a completed turn. `agent_panel/game_capture.rs`
renders a thumbnail and a keyboard-dismissable dialog.

**Do.** Enable that existing capture hook, completed-turn image and dialog
on Windows. Use the existing Agent visibility and document lifecycle.
Keep the Windows image in the current scene's in-memory transcript.
Extend the native Agent smoke to obtain a Game PNG through the stock
adapter. Check the panel image, keyboard dismissal and an independent
approved app's Game capture. Update the Agent guide.

**Done when.**

- A Windows docked turn obtains a ready Game image after one-time approval.
  The completed reply displays it and the creator can enlarge it and return
  focus to the thumbnail. A separate app's Game image stays out of Agent.
- Linux keeps the same flow. Receipt, decoding, cleanup and focus checks pass.
  Stop and native Undo still work, and the sample's authored files match.
- The exact candidate passes Linux and Windows CI. Inspect the native
  evidence and record which provider and graphics path ran.

**Not now.** New capture commands, provider sign-in, Windows conversation
storage or Windows Prefab Mode.

**Sample.** Button Counter. Move Marker using the existing Agent smoke
and ask for its Game image.
