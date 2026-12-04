# P5B-GUIDANCE-WALK — A third-person walk from fresh Basic 3D

**Outcome.** From a freshly created Basic 3D project on Linux, a creator
or an approved MCP-only client can create an editable walking behavior,
wire actions, a controller, ground and a follow camera, and play a short
route. A later speed change preserves the creator's camera framing.
This exercises G02, G04, G08, G11 and G12.

**Why.** A follow camera is only part of a playable controller. The
project needs movement code and the floor needs to stop the player.
A small opt-in Lua starter makes both the logic and the speed available
for later edits in the ordinary project.

**Facts checked at `9827ea19`.**

- [Basic 3D](../../crates/rot-editor/src/scene_editor/project_picker/templates.rs)
  creates ground and cube meshes, a sun and a camera. It supplies neither
  player behavior, action bindings nor the solid floor collider.
- [Belt Crossing's courier](../../examples/content/belt-crossing/Assets/courier.lua)
  normalizes two axes and calls `CharacterController:move` with a
  displacement scaled by elapsed time. Its delivery and UI logic belongs
  to the sample. [Canopy's player](../../examples/rot-platformer/Assets/player.lua)
  exposes speed but also depends on an animator, rig and game events.
- [Assets creation](../../crates/rot-editor/src/scene_editor/project_assets.rs)
  creates Lua or Visual Script sources and verifies the accepted script
  text. At `75f25907` the worker selects the expected text by extension.
  [Visual Script creation](../../crates/rot-editor/src/scene_editor/component_visual_script_create.rs)
  already shares the native job and guards and returns a Ready receipt.
  Carry the selected template through the worker to verify the Lua starter
  and reuse the bridge path. The [Visual Script compiler](../../crates/rot-assets/src/visual_script.rs)
  implements a transform move. Ground and wall behavior here requires the
  character-controller API.
- Existing [action](../../crates/rot-mcp/src/behavior_tools.rs),
  [component](../../crates/rot-mcp/src/component_tools.rs) and
  [runtime](../../crates/rot-mcp/src/runtime_tools.rs) tools cover binding,
  attaching and stepping. Check current tool schemas against their handlers.

**Do, in order.**

1. Follow the baseline on an ordinary new Basic 3D disposable project
   and record the first missing operation. Offer one named **Walk
   Controller** Lua starter from the native Assets creation path and
   through MCP discovery. Accept a built-in template choice and project
   asset name. Reuse asset validation,
   collision handling and Ready verification. Preserve existing Lua and
   Visual Script creation. Return the accepted asset ID and relative path.
2. Keep the starter project-owned. Expose speed as a number the Inspector
   can edit, declare the named axes the recipe uses, and use normalized
   planar input plus ground contact through the controller. Use world axes
   for the first example and explain the choice. If a creator asks for
   camera-relative walking, it needs the actual follow-target heading
   and look angle. Verify that variation after rotating the camera before
   claiming it. The stock project and new camera defaults stay intact.
3. Place a short route with solid floor, doorway, low step and wall; fit
   a controller to its player and set a Third Person Follow camera. Put
   the assembly and tuning recipe in editor help and MCP discovery. Reuse
   the camera pilot for framing if available, and the ordinary arm field
   otherwise. Keep floor setup, speed and framing independently editable.

**Done when.**

- Starting **after the project is opened and the client approved**, the
  real MCP client creates the starter, binds inputs, attaches it and
  enters Play without a shell or file injection. Inspect committed state.
  Neutral input does not drift horizontally, straight input covers the
  expected distance over fixed ticks on level ground, diagonal input does
  not exceed the configured speed, and the fitted player clears the chosen
  doorway and step but cannot pass the wall. Check the Game view.
- Change the camera arm by hand after the agent inspects the scene. A
  guarded stale edit preserves it; reread and change only speed. Replay
  the same input, verify the new displacement, then save/reopen. A creator
  with the agent disconnected can create the behavior, edit speed and play
  with native input. Verify the game starts and moves in a relocated Linux
  build. Attribute editor/CLI packaging and physical device tests accurately.
- Duplicate creation does not overwrite an existing source; uncertain
  results can be inspected before retrying. Undo on a scene attachment
  preserves the project asset. Timing covers first controllable frame
  and a warm tuning edit. Report client, interventions and outstanding
  platform coverage. Run the applicable [Playbook checks](../PLAYBOOK.md).

**Not now.** A full Lua source editor over MCP, combat, authored plot,
game-wide input migration and project creation from hosted chat.

**Sample.** A disposable [Basic 3D](../guide/getting-started.md#create-a-project)
project with one short route, independent of Canopy's assets.
