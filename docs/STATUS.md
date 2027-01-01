# Status

Updated 2027-01-01. [Linux first; proof before new features](decisions/2027-01-01-linux-first.md).
[Checks through 2026-12-03](archive/STATUS-2026-12-03.md); [older](archive/).

## Where to work

- **Trunk:** `main`, on `origin`. Merge there.
- **Push policy (user, 2026-11-17):** push, review and merge autonomously.
- **Leftovers:** run `python3 scripts/tidy.py`.
  Keep worktrees under
  `~/Projects/Ruster-Audits` and `~/Projects/Ruster-Creations`.

## Now

Phase 5B. [Active packages](BACKLOG.md#next). [Private kits](guide/getting-started.md) run without Rust.

## What a creator can do today

Bake reflections and per-texel static light. Edit prefabs in isolation and make variants. Copy and paste hierarchies across scenes; see spawns in Play. On Linux and Windows, drop or import OBJ, FBX, glTF/GLB, PNG, JPEG, TGA, HDR, WAV, OGG, MP3 and FLAC. Create, preview and edit PBR, emissive and Unlit materials and instances, lights, HDRI, fog and post-processing with motion blur, volumes by area and a camera's own look.
Use Lua 5.5 modules, coroutines, events, script calls, late updates and seeded randomness; debug with breakpoints and watches. Add rigid bodies, joints, capsule and mesh colliders, collision layers, a character controller, geared vehicles and Force Volumes.
Layer gestures over movement; aim heads and plant feet. Create a [Walk Controller](guide/walk-controller.md) on Linux, Windows or via MCP.
Find asset uses; move files safely. Build for Windows and Linux.
[Agent](guide/ai.md#prompt-an-agent-inside-rot) runs Codex on Linux and Windows, plus Claude Code on Linux. Edit game briefs, track goals, choose models, save scene chats, share Undo and Game captures, attach selections, faults, imports, materials, prefabs and clips, and use Prefab Mode.
Approved apps start Play, read Profiler frames and capture Game and Canvas menus.
Both create Lua and Visual Script starters. Agent offers session access. Approved apps apply validated Lua edits by default. Review is optional.
Apps list scenes, build order, asset, prefab and material IDs and request New Project.
Use Help → Authoring Guides or `rot_tools` for movement, framing and
[lighting](guide/harbor-bell-lighting.md). On Windows, save scenes by hand.
Describe components, [Lua](LUA-API.md) headings or one component edit.
Help → Documentation searches the [guide](guide/README.md).
Lock the Inspector; edit several objects. Script properties take sliders, dropdowns, curves and groups. Component menus reset, copy, paste, move or remove.
Edit Canvas HUDs in Game; style words with tags and fit a Text to its words. Canvas controls take mouse, keys and gamepad. Sculpt and paint terrain, stamp swaying foliage, add water. Paint tilemaps with Rule Tiles. Agents cross linked gaps, walk under roofs and follow level changes. Author patrols, pursuit and Behavior Trees (list or graph) without Lua. Dock Timeline to scrub shots, record keys, shape curves and reuse sequences. Key poses, activation, clips, cuts and states in a dope sheet.
Visual Scripts have functions, Game Variables and component properties. Sprites play named clips. Animation Clips replay keyed motion on any object; humanoids share clips. `Editor/*.lua` adds Tools commands with an arguments dialog, Inspector buttons, shortcuts, Scene gizmos and a docked Script Panels pane. `host.net` hosts, joins, messages games or one object and loads a scene for all; Net Sync copies transforms and Animators and `host.net.spawn` creates a prefab in every game, with shared values. Games find local hosts. Test a slow Connection or run `rot-player --server`. Project Settings and MCP edit translations; Game previews a language. `rot-editor --build` needs no window. Scenes in Build sets startup
and order. Lua can load scenes behind a loading screen, keep chosen objects across them, set time scale and carry session globals. Save level objects.
Play Checks explain stale results, record Play input, replay one room load and verify Development Builds, with Stats and Profiler.
Compose cues and export MIDI or WAV in [Music Composer](guide/music.md). Stream audio, mix and duck buses, switch snapshots and cook FLAC. Script particles with noise, sub emitters. Draw lines and trails.
Wire colors, textures, noise and normals in Material Graph with node previews and shared functions, or write WGSL for surfaces and depth screen effects. Game and builds take TAA and object motion blur.
Preview assets. Profile GPU passes, systems and Lua; open build captures.
Frame Debugger shows passes and draws. Scene shows contacts and joints in Play. Snap to surfaces and vertices, pick icons and orbit in Orthographic. Play from the Scene view.
Mesh Renderers have generated LODs and occlusion by walls or meshes. Load World Parts by distance and assets by address; run particles on the GPU.
Commit in Version Control.
Dock Scene, Game and Camera Preview; maximize or pop out panes and save layouts. Split, mute or fix the size of Game, show camera feeds on materials, follow targets around walls or in 2D, switch cameras by area, hide layers.
Project actions take Hold, Tap, Double Tap and processors; scripts read four gamepads. Set export name, version, icon, window and anti-aliasing.
Open the [Canopy Crossing](../examples/rot-platformer/README.md) folder.

[Parity scorecard](PARITY-PLAN.md#2-where-we-are).

## Not verified

- Network discovery beyond loopback (no second machine). Synced Dynamic bodies: in-process and two-player tests only.
- Synced spawns in two windows, tile strokes, the dope sheet and editor script dialogs by hand.
- Water depth colour and shore fade on Windows.
- [More by area](follow-ups.csv).
- Native folder chooser.
- Switching windows mid-edit. Linux draft recovery passed.
- Physical Windows.
- Canopy look feel and pointer-to-display gizmo latency.

## Installed on this machine

Check the release with `sha256sum ~/.local/bin/rot-{editor,mcp,player}`. Roll back with `python3 scripts/install_local.py --rollback`.
