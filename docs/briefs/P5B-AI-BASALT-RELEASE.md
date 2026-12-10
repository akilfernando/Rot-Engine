# P5B-AI-BASALT-RELEASE — Shared player and build handoff

## Outcome

Continue the original Basalt Pass prototype into a second playable area
using a linked player. Hand the same project to an offline editor and
verify its relocated Linux build.

## Why

The Basalt Pass trial proved a first mechanic and a manual Inspector
retune. The scene, prefab, room-load and build trials used other projects.
Follow one authored game through the gap between those results. Keep the
Icelandic terrain direction and leave the creator's story choices open.

## Facts

- [Basalt Pass trial](../DIRECTION.md#ai-authoring-rollout) created Wayfarer
  (`object-2`), a third-person Camera, Distant Standing Stone, and
  `Assets/Walk.lua` with a tunable dodge. The retained final fixture under
  `target/tmp/ai-first-playable/offline/final-025/Basalt Pass` includes the
  0.25-unit value and a 13-frame Grounded Dodge check. Copy the fixture.
- The ordinary `scene_prefab` save and place calls link an object to an
  asset and place it by ID. A fresh native scene inherits project input
  actions. Use the author's New Scene or open request followed by fresh
  editor approval for the resulting document.
- [Scenes in Build](../guide/play-and-build.md#package-the-game-on-linux-or-windows)
  is a creator setting. A reviewed Lua trigger can call `host.load_scene`
  by exact saved filename. A crossing can be checked in the editor
  and replayed with `--headless --ticks N --input-frames FILE` from a
  Linux build. Packaged `--play-check` is for a single startup scene in
  a Development Build.
- The crossing trial disconnected at `rot_tools describe topic:lua_api`.
  The 140,034-byte Lua guide is serialized into both text and structured
  content. The combined response exceeded the adapter's 256 KiB frame
  limit and failed before it sent a reply.

## Do

1. Replay the retained Grounded Dodge in a private copy with the current
   editor and save its receipt. Refresh only the recorded identity if
   the current engine marks an otherwise identical case stale. Move
   Distant Standing Stone through the native Inspector and save.
2. Ask docked Codex in ordinary language to keep the manual landmark
   edit, reuse the player in a second small area and link the rooms
   through a playable crossing. Use only Rot MCP for the agent's edits.
   Use the usual creator confirmations, source review and Scenes in
   Build controls. Keep a linked player instance and a working follow
   camera in each scene. Record the scene and prefab IDs, accepted
   changes, permission steps and any step that needs the creator.
3. Page the Lua reference in `rot-mcp`, preserving its Markdown and the
   existing response limit. Expose the headings and continuation offsets
   so the agent can jump to the scene-loading section. Exercise the
   full reference and a subsequent request through the real stdio loop,
   then retry the crossing with a fresh docked approval.
4. Open both saved scenes with AI disabled. Check the stone, verify the
   shared prefab and its tuning, and exercise the same movement and
   crossing through native Play. Check that neutral input leaves the
   player in the first area. Request a Linux build from the agent and
   choose its output in Rot. Relocate the build and park the source
   project before replaying the same crossing and the second area's
   movement. Record any manual build or replay step.

## Done when

- A fresh approved app creates the next scene in the same disposable
  Basalt Pass. The original manual landmark edit survives and both
  saved scenes point at the same player prefab and working input map.
- The editor and relocated build both start in the first area, stay
  with neutral input and move into the second area on the same
  authored crossing. Verify the linked player receives movement in
  the second area. Inspect the native camera and standing-stone
  results with AI connections disabled.
- A client can fetch the Lua reference in full or jump to a heading.
  Reading it leaves the same adapter ready for the next command.
- Record exact editor and player verification, intervention counts
  and the first observed friction for the next package. Run the
  normal change gate for whatever source or documents changed.

## Not now

New editor systems, a new provider, physical Windows qualification
or invented narrative and combat scope.

Sample: a disposable Basalt Pass copy from the first-playable trial.
