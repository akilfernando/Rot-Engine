# Status

Updated 2026-11-30. The plan was reviewed against the code on 2026-11-27.
Earlier pages: [2026-11-27](archive/STATUS-2026-11-27.md),
[2026-11-25](archive/STATUS-2026-11-25.md),
[2026-11-17](archive/STATUS-2026-11-17.md).

## Where to work

- **Trunk:** `main`, on `origin`. Branch from it and merge back to it.
- **Push policy (user, 2026-11-17):** fully autonomous. Push, open pull
  requests, review, merge and keep branches tidy without asking.
- **Leftovers:** cleaned on 2026-11-27. Run `python3 scripts/tidy.py` at the
  end of a package and remove what is yours. Worktrees under
  `~/Projects/Ruster-Audits` and `~/Projects/Ruster-Creations` are kept on
  purpose.

## Now

The user completed the [six-task editor walkthrough](research/EDITOR-WORKFLOW-COMPARISON.md#human-walkthrough--2026-11-29). Canopy blends locomotion with timed footsteps and uses collision layers for pickups and camera probes.

## What a creator can do today

Create a project and scenes; build object hierarchies and prefabs; import
OBJ, glTF, PNG, WAV, OGG, MP3 and FLAC; edit PBR materials, lights, shadows, sky, fog and
post-processing; attach Lua scripts with shared modules, coroutines, events,
a fixed-step clock and repeatable random numbers; add rigid
bodies, joints, capsule and mesh colliders, collision layers and a project-wide
collision matrix, and a character controller;
play imported animation through a
state machine; test in Play with live editing; build a Linux game folder.
An approved AI app can do the scene editing through MCP and shares Undo.
Help → Documentation opens the nine-page [creator guide](guide/README.md).
Creators have a [Lua API reference](LUA-API.md). AI apps can discover it
and the component fields, defaults and ranges through `rot_tools`.
Inspector fields commit on Enter, Tab, focus loss or drag release. Component
menus support Reset, Copy, Paste Values, Move and Remove.
Canvas menus accept mouse, keys and gamepads. Scenes in Build sets startup and order. Lua loads and restarts levels, sets time scale and carries session globals.
Audio supports disk streaming and mixer buses. Particle Systems have an edit preview and Lua controls. The editor and AI share Undo and debugging.
In [Canopy Crossing](../examples/rot-platformer/README.md), move and orbit
with controller or keyboard and mouse. Jump with South or Space and rebind
with F4. Collect 30 coins across three courses. Lua exposes Inspector fields,
references, tag queries and prefab spawning.

See the [parity scorecard](PARITY-PLAN.md#2-where-we-are) for all 32 areas.

## Checked on 2026-11-30

- 901 Rust tests, 28 Python tests and 11 Vulkan probes passed. Physics
  keyboard, Undo, layer deletion and MCP checks passed. Relocated Canopy
  collected 30/30 coins. Physics release timings stayed within 1% of baseline.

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
  Wayland confirmed cursor lock and release in Play and both player window modes.
- In ten focused release runs loading 5,000 cube renderers, the worst main-thread
  frame used 10.70 ms CPU (16 ms budget). The longest interval between
  presents was 26.71 ms at 60 Hz.
- Canopy Crossing in release Play on the RTX 4060, 1007×623 editor window:
  five Stats readings gave 1.8–2.4 ms CPU per frame and 0.15–0.24 ms GPU.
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
- Codex built a three-cottage village. Shared Undo worked. Save and Build kept 19 render objects and three imported roofs.
- In an isolated Linux desktop, Focus Game Controls acquired input, Escape
  released it, and Exit handled Cancel and Discard with unsaved edits. Help
  opened the published nine-page guide in a private Firefox profile.
- The native UI audit covered 46 states at three widths, including 960×1080.
  All eight declared Script types and four reference pickers were exercised.
  AI Connection keeps Inspector and Assets controls accessible at 960 px.
  Assets identifies imported nodes, filenames and types.
  Skin and Scene Display support wheel and keyboard scrolling.

## Known problems

- An editor serves one AI adapter at a time.

## Not verified

- Windows audio playback, physical feel of the revised Canopy look controls,
  and measured pointer-to-display latency for gizmos.

## Installed on this machine

The **Rot Engine** desktop launcher runs the Linux release built from
`391993e2` on 2026-11-29. The three installed binaries match
the release binaries. Run `python3 scripts/install_local.py --rollback` to
restore the previous installation. The debug `rot-mcp` and `rot-editor`
under `target/debug/` were rebuilt on 2026-11-29.
