# Status

Updated 2026-12-13.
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

Phase 5B. [Active packages](BACKLOG.md#next). [Private Linux and Windows kits](guide/getting-started.md) run without Rust.

## What a creator can do today

Bake local reflections. Edit prefabs in isolation, make variants and update all instances with one Undo. Cut, copy and paste hierarchies across scenes. On Linux and Windows, drop or import OBJ, glTF/GLB with vertex paint and Unlit, PNG, JPEG, TGA, Radiance HDR, WAV, OGG, MP3 and FLAC. Create, preview and edit PBR, emissive and Unlit materials and instances, lights, HDRI, fog and post-processing with motion blur, volumes by area and a camera's own look.
Use Lua 5.5.1 modules, coroutines, events, fixed steps and seeded randomness. Add rigid bodies, joints, capsule and mesh colliders, collision layers and a character controller.
Layer gestures over movement. Create a [Walk Controller](guide/walk-controller.md) on Linux, Windows or via MCP. Tune input, speed and framing.
[Find where an asset is used](guide/assets.md#find-where-an-asset-is-used) in the open scene and across the project. Build for Windows and Linux.
[Window → Agent](guide/ai.md#prompt-an-agent-inside-rot) runs Codex on
Linux and Windows with selection, model choice, Game captures, shared Undo, scene chats and Console faults.
Both attach imports, materials, prefabs and clips, save chats and use Prefab Mode. Linux adds Claude Code.
Approved apps start Play, read Profiler frames and reverb, and capture
stopped or paused Game and Canvas menus.
Both create Lua and Visual Script starters. Review source, check refreshes, builds, new scenes and saved-scene opens in Agent or AI Connection.
Apps list saved scenes and Build order and read asset, prefab or material IDs.
Review object and asset offers in Agent or AI Connection. Apps can request New Project.
Use Help → Authoring Guides or `rot_tools` for movement, framing and
[lighting](guide/harbor-bell-lighting.md). Search commands in `rot_tools`.
Describe components, [Lua](LUA-API.md) headings or one component edit.
Help → Documentation opens the [guide](guide/README.md).
Lock the Inspector to an object. Script properties take sliders, dropdowns, curves and groups. Component menus reset, copy, paste, move or remove.
Edit Canvas HUDs in Game. Canvas controls take mouse, keys and gamepad. Sculpt and paint terrain, stamp swaying foliage, add water. Paint tilemaps with Rule Tiles. Agents cross linked gaps and walk under roofs. Author patrols, pursuit and Behavior Trees without Lua. Dock Timeline to scrub shots, record keys and reuse sequences. Key poses, activation, sounds, cuts and Animator states in a dope sheet.
Visual Scripts have functions, Game Variables and component properties. Tab reveals fields and Save stays visible. Sprites animate from sheets. Animation Clips replay keyed motion on any object. `Editor/*.lua` adds Tools commands with an arguments dialog, Inspector buttons, shortcuts, Scene gizmos and a docked Script Panels pane. `host.net` hosts, joins, messages games or one object and loads a scene for all; Net Sync copies transforms and Animators and `host.net.spawn` creates a prefab in every game, with shared values. Games find local hosts. Project Settings and MCP edit translations; Game previews a language. `rot-editor --build` needs no window. Scenes in Build sets startup
and order. Lua can load scenes behind a loading screen, keep chosen objects across them, set time scale and carry session globals.
Play Checks explain stale results, record Play input, replay one room load and verify Development Builds. Development Builds show Stats and Profiler.
Compose cues and export MIDI or WAV in [Music Composer](guide/music.md). Stream audio, mix buses and cook FLAC. Script particles with noise, sub emitters. Draw lines and trails.
Wire animated colors and textures in Material Graph with node previews, or write WGSL with textures and vertex movement. Performance AA preserves grading and effects.
Preview assets. Profile frames and Lua.
Frame Debugger shows passes and draws. Scene shows contacts and joints in Play. Snap to surfaces and vertices, pick component icons and orbit in Orthographic. Play from the Scene view.
Mesh Renderers have LODs, generated for models, and occlusion by cube walls.
Dock Scene, Game and Camera Preview; maximize any pane and save layouts. Split, mute or fix the size of Game, show camera feeds on materials, follow targets around walls.
Project actions take Hold, Tap, Double Tap, Invert, Scale and a Dead Zone; scripts read four gamepads. Set export name, version, icon, window and anti-aliasing.
[Canopy Crossing](../examples/rot-platformer/README.md) has three courses, 30 coins and rebindable controls.

[Parity scorecard](PARITY-PLAN.md#2-where-we-are).

## Not verified

- Network discovery beyond loopback (no broadcast was sent, no second machine). Synced Dynamic bodies: in-process and two-player tests only.
- Synced spawns in two windows or a built game; tile strokes, the dope sheet and editor script dialogs by hand (tests and injected events only).
- Water depth colour and shore fade: GPU probes and a hidden-window Game view only; no trunk before image, no built game.
- More by area in [follow-ups.csv](follow-ups.csv).
- Recovery of unfinished typing. Scene and prefab edits survived forced exit on Linux.
- Physical Windows Vulkan, keyboard startup, controller and stereo audio.
- Canopy look feel and pointer-to-display gizmo latency.

## Installed on this machine

Check the release with `sha256sum ~/.local/bin/rot-{editor,mcp,player}`. Roll back with `python3 scripts/install_local.py --rollback`.
