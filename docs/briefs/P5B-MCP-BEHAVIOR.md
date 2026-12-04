# P5B-MCP-BEHAVIOR — Author the first mechanic through MCP

**Outcome.** In an open Basic 3D project on Linux, a creator asks a
connected app to make a cube turn when they press a button. The app uses
only MCP. The creator can play it, open the resulting graph in the usual
editor and adjust it after the app disconnects.

**Why.** Today the app can change a graph and attach it. On a fresh project
it first needs someone to create the asset. Close that handoff using the
same operation as **Assets → Create → Visual Script**.

**Facts checked at `7538cb61`.**

- [Project asset worker](../../crates/rot-editor/src/scene_editor/project_assets.rs)
  handles `FileAction::CreateScript` with `visual: true` on Linux. It
  validates the leaf name, creates a new template without overwriting, and
  confirms the imported Script is Ready with the expected compiled contents.
  `created_script` returns the confirmed ID and relative path.
- [Visual Script tools](../../crates/rot-mcp/src/visual_script_tools.rs)
  and the [source handler](../../crates/rot-editor/src/scene_editor/component_visual_script_source.rs)
  inspect and replace an existing graph. Replacement checks scene and
  asset revisions and the source digest. `scene_components_edit` attaches
  an accepted Script. `behavior_action_set` authors a named input.
- The [graph format](../VISUAL-SCRIPT.md) supports a held-button condition
  and a fixed-angle rotation. The [runtime tools](../../crates/rot-mcp/src/runtime_tools.rs)
  step the paused game and inspect its committed transforms.

**Do, in order.**

1. Add a discoverable `visual_script_create` command under `rot_tools`.
   Accept the template's name under the project's Assets root and explicit
   session, scene revision and catalog revision. Reuse the native name and
   collision rules. Scope this to the approved, open project.
2. Dispatch through the native asset worker and existing busy/draft guards.
   Leave native Assets selection and scene Undo behavior alone. Return the
   accepted ID, relative path and matching catalog revision after import and
   catalog refresh. If the worker cannot confirm a write, report how to
   inspect the asset before retrying. Keep the existing manual workflow.
3. Document the short create, inspect, replace, attach and Play route in
   the [AI guide](../guide/ai.md). Use the existing source and runtime
   commands. Update discovery and regression tests at their owners.

**Done when.**

- A real approved client discovers the operation in a disposable Basic 3D
  project. With no shell or filesystem assistance, it creates the graph,
  binds a named button and attaches the graph to the cube. One paused
  neutral step leaves orientation unchanged. The next held-input step
  turns it 15 degrees about local Y (`per_second: false`). Inspect the
  committed transform. Save, reopen and play the same behavior.
- A conventional editor user can create and edit the same kind of graph
  with AI disconnected. Check the ordinary Play/input path. Undoing the
  scene attachment detaches the component and preserves the source asset.
- Alternate on that same graph. After the app reads it, change the angle
  in the graph editor and save it. A replacement guarded by the earlier
  read must be refused and preserve the manual value. Have the app reread
  the graph and change a different property. Reopen it by hand and see
  both edits. Count the MCP calls and time the warm edit to visible Play
  feedback, recording any step that needed the creator.
- Stale revisions, duplicate names and out-of-project paths leave existing
  files intact. Retrying after an uncertain result cannot replace an
  existing script. The asset worker and MCP tests, docs gate and native
  bridge smoke pass. Report the exact client and platform exercised.

**Not now.** General file writes, Lua source authoring, browser pairing,
new-project creation and build initiation are separate work. Keep the
Linux worker boundary explicit on other platforms.

**Sample.** A disposable project created from **Basic 3D**, using its cube
as the gate. The [larger fantasy-game exercise](../DIRECTION.md#from-a-creative-brief-to-a-playable-foundation)
explains where this first mechanic fits.
