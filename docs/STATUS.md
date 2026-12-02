# Status

Updated 2026-12-03. Plan reviewed against code on 2026-11-27.
[2026-11-27](archive/STATUS-2026-11-27.md),
[2026-11-25](archive/STATUS-2026-11-25.md),
[2026-11-17](archive/STATUS-2026-11-17.md).

## Where to work

- **Trunk:** `main`, on `origin`. Merge there.
- **Push policy (user, 2026-11-17):** push, review and merge autonomously.
- **Leftovers:** run `python3 scripts/tidy.py`.
  Keep worktrees under
  `~/Projects/Ruster-Audits` and `~/Projects/Ruster-Creations`.

## Now

Phase 5B. [Active packages](BACKLOG.md#next).

## What a creator can do today

Bake local HDR reflections from scene geometry. Edit prefabs in isolation and update every linked instance with one Undo step. Copy, cut and paste objects or hierarchies across scenes. Import OBJ, glTF/GLB with vertex paint and Unlit, PNG, JPEG, TGA, Radiance HDR, WAV, OGG, MP3 and FLAC. Edit PBR, emissive and Unlit materials, lights, HDRI, fog and post-processing.
Multi-edit Point and Spot Lights. Attach Lua 5.5.1 scripts with shared modules,
coroutines, events, a fixed clock and repeatable randomness. Add rigid bodies, joints,
capsule and mesh colliders, collision layers and a character controller.
Layer a gesture over locomotion. Export for Windows and Linux.
Scene identifies the active AI app. Undo History attributes edits.
`rot_tools` has [Lua](LUA-API.md) and component docs. Help → Documentation
opens the [guide](guide/README.md).
Inspector cards group components. Fields commit on Enter, Tab, blur or drag release. Component menus reset, copy, paste, move or remove.
Edit Canvas HUDs in Game. Canvas controls take mouse, keys and gamepad. Sculpt terrain, paint textures, stamp foliage. Link walkable banks across gaps. Author guard patrols and pursuit without Lua. Dock Timeline to scrub Game shots. Key poses, activation, sounds and cuts.
The Visual Script editor gives behaviour without Lua. Sprites animate from sheets with a sorting order. `Editor/*.lua` adds Tools commands. `host.net` hosts, joins and sends messages between games. Project Settings and MCP edit translations. Build shows its progress and where it went. Scenes in Build sets startup
and order. Lua can load scenes, set time scale and carry session globals.
Compose cues and export MIDI or WAV in [Music Composer](guide/music.md). Stream audio, mix buses and cook FLAC. Preview and script particles.
Wire animated surface colors in Material Graph or write WGSL. Performance AA preserves grading and effects.
Preview assets. Profile frames and Lua.
Frame Debugger shows passes and draws. Scene shows contacts and joints in Play. Snap to surfaces, pick component icons and orbit in Orthographic.
Mesh Renderers have LODs and occlusion by opaque cube walls.
Dock Scene, Game and Camera Preview. Split Game, show camera feeds on materials or follow targets around walls.
Set export name, version, icon, window and anti-aliasing. Games open into the authored canvas.
[Canopy Crossing](../examples/rot-platformer/README.md) has three courses, 30 coins and rebindable controls.

[Parity scorecard](PARITY-PLAN.md#2-where-we-are).

## Checked through 2026-12-01

- 50,000 objects ran at 90–99 fps, 15.1 ms editor work p95.
- 1,052 Rust and 28 Python checks. Split cameras passed in the Linux editor,
  relocated builds and hosted Windows. Vulkan passed 21 probes.
- Linux and hosted Windows passed multi-app MCP and relocated saves.
  Linux edits: 14.3 ms p95. The saved Level 1 check passed at tick 268.
- Linux Game and relocated builds rendered JPEG, TGA, HDR and 8K PNG.
- Physics keyboard, Undo and MCP passed. Relocated Canopy collected all 30 coins.
  Physics timings stayed within 1% of baseline.

## Checked on 2026-12-02 and 03

- [Runner Wave](../examples/content/runner-wave/README.md) matched raw glTF at six ticks in Play and a relocated build. Gestures added 0.092 ms p95 across 64 rigs.
- Shutter Puzzle matched in Play and Build at four ticks after an MCP edit. Native Undo/Redo and reopen passed.

- Linux editor and MCP painted foliage with shared Undo. The saved grove ran in Play and a relocated build. A 50,000-shrub stand used one draw. Vulkan passed 23 probes.

## Checked on 2026-11-29

- Codex authored two scenes. Nested globals survived loads in Play and a relocated build. Stop restored unsaved edits.
- Native player recordings confirmed stereo direction, distance, pitch, volume,
  pause, stop, the 64-voice limit and silent stepping. Inspector Preview produced stereo PCM.
- A virtual gamepad navigated a grid, skipped a disabled button and activated once.
  Paused menu input kept the simulation tick fixed. The rebound Jump worked after loading the level.
- Virtual controllers exercised all 14 buttons and six axes in the Linux player.
  Native checks covered startup in both apps, hot-plug, capture and reset,
  plus editor hot reload and scene handoff.
- Release benchmarks, five runs on the same performance core with shipping
  limits: 10,000 logic scripts 1.581 ms p50 and transform writes 1.793 ms
  p50. The full 1,000-rigid-body step took 0.65 ms p50.
  With 33 cameras among 5,000 objects, selection took 5.23 µs. A cached draw
  frame took 0.156 µs, up from 0.138 µs.
- The 100,000-triangle Mesh Collider with 1,000 boxes took 2.46–2.58 ms p50 and 3.70–3.85 ms p95 over five pinned runs.
- Codex built a three-cottage village. Shared Undo worked. Save and Build kept 19 render objects and three roofs.
- Isolated Linux desktop: Focus Game Controls captured input, Escape released it, Exit handled Cancel/Discard, and Help opened the guide in private Firefox.
- Native UI audit: 46 states, three widths including 960×1080, eight Script types and four reference pickers.

## Not verified

- Physical Windows Vulkan, keyboard startup, controller and stereo audio.
- Canopy look feel and pointer-to-display gizmo latency.

## Installed on this machine

Check the release with `sha256sum ~/.local/bin/rot-{editor,mcp,player}`. Roll back with `python3 scripts/install_local.py --rollback`.
