# P5B-AI-SHARED-PLAYER — Carry a playable player between two scenes

**Outcome.** A creator can use the same Walk Controller player in two
saved rooms, review one shared change and hand the project to a fresh
approved app that can pick up the current room.

**Why.** The rollout calls for visibly sharing a player across levels.
Listing scenes and reviewing Lua each work in isolation. A complete
handoff will show how often a creator has to intervene or restate context
when they use those tools to grow one project.

**Facts checked at `8a5b8ba5`.**

- [The Basic 3D guide](../guide/walk-controller.md) documents manual and
  MCP setup for a playable third-person controller.
- [Prefab save and placement](../../crates/rot-editor/src/scene_editor/component_prefabs.rs)
  link the selected object to an asset and place more instances. The
  [prefab resolver](../../crates/rot-scene/src/component_prefab.rs) remaps
  the Script target and keeps its file-backed source ID.
- [File → New Scene](../../crates/rot-editor/src/scene_editor/component_new_scene.rs)
  gives the sibling scene a camera and retains input actions. The creator
  can open a saved sibling through Project Scenes. The approved
  [scene list](../../crates/rot-editor/src/scene_editor/component_scene_list.rs)
  reports both names. An app reads and edits the active document.

**Do, in order.**

1. In a disposable Basic 3D project, make the first room playable with
   Walk Controller. Save Player as a linked prefab. Have the creator
   save and open a second room in the same editor, then connect or approve
   again as prompted. Place the existing player prefab with a usable
   spawn and camera. Save both rooms.
2. With both rooms linked, stage one reviewed change to the attached Lua
   source. Simulate a developer saving a newer valid file before Apply.
   Verify the conflict preserves that file, then read the latest source,
   review and Apply a fresh proposal. Reopen both rooms and compare the
   prefab and accepted script asset IDs and committed movement under the
   same named inputs. Keep the source and both saved scenes reusable.
3. Start a fresh real docked or external client with only MCP access to
   Rot. Ask it to find the rooms and current Player without file names or
   IDs. Make a small manual camera adjustment first. Ask the client to
   tune from the new value and verify it is an ordinary room-local edit
   with native Undo. Count fresh approvals, repeated context, refused
   calls and time to playable feedback.
4. Verify the core player reuse and gameplay by hand with the app
   disconnected. Record the first recurring obstacle and whether it
   warrants a separate package. Distinguish app-scoped input and
   actual client turns from a human walkthrough.

**Done when.** The two saved rooms reopen with different Player instances
of the same prefab and accepted Lua asset. The newer source survives a
conflict and both rooms replay the later accepted behavior. A fresh app
identifies the rooms, active Player and latest room-local tuning. The
manual route remains usable with AI disconnected. The trial reports its
measured handoffs and names any remaining obstacle.

**Not now.** New scene or prefab commands, changing approvals, story or
art direction, or opening documents automatically.

**Sample.** A disposable two-room Basic 3D project with Walk Controller.
