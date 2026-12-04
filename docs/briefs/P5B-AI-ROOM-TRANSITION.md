# P5B-AI-ROOM-TRANSITION — Walk from one saved room into the next

**Outcome.** A creator and docked agent turn two saved rooms into a
connected route. The creator reviews the transition, crosses it in Play
and verifies it after moving the exported game.

**Why.** The Two Rooms trial proved that the same player works in either
scene. A creator growing a game also needs to get from one scene to the
next through the game itself.

**Facts checked at `d63fd423`.**

- Two Rooms has a saved starting room and an Atrium with a shared Player
  prefab. A Character Controller can enter a static Box Sensor and fire
  the sensor's Lua `on_trigger_enter` callback.
- `host.load_scene` resolves names in Scenes in Build. The creator can
  save that list in Project Settings. MCP lists saved scenes, edits
  components and proposes diffs for attached runtime Lua.
- Runtime inspection identifies the loaded scene. The built player's
  headless input replay also reports it. A saved Play Check does not
  resolve scene requests against the project's build list.

**Do, in order.**

1. Copy the saved Two Rooms project to a disposable location. Set its two
   scenes in Build and prepare a blank Lua asset through the native
   editor. Preserve the destination, shared assets and existing checks.
2. Ask real docked Codex to author a marked crossing into Atrium with the
   existing player. Have it use the blank asset and leave the source diff
   for the creator. Inspect the scene edit and review and apply the
   transition through Rot. Record any setup the creator had to do, time,
   approvals and any repeated instructions.
3. Verify in native Play with scoped input that the player starts in the
   first room, neutral input does not switch rooms, entering the crossing
   loads Atrium, and Stop restores the editing scene. Save and reopen the
   first room and verify the route with AI connections disabled.
4. Build both saved scenes. Move the output and replay controls for
   standing still and crossing. Compare reported runtime scene identity.
   Preserve the review, editor and player receipts.

**Done when.** A real app authored the trigger and the creator reviewed
the transition. The route behaves the same in the editor with AI disabled
and the relocated build. The destination, existing checks and shared
Player are preserved.

**Not now.** New review authority, general script creation, cross-scene
Play Checks or another project template.

**Sample.** A disposable copy of Two Rooms with a marked path to Atrium.
