# P5B-AI-EXTERNAL-HANDOFF — Run the Cart Course handoff from Claude Code

**Outcome.** A creator can work on the Cart Course follow camera with an
external AI app, make a manual adjustment, and reconnect to continue
from the latest scene.

**Why.** Both docked providers have edited and replayed the Cart Course
camera. The first external Codex trial measured an edit. The complete
external handoff is still an exit check for Reliable iteration.

**Facts checked at `64f3c03e`.**

- [Cart Course](../../examples/content/chase-camera/README.md) has a 4.5
  unit arm and 55 degree vertical field of view. The wall crosses the
  line of sight at tick 120.
- The [native stdio connection](../../crates/rot-mcp/README.md#connecting)
  supports a named app, ordinary Allow Once, explicit disconnect and
  fresh approval after reconnect. The editor can open an authored copy
  while the app uses the discovery route.
- Approved tools expose committed runtime snapshots and Game capture.
  The creator can continue to use the Inspector and shared Undo.
- The supported Claude Code CLI is installed locally. Its strict MCP
  configuration can be supplied for one trial without changing global
  client registration.

**Do, in order.**

1. Copy Cart Course to a disposable project. Open the editor through the
   app-scoped harness. Isolate the discovery directory, editor profile and
   client configuration from the creator's normal workspace.
2. Launch fresh external Claude Code with only Rot MCP. Ask it to find
   the camera, shorten its arm for the corner and preserve the field of
   view. Use ordinary Allow Once. Verify the edit, run around the corner
   with committed inputs, and obtain a Game capture. Record elapsed time
   and what context the creator had to supply. Exercise native Undo on
   the change.
3. Change the arm in the Inspector. Have the external app read the new
   value, disconnect deliberately, and verify a reconnect asks for
   approval again. Confirm the app resumes from the current scene and
   the creator's edit remains visible. Leave the creator able to continue
   by hand.
4. Save the scene and receipt. Record the approval count, provider time,
   tool calls, retries, and any obstacle to finishing the same job. Check
   the Vulkan log and verify no grants or changes escaped the fixture.

**Done when.** A fresh external Claude Code session completes the
approval, camera edit, replay and Game capture on the copied course.
The same workflow carries the manual edit through disconnect and
reconnect with fresh approval. The receipt identifies the final camera
values and distinguishes app-scoped input from physical play.

**Not now.** Changes to provider registrations, the separate ChatGPT
first-run qualification, and browser pairing.

**Sample.** Disposable copy of `examples/content/chase-camera`.
