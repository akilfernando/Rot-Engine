# Status

Updated 2026-12-05. Plan reviewed against code on 2026-11-27.
[Checks through 2026-12-01](archive/STATUS-2026-12-03.md),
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
Layer a gesture over locomotion. Create an editable [Walk Controller](guide/walk-controller.md)
in the Linux editor or through MCP, then bind inputs and tune speed and framing.
Export for Windows and Linux.
On Linux, [Window → Agent](guide/ai.md#prompt-an-agent-inside-rot) runs
Codex or Claude Code with per-turn approval and selectable code.
Scene identifies the active AI app. Undo History attributes edits.
Approved apps can capture a stopped or paused Game frame while Scene stays
active. Open Game to include the composed Canvas and HUD.
Play started by an AI app keeps the current pane and dock layout.
On Linux, an approved app can create a plain Lua starter. Review and apply
its runtime Lua proposal in AI Connection.
Approved apps can list saved project scenes, their Open, Startup and Start
destination markers, and their position in Scenes in Build through `rot_tools`.
On Linux, an approved app can request a standalone build. The creator
reviews it in AI Connection and chooses the destination in the Build card.
`rot_tools` has [Lua](LUA-API.md) and component docs. Help → Documentation
opens the [guide](guide/README.md). Compare two skies and sun settings at fixed exposure in the
[Harbor Bell exercise](guide/harbor-bell-lighting.md), also available in `rot_tools`.
Inspector cards group components. Fields commit on Enter, Tab, blur or drag release. Component menus reset, copy, paste, move or remove.
Edit Canvas HUDs in Game. Canvas controls take mouse, keys and gamepad. Sculpt terrain, paint textures, stamp foliage, add water. Paint tilemaps from a Tile Palette. Link walkable banks across gaps. Author guard patrols and pursuit without Lua. Dock Timeline to scrub Game shots. Key poses, activation, sounds, cuts and Animator states in a dope sheet.
The Visual Script editor gives behaviour without Lua. Sprites animate from sheets with a sorting order. `Editor/*.lua` adds Tools commands with an arguments dialog, Inspector buttons, shortcuts and a docked Script Panels pane. Drag to sculpt or paint terrain. `host.net` hosts, joins and sends messages between games; Net Sync copies transforms and `host.net.spawn` creates a prefab in every game, with shared values such as a score. Games find hosts on the local network. Project Settings and MCP edit translations. Build shows its progress and where it went. `rot-editor --build` builds with no window. Scenes in Build sets startup
and order. Lua can load scenes, set time scale and carry session globals.
Play Checks show stale reasons.
Compose cues and export MIDI or WAV in [Music Composer](guide/music.md). Stream audio, mix buses and cook FLAC. Preview and script particles.
Wire animated surface colors and texture samples in Material Graph or write WGSL with its own textures. Performance AA preserves grading and effects.
Preview assets. Profile frames and Lua.
Frame Debugger shows passes and draws. Scene shows contacts and joints in Play. Snap to surfaces, pick component icons and orbit in Orthographic.
Mesh Renderers have LODs and occlusion by opaque cube walls.
Dock Scene, Game and Camera Preview. Split Game, show camera feeds on materials or follow targets around walls.
Set export name, version, icon, window and anti-aliasing. Games open into the authored canvas.
[Canopy Crossing](../examples/rot-platformer/README.md) has three courses, 30 coins and rebindable controls.

[Parity scorecard](PARITY-PLAN.md#2-where-we-are).

## Checked on 2026-12-02 and 03

- [Runner Wave](../examples/content/runner-wave/README.md) matched raw glTF at six ticks in Play and a relocated build. Gestures added 0.092 ms p95 across 64 rigs.
- Shutter Puzzle matched in Play and Build at four ticks after an MCP edit. Native Undo/Redo and reopen passed.

- Linux editor and MCP painted foliage with shared Undo. The saved grove ran in Play and a relocated build. A 50,000-shrub stand used one draw. Vulkan passed 23 probes.

## Not verified

- Network discovery beyond loopback (no broadcast was sent, no second machine). Synced Dynamic bodies: in-process and two-player tests only.
- Synced spawns in two windows or a built game; tile strokes, the dope sheet and editor script dialogs by hand (tests and injected events only).
- Water depth colour and shore fade: GPU probes and a hidden-window Game view only; no trunk before image, no built game.
- More by area in [follow-ups.csv](follow-ups.csv).
- Crash recovery after a real crash; the Recovery window's new controls on screen.
- Physical Windows Vulkan, keyboard startup, controller and stereo audio.
- Canopy look feel and pointer-to-display gizmo latency.

## Installed on this machine

Check the release with `sha256sum ~/.local/bin/rot-{editor,mcp,player}`. Roll back with `python3 scripts/install_local.py --rollback`.
