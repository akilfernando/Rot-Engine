# P5B-GUIDANCE-LOOK — Two grounded looks on the same scene

**Outcome.** A creator or MCP-only agent can try a cool overcast coast and
warm low sun on the same Harbor Bell scene, keep the framing and stone
material, and tune one surface afterward. One guide serves both developers.
This isolates the visual decisions in inventory cases A19, A21, A27 and A34.

**Why.** “Realistic” describes material behavior and still leaves room for
distinct atmospheres. Matched shots reveal what a light or sky choice
actually changed. Harbor's existing stone stands in for the basalt exercise.

**Facts checked at `9827ea19`.**

- [Harbor Bell](../../examples/content/harbor-bell/harbor-bell.scene.json)
  uses a fixed Game camera `camera-component`, Evening Sun `sun-component`
  and Bell Pedestal with material `stone` at dielectric roughness 0.88.
  Its Surface HDR exposure starts at 0 EV. The sun's shadows start disabled.
- [Scene Display](../../crates/rot-editor/src/scene_editor/component_display.rs)
  exposes the same procedural sky presets as the [scene type](../../crates/rot-scene/src/surface.rs).
  Studio and Sunset are possible starting points. `scene_display_set`
  preserves omitted top-level groups. A supplied nested value must carry
  forward fields the edit intends to keep.
- [Material inspection and edits](../../crates/rot-editor/src/scene_editor/component_material.rs)
  expose users and accepted values. The [material command parser](../../crates/rot-editor/src/scene_editor/material_commands.rs)
  expects a material payload and can default omitted fields. Use current
  guards, preserve existing texture roles, and omit optional shader/graph
  source commands on an edit to a scalar. [Capture metadata](../../crates/rot-editor/src/scene_editor/component_capture.rs)
  identifies the view and camera; MCP screenshots are bounded thumbnails.

**Do, in order.**

1. Start with independent disposable copies of the full sample. Before
   adding guidance, time one warm change through native controls and one
   through a private approved MCP client. Pin the same Game camera,
   dimensions and exposure. Record a native reference image.
2. Publish a short creator guide for the two looks with one source of
   instructions, reachable from [Set the look](../guide/look.md) and a
   discoverable on-demand `rot_tools` topic. Identify the editable sky,
   sun color/intensity and sun direction. Keep the stone and framing the
   same in the primary comparison. Explain custom values and how to
   preserve the current grade, effects, AA and material finish.
3. Apply through existing editor controls and MCP. Inspect display and
   material state first, and read the light component and sun transform
   before replacing either. Preserve translation, scale and other light
   settings. Introduce a scalar roughness change as a separate experiment.
   Keep the scope and shared Undo behavior of each normal edit visible.

**Done when.**

- Two matched native Game views of the unchanged scene geometry show
  distinguishable lighting directions or sky treatments. Capture the same
  views through the named MCP client and read back the authored values.
  Native inspection confirms the intended material response, and exposes
  custom values. State which judgments still need creator review.
- A manual edit changes the stone finish while the agent is preparing a
  sky edit. The stale edit is refused. Rereading and applying preserves
  the finish, and Undo of the sky edit keeps the manual change. Save and
  reopen the resulting look. Independently exercise the editor with AI
  disconnected and check the intended look in a relocated build.
- Compare warm edit-to-view time and calls with the baseline, report any
  context or file handoff, and run the docs/affected-code gate, native MCP
  smoke and applicable UI or GPU checks from [PLAYBOOK](../PLAYBOOK.md).
  Measure any claimed frame-cost change on an appropriate target.

**Not now.** A new shader, new renderer preset, generic catalog/browser,
HDR qualification and an automatic art-quality score are separate work.

**Sample.** [Harbor Bell](../../examples/content/harbor-bell/README.md).
