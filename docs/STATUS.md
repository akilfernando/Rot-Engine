# Status

Updated 2026-12-10. Plan reviewed against code on 2026-11-27.
[Checks through 2026-12-03](archive/STATUS-2026-12-03.md),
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

Bake local HDR reflections from scene geometry. Edit prefabs in isolation, make variants and update every instance in one Undo step. Copy, cut and paste objects or hierarchies across scenes. Import OBJ, glTF/GLB with vertex paint and Unlit, PNG, JPEG, TGA, Radiance HDR, WAV, OGG, MP3 and FLAC. Edit PBR, emissive and Unlit materials with a preview, lights, HDRI, fog and post-processing, with volumes by area and a camera's own look.
Attach Lua 5.5.1 scripts with shared modules,
coroutines, events, a fixed clock and repeatable randomness. Add rigid bodies, joints,
capsule and mesh colliders, collision layers and a character controller.
Layer a gesture over locomotion. Create an editable [Walk Controller](guide/walk-controller.md)
in the Linux editor or through MCP, then bind inputs and tune speed and framing.
Export for Windows and Linux.
On Linux, [Window → Agent](guide/ai.md#prompt-an-agent-inside-rot) runs
Codex or Claude Code in scenes and prefabs, with per-turn approval and saved scene conversations.
Scene identifies the active AI app. Undo History attributes edits.
Approved apps can start Play in place, read bus reverb targets and capture
stopped or paused Game and Canvas-only menus. Docked replies show the frame.
On Linux, apps can create Lua starters and propose Lua or Visual Script
changes for review in AI Connection.
Approved apps list saved scenes and Build order and find assets by ID.
On Linux, apps can offer object or asset reveal, request New Project,
or check and request Build. Creators confirm projects and choose build folders.
Use Help → Authoring Guides or `rot_tools` for movement, framing and
[lighting](guide/harbor-bell-lighting.md). Search commands in `rot_tools`.
Describe components, [Lua](LUA-API.md) pages or one component edit.
Help → Documentation opens the [guide](guide/README.md).
Lock the Inspector to an object. Script properties take sliders, dropdowns, curves and groups. Component menus reset, copy, paste, move or remove.
Edit Canvas HUDs in Game. Canvas controls take mouse, keys and gamepad. Sculpt terrain, paint textures, stamp foliage that sways, add water. Paint tilemaps with Rule Tiles. Agents cross linked gaps and walk under roofs. Author guard patrols and pursuit without Lua. Dock Timeline to scrub Game shots and record keys. Key poses, activation, sounds, cuts and Animator states in a dope sheet.
The Visual Script editor gives behaviour without Lua, with functions, Game Variables and component properties. Sprites animate from sheets. Animation Clips replay keyed motion on any object. `Editor/*.lua` adds Tools commands with an arguments dialog, Inspector buttons, shortcuts, Scene gizmos and a docked Script Panels pane. `host.net` hosts, joins, messages games or one object and loads a scene for all; Net Sync copies transforms and Animators and `host.net.spawn` creates a prefab in every game, with shared values. Games find local hosts. Project Settings and MCP edit translations; Game previews a language. `rot-editor --build` needs no window. Scenes in Build sets startup
and order. Lua can load scenes behind a loading screen, keep chosen objects across them, set time scale and carry session globals.
Play Checks explain stale results, record Play input, replay one room load and verify Development Builds. A Development Build has Stats and a Profiler panel.
Compose cues and export MIDI or WAV in [Music Composer](guide/music.md). Stream audio, mix buses in a mixer pane and cook FLAC. Script particles with noise and sub emitters. Draw lines and trails.
Wire animated colors and texture samples in Material Graph with node previews or write WGSL with its own textures and vertex movement. Performance AA preserves grading and effects.
Preview assets. Profile frames and Lua.
Frame Debugger shows passes and draws. Scene shows contacts and joints in Play. Snap to surfaces and vertices, pick component icons and orbit in Orthographic. Play from the Scene view.
Mesh Renderers have LODs, generated for models, and occlusion by opaque cube walls.
Dock Scene, Game and Camera Preview; maximize any pane and save layouts. Split, mute or fix the size of Game, show camera feeds on materials or follow targets around walls.
Actions take Hold, Tap, Double Tap, Invert, Scale and a Dead Zone; scripts read four gamepads. Set export name, version, icon, window and anti-aliasing.
[Canopy Crossing](../examples/rot-platformer/README.md) has three courses, 30 coins and rebindable controls.

[Parity scorecard](PARITY-PLAN.md#2-where-we-are).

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
