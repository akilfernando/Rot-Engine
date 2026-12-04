# P5B-CAMERA-PRESETS — Try two follow-camera framings

**Outcome.** A creator or a connected agent can find two reasons to change
the framing of an existing Third Person Follow camera, try either one and
hand the result back for ordinary numeric editing.

**Why.** The [collection design](../AUTHORING-PRESETS.md) needs a first
usable entry with a small, inspectable effect. Cart Course gives an agent
and a creator the same moving subject, wall and annotated baseline.

**Facts checked at `b7dbd2f4`.**

- [Cart Course](../../examples/content/chase-camera/cart-course.scene.json)
  has object `chase`, camera component `chase-view`, target `cart`,
  arm distance 4.5, vertical FOV 55 and bound look axes. The
  [reference run](../../examples/content/chase-camera/README.md) checks
  obstruction and recovery against the original 4.5-unit arm.
- The [follow-camera Inspector](../../crates/rot-editor/src/scene_editor/component_chase_camera.rs)
  edits one field of the current view. Existing
  [Inspector and MCP tests](../../crates/rot-editor/src/scene_editor/component_inspector_commit_tests.rs)
  exercise numeric commits, view replacement, stale rejection, Undo and
  save/reopen. The [scene type](../../crates/rot-scene/src/chase_camera.rs)
  owns validation.
- [MCP component editing](../../crates/rot-mcp/src/component_tools.rs)
  can replace an inspected Camera component. Preserve the whole current
  component including priority, output, look actions and fields added in
  newer scenes. The [catalog](../../crates/rot-mcp/src/tool_catalog.rs)
  serves reference topics on demand.

**Do, in order.**

1. Put two named framing examples and their world-unit values with the
   follow camera in `rot-scene`. Try **Closer framing** at 3 and **Wider
   framing** at 6 for this course. Describe each as a starting point for
   seeing more of the subject or its surroundings. These numbers express
   the proposed pilot's intent. Keep the new-camera and sample defaults.
2. Make the examples discoverable beside **Arm Distance** in the existing
   Inspector. Show the value before choosing it. Route the choice through
   the numeric edit's undoable commit. Keep direct numeric entry, keyboard
   navigation, and an unchanged scene when the creator dismisses the choices.
3. Serve those same entries through a discoverable `rot_tools` topic with
   scope, units, trade-offs and the ordinary inspect/edit route. Describe
   how to inspect a target, change only `view.arm_distance` on the complete
   returned component, and issue a guarded `scene_components_edit`
   replacement. Discovery and description are read-only. Use the shared
   example values in both surfaces. Link the entry from the camera guide.

**Done when.**

- In two disposable copies of Cart Course, apply 3 and 6 respectively.
  Compare the same unobstructed Game view and inspect the stored values.
  Play past the wall. The baseline sample and its existing checks still
  pass. A user working with AI disconnected can try either value, type
  5.2, undo, redo, save and reopen.
- With only MCP, a real client finds the entries and edits the same camera.
  After its read, change another field in the Inspector. Its stale write
  is refused. After rereading, it changes only the arm. Undo restores the
  previous arm and keeps the manual edit. Exercise populated look actions,
  non-default priority and an assigned output in the regression case.
- Switching examples once makes one Undo step. Picking the current value
  makes none. A custom value outside the two examples still works within
  the existing engine limits. Report time and calls from a warm tuning
  request to visible feedback, the actual client used, and any handoffs.

**Not now.** The general index, reusable project presets, controller
assembly, look profiles and native MCP Skills transport are later slices.

**Sample.** [Chase Camera cart course](../../examples/content/chase-camera/README.md).
