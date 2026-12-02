# Status

Updated 2026-12-02. Plan reviewed against code on 2026-11-27.
[2026-11-27](archive/STATUS-2026-11-27.md),
[2026-11-25](archive/STATUS-2026-11-25.md),
[2026-11-17](archive/STATUS-2026-11-17.md).

## Where to work

- **Trunk:** `main`, on `origin`. Branch from it and merge back to it.
- **Push policy (user, 2026-11-17):** fully autonomous. Push, open pull
  requests, review, merge and keep branches tidy without asking.
- **Leftovers:** use `python3 scripts/tidy.py` and remove your leftovers.
  Keep worktrees under
  `~/Projects/Ruster-Audits` and `~/Projects/Ruster-Creations`.

## Now

Phase 5B runs breadth first: helpers implement briefed packages and a coordinator merges them. Windows checks wait.

## What a creator can do today

Create HDR scenes and prefabs. Copy, cut and paste objects or hierarchies across scenes. Import OBJ, glTF/GLB with vertex paint and Unlit, PNG, JPEG, TGA, Radiance HDR, WAV, OGG, MP3 and FLAC. Edit PBR, emissive and Unlit materials, lights, HDRI, fog and post-processing.
Multi-edit Point and Spot Lights. Attach Lua 5.5.1 scripts with shared modules,
coroutines, events, a fixed clock and repeatable randomness. Add rigid bodies, joints,
capsule and mesh colliders, collision layers and a character controller.
Play imported animations. Export Windows and Linux builds.
Undo History attributes edits. AI Connection lists apps.
`rot_tools` has [Lua](LUA-API.md) and component docs. Help → Documentation
opens the [creator guide](guide/README.md).
Inspector fields commit on Enter, Tab, blur or drag release. Component
menus support Reset, Copy, Paste Values, Move and Remove.
Canvas menus and sliders take mouse, keys and gamepad. Nav Agents; terrain sculpted and painted with texture layers. Timelines move objects, switch them on, play sounds and cut cameras.
The Visual Script editor gives behaviour without Lua. Sprites animate from sheets with a sorting order. `Editor/*.lua` adds Tools commands. `host.net` hosts, joins and sends messages between games. `strings.csv` holds translations. Build shows its progress and where it went. Scenes in Build sets startup
and order. Lua can load scenes, set time scale and carry session globals.
Stream audio, mix buses and cook FLAC. Preview and script particles.
Author and ship WGSL screen color via Scene Display or MCP.
Preview models and materials in Assets. Profiler times frames and Lua.
Frame Debugger shows passes and draws. Scene shows contacts and joints in Play. Snap to surfaces and pick component icons in Scene.
Mesh Renderers have LODs and occlusion by opaque cube walls.
Dock Scene, Game and Camera Preview. Split Game or show camera feeds on materials.
Set export name, version, icon, window and anti-aliasing. Games open into the authored canvas.
In [Canopy Crossing](../examples/rot-platformer/README.md), jump with South
or Space, rebind with F4 and collect 30 coins over three courses.

See the [parity scorecard](PARITY-PLAN.md#2-where-we-are) for all 32 areas.

## Checked through 2026-12-01

- The 50,000-object scene ran at 90–99 fps with 15.1 ms editor work p95.
- 1,052 Rust and 28 Python checks. Split cameras passed in the Linux editor,
  relocated builds and hosted Windows. Vulkan passed 21 probes.
- Linux and hosted Windows passed multi-app MCP and relocated saves.
  Linux edits: 14.3 ms p95. The saved Level 1 check passed at tick 268.
- Linux Game and relocated builds rendered JPEG, TGA, HDR and 8K PNG.
- Physics keyboard, Undo and MCP passed. Relocated Canopy collected all 30 coins.
  Physics timings stayed within 1% of baseline.

## Checked on 2026-12-02

- Twelve packages (P5B-57 to 68) merged, each gated on the merged tree. Vulkan passed 23 probes. Helpers' editor checks used injected events on a hidden workspace; none was a human walkthrough.

## Checked on 2026-11-29

- A real Codex client authored a two-scene game. It loaded and reloaded the second
  scene with its nested globals intact in both editor Play and a relocated build.
  Stop returned to the original editing scene with an unsaved change intact.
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
  The docked editor panels measured 0.49 to 1.35 ms at 5,000 objects.
  Scrubbing a field across that selection took 1.46–1.49 ms p95.
- The 100,000-triangle Mesh Collider with 1,000 boxes took 2.46–2.58 ms
  p50 and 3.70–3.85 ms p95 per full step at steady state over five pinned
  runs. The settling period reached 4.20 ms p95.
- Codex built a three-cottage village. Shared Undo worked. Save and Build kept 19 render objects and three roofs.
- In an isolated Linux desktop, Focus Game Controls acquired input, Escape
  released it, and Exit handled Cancel and Discard with unsaved edits. Help
  opened the published guide in a private Firefox profile.
- The native UI audit covered 46 states at three widths, including 960×1080.
  All eight declared Script types and four reference pickers were exercised.
  AI Connection keeps Inspector and Assets controls accessible at 960 px.

## Not verified

- Physical Windows Vulkan, keyboard startup, controller and stereo audio.
- Canopy look feel and pointer-to-display gizmo latency.

## Installed on this machine

The launcher runs editor `2a6f40ba` with the Phase 4 MCP
adapter and player (`570fa99d`). Run `python3 scripts/install_local.py
--rollback` to restore the previous installation.
