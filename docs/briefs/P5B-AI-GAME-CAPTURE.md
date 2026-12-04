# P5B-AI-GAME-CAPTURE — See a Game frame without opening its tab

**Outcome.** With Scene or Agent active, a connected app can request
`viewport_screenshot {"view":"game"}` for the approved project and see
the Game camera frame. A creator can continue using the same dock and focus.

**Why.** In Cart Course the creator asks for a framing change and wants to
see the result beside the wall. An agent that can play and pause the course
should be able to inspect the resulting frame while the creator stays in
Scene. The useful handoff is a view tied to the same scene, revision and
Play run the next developer will inspect.

**Facts checked at `7d2249d3`.**

- [The capture command](../../crates/rot-editor/src/scene_editor/component_capture.rs)
  requires a painted viewport, pins scene and view revisions, admits one
  owned request, and refuses during running Play or a conflicting editor
  interaction. P5B-124 explained the inactive Game refusal. It did not
  add a render path for an inactive pane.
- [Game](../../crates/rot-editor/src/scene_editor/component_game.rs) uses
  the committed runtime frame in Play, the sequencer's frame during
  preview, and the ordinary authored draw plan while stopped.
  [The Game renderer](../../crates/rot-render/src/camera_presentation.rs)
  resolves the camera and split presentation.
- [The adapter](../../crates/rot-mcp/src/main.rs) already runs inspect,
  start and completion polling for `viewport_screenshot`. Reuse that
  tool so the compact declaration list stays within 15 KB.

**Do, in order.**

1. Reproduce the refusal in a disposable Cart Course with Game inactive.
   Verify that the same stopped or paused scene captures with Game visible.
2. Admit an explicitly requested Game capture on demand through the
   existing owner and revision guards. Use ordinary Game camera and scene
   rendering and a bounded render/readback. Do not activate or add a
   visible pane. Use the same snapshot for image and metadata. Identify
   the source, authored revision and run/tick when one exists. Preserve
   the live-Play and editor-gesture refusals, the existing visible capture
   path and the no-picking behavior of a Game frame.
3. Reuse existing cancellation, expiry and output bounds. Invalidation or
   Stop must prevent later frame/result delivery and release the permit.
   Keep the idle editor path free of new render or readback work.
4. Compare stopped and paused Game on identical fixture state with the
   visible result. Run native Cart Course, external MCP smoke, one real
   client, relevant GPU probes and the change gate. Time the ordinary
   capture separately from provider latency and document how to ask for
   the resulting view.

**Done when.**

- A real client can reset, step or pause Cart Course, capture Game with
  Scene active and read the run and tick. The creator finds the same
  active pane and can still inspect or edit the project.
- Visible Game and Scene capture retain their established behavior.
  A check detects wrong camera, stale frame, wrong owner and lost permit.
  The native capture shows the expected cart and course. The returned
  metadata names any composition differences from the visible view.
- Capture runs on request only. Record relevant render and response times,
  and qualify the changed path with native Vulkan and the project gates.

**Not now.** Continuous live streaming, desktop pixels, camera picking
in Game, new provider connectors, or a change to project approval.

**Sample.** [Cart Course](../../examples/content/chase-camera/README.md).
