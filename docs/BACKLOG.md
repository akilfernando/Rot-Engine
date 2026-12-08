# Backlog

Packages follow the [parity plan](PARITY-PLAN.md) and [playbook](PLAYBOOK.md).
Take the first ready package in your lane. Default to Repair, then UX.
Start only with a [ready brief](PLAYBOOK.md#10-briefs). S is half a session; M is one.
Use `open`, `open — from step N`, `in progress — who, date`, `review — commit` or
`deferred — dependency`. Record evidence in the commit. On completion, remove
the row and brief, and add the ID under Done.

## Needs the user

- **External leftovers.** Two MCP entries in `~/.codex/config.toml` and the
  projects in `~/Projects/Ruster-Creations` still use pre-rename names.

## Inbox

Anyone may add a line that needs ordering or action. The user or planner orders them. Leftovers and unverified notes from a finished package go in [follow-ups.csv](follow-ups.csv), one row each.

- P5A-04 still needs Windows hardware Vulkan, Windows.Gaming.Input controller and stereo device or loopback evidence. Hosted Windows verified native release startup, relocated gameplay and saves, and software Vulkan. [Hosted native release verification](https://github.com/akilfernando/Ruster/actions/runs/46451674906)
- Next planning pass, per the user's request to cover “the first playable prototype through release, both with and without AI.” Follow one Basic 3D project to a player handoff and a separate Canopy update in both workflows. Use observed obstacles to choose among ready gaps. [Creator trials](DIRECTION.md#what-to-try-with-creators) Claude ran both as an agent dry run on 2026-12-04 (injected events and MCP; not a creator trial); its obstacles are the `dry run 2026-12-04` rows in [follow-ups](follow-ups.csv).
- The user wants agents to “interface with all aspects of it easily via MCP and iterate rapidly.” Use the [first-draft exercise](DIRECTION.md#from-a-creative-brief-to-a-playable-foundation) to order the remaining connection, Lua, level, profiling and build gaps alongside the breadth queue.
- The user wants a “comprehensive collection of all best-practices and presets” with room for distinct games. The [Sol handoff](GUIDANCE-ROLLOUT.md) links the investigation to the [rollout lane](#authoring-guidance-rollout).
- Shipping candidate: package saved component Play Checks per scene in native development builds, verify identity from the cooked content and reproduce Rot Yard's gate failure after moving the build. [Verification example](DIRECTION.md#verification-example)
- Motion Lab: the notice check passes since the gilrs and rapier3d-f64 texts were fetched (2026-12-03), but no binary archive has been built since. In the exported kit (R-EXPORT) 14 tests fail at run time because they read example projects that are not exported; the kit run was by hand, on a warm registry cache.
- Music Composer follow-up requested by the user: import external MIDI and turn a hummed or played melody into editable notes, with pitch and rhythm correction.
- AI app handoff: a catalog-only MCP adapter holds no socket. After reading
  a scene, an idle adapter kept its socket for 35 s. A second client could
  read only after explicit disconnect. Improve the occupied-editor message.
- `Component::Skin` stores inverse bind matrices in the scene file for every
  instance. Reference the model's skin so reimport updates them.
- Memory (R-MEM, cold peak RSS, MiB): hub 302, Basic 3D editor 320 and empty player 164 are over their budgets; warm figures are under. Inspection build; one warm game trial read 311 against a 271 median.
- About 320 `cfg(unix)` and `cfg(target_os = "linux")` gates remain in
  `rot-editor`, 102 of them in `component_workspace.rs`. Passing
  `cargo check` on Windows does not mean a feature exists there.
- Legacy code still compiled: the v1 to v22 `Scene`, `update()` scripts with
  numbered host APIs, legacy MCP operations. Plan its removal once the
  examples use only module scripts.
- Eleven source files are over 4,000 lines. Split one by moving code only when
  a package is about to change it heavily.
- Cross-scene Paste still needs safe transfer for material and asset dependencies, scripts and other scene-local data.
- The legacy Game HUD caps label text at 32 KiB and panel metadata at 16 KiB.
  Canvas stores its text on individual objects.
- The Game Stats panel covers Canopy’s top-left hearts and coin counter. Keep diagnostics clear of authored HUD content in P5A-15.

## Now

Keep shared workspace, Inspector and string edits small across lanes.

Repair, UX and [Phase 4](../examples/rot-platformer/README.md) are complete. The user finished the Nov 29 walkthrough.

## Next

### Phase 5A — Ship and scale

P4-EXIT is complete. Use the first open package with completed dependencies in each reviewer-proposed lane.

| Package | Outcome | Lane | Status |
| --- | --- | --- | --- |
| [P5A-04](briefs/P5A-04.md) | Build and run Canopy on Windows | Ship | deferred — physical Windows validation |
| [P5A-EXIT](briefs/P5A-EXIT.md) | Ship the platformer on Windows and Linux | Ship | deferred — P5A-04 |
| [P5B-168](briefs/P5B-168.md) | Editor: maximize a pane, saved layouts | UX | in progress — Opus helper, 2026-12-09 |
| [P5B-169](briefs/P5B-169.md) | Navigation: a moving Navigation Obstacle | Play | in progress — Opus helper, 2026-12-09 |
| [P5B-170](briefs/P5B-170.md) | Visual Script: shared Game Variables | Play | in progress — Opus helper, 2026-12-09 |
| [P5B-171](briefs/P5B-171.md) | Profiler in a Development Build | Tools | open |
| [P5B-172](briefs/P5B-172.md) | Animation Clip and Animation Player | Motion | open |

### Phase 5B — Production tools

All former Codex lanes are open to Claude.

| Package | Outcome | Status |
| --- | --- | --- |

### AI authoring

Sol leads this lane through the [AI authoring rollout](DIRECTION.md#ai-authoring-rollout).

| Package | Outcome | Status |
| --- | --- | --- |

### Authoring guidance rollout

Phase 5B. The creator assigned rollout leadership to a separate Sol session.
Use the [handoff](GUIDANCE-ROLLOUT.md) for dependencies and later work.

The first two trials and the shared guide index are complete. Review their
results in the [handoff](GUIDANCE-ROLLOUT.md#decisions-after-the-first-two-packages).

- **Phase 6 — High end and reach.**

## Done

- **Phase 5B.** Lighting and look: P5B-01, 08 to 12. Screen colour shader: 02, 03. Materials: 04 to 07. Material shaders (base colour, emission, roughness, metallic, normal, Play time, background compile, Animate Materials, texture reads): 29 to 32, 34, 35, 45, 55. Game UI (Slider, Layout Group with grid and scroll, Input Field, Toggle): 13, 14, 21, 36 to 40, 46 to 48. Navigation: 15, 25. Terrain: 16, 17. Timeline (tracks, scrub, events, delete): 19, 24, 26, 27. Joint motors: 20. Audio bus effects: 22, 23. Hierarchy keys from a focused row: 28, 33. A list of text as a script property: 41. Particle collision, drag and force: 42, 43, 50, 51. Bus echo and high-pass: 44, 49. Localization runtime and table authoring: 52, 64, 73. Sprites: 53. Asset packages: 54. Walkable ground overlay: 56. Terrain sculpting: 57. Gray PNG as Base Color: 58. Build card with progress, path and Open Build Folder: 59. Visual Script files: 60. Joint direction follows the owner: 61. Networking, host.net: 63. Sprite sheets, animation, sorting order: 65. Visual Script editor: 62. Tagged-object loops and shared source editing: P5B-VSCRIPT-TAGS. Timeline activation, audio, camera cuts: 67. Terrain texture layers: 66. Instanced foliage: 74. Foliage Draw Distance, quality density and wind: 155. Prefab Mode: 75. AI Controller: 76. Editor scripts: 68. Walkable ground while editing: 69. 2D physics workflow: 71. Shader maps and parameters: 70. Net Sync: 72. Canvas editing: P5B-CANVAS. Timeline dope sheet: 78. Timeline animations: 77. Water: 80. Tilemap: 79. Editor script arguments: 81. Synced spawns: 82. Terrain drag sculpting: 83. Script Panels: 85. Scene view script gizmos: 160. Shared net values: 84. Script shortcuts: 86. Command-line build: 89. Shader textures: 87. Local game discovery: 90. Water depth and shore: 88. Synced Dynamic bodies: 91. Material Graph texture nodes, outputs and maths nodes: 92, 95, 99. Terrain layer tiling: 93. Water buoyancy and foam: 97, 100. Development builds and size report: 94. Game UI drag scrolling: 101. Follow camera player look: 102. Blank terrain and sculpt Undo: 103. Nested prefabs: 104. Decals: 105. Root motion: 106. Additive scenes: 108. A Canvas and a Timeline in an added scene: 157. Material instances: 110. Materials from scripts and an editor preview: 156. Fixed Game resolution, Mute Audio: 158. Timeline Record, event values: 161. Shader vertex movement: 159. Generated LODs: 162. Line, Trail Renderers: 163. Script property sliders and dropdowns: 167. Rule Tiles: 166. Post Process Volume: 165. Input interactions, processors: 164. Lens effects: 107. Two-bone IK: 109. Git status: 112. Run all Play Checks: 114. Ragdolls: 111. Flaw sweep: 116. Light probes: 113. FBX static models: 117. Vehicles: 115. First mechanic through MCP: MCP-BEHAVIOR. Follow-camera framings: CAMERA-PRESETS. Journey repairs (prefab refresh on scene open, New Scene keeps actions, build names left-out scenes): 118. Six refusals that now say what they need: 120. FBX skinned meshes and animation clips: 119, 123. Fault and claim sweeps (built games, editor features on screen, AI guesses, builds, Game UI and input, command line, creator faults, untested claims): 121, 122, 124 to 129. Third queue, a first step in each of shaders, documentation, 2D, input, rendering at scale, extensibility, timeline, particles, post-processing, localization and cameras, and wording the same in every style: 130 to 141. Fourth queue, a first step in each of assets and import, profiling, visual scripting, prefabs, navigation, animation, build and platforms, and lighting and shadows: 142 to 149. Lua vec3 and euler maths, lists of numbers and references, completion files: 150. Sound variations, fades and crossfades, Audio Reverb Zone: 151. Sliced Images, a Dropdown, moving and fading UI from a script, a Font per Text: 152. Scene view drop on a surface, icons by kind, Isolate Selection, Move to View: 153. Network ping, idle timeout, Stats row and staying connected while paused: 96, 98. A scene for every game, synced Animators, messages to one object: 154. Harbor Bell lighting guide for editor and MCP: P5B-GUIDANCE-LOOK. Basic 3D Walk Controller guide and starter: P5B-GUIDANCE-WALK. Linux in-editor Agent pilot: P5B-AGENT-PANEL. Game capture with Scene active: P5B-AI-GAME-CAPTURE. Pane ownership during AI Play: P5B-AI-PLAY-FOCUS. Reviewed runtime Lua edits: P5B-AI-LUA-REVIEW. Saved scene discovery for approved apps: P5B-AI-SCENE-LIST. Two-room player reuse and handoff trial: P5B-AI-SHARED-PLAYER. Rot Yard diagnosis and repaired replay: P5B-AI-PLAY-CHECK. Creator-controlled Build requests and relocated standalone replay: P5B-AI-BUILD-REQUEST. Basalt Pass traversal and offline Inspector handoff: P5B-AI-FIRST-PLAYABLE. Inline formatting in completed docked Agent replies: P5B-AGENT-REPLY. External Cart Course editing and reconnect: P5B-AI-EXTERNAL-HANDOFF. Creator-reviewed opening of a saved scene: P5B-AI-SCENE-OPEN. Creator-reviewed creation of a new scene: P5B-AI-SCENE-CREATE. Accurate completion feedback for AI proposals: P5B-AI-REQUEST-FEEDBACK. Basalt Pass Lua fault and reviewed recovery: P5B-AI-LUA-DIAGNOSTIC. Playable room transition and relocated replay: P5B-AI-ROOM-TRANSITION. Plain Lua starters from approved apps: P5B-AI-PLAIN-LUA. Saved build positions and reordered catalog proof: P5B-AI-BUILD-SCENES. Agent code blocks: P5B-AGENT-CODE-BLOCKS. Visible stale reasons and asset readiness for Play Checks: P5B-AI-CHECK-READINESS. Measured and improved external tool discovery: P5B-AI-TOOL-DISCOVERY. Reviewed shared Lua module edits: P5B-AI-SHARED-LUA. Read-only AI Build request readiness: P5B-AI-BUILD-READINESS. Docked follow-up after Stop: P5B-AGENT-INTERRUPTED-TURN. Exact registered asset lookup: P5B-AI-ASSET-LOOKUP. Saved Play Checks across one room load: P5B-AI-ROOM-PLAY-CHECK. Canvas and HUD in inactive Game captures: P5B-AI-GAME-HUD-CAPTURE. Recording live input to a Play Check draft: P5B-AI-RECORD-PLAY-CHECK. External New Project: P5B-AI-PROJECT-START. Saved checks in relocated Development Builds: P5B-AI-BUILT-PLAY-CHECK. Saved-scene Agent conversations: P5B-AGENT-SCENE-CONTINUITY. Canvas-only Game capture: P5B-AI-CANVAS-CAPTURE. Reviewed Visual Script edits: P5B-AI-VISUAL-SCRIPT-REVIEW. Verified live Button input: P5B-AI-PLAY-INPUT. Creator asset handoff: P5B-AI-ASSET-HANDOFF. Game images in Agent replies: P5B-AGENT-GAME-REPLY. Shared editor and MCP guide index: P5B-GUIDANCE-INDEX. Component edit help: P5B-AI-COMPONENT-EDIT-GUIDE. Creator object handoff: P5B-AI-OBJECT-HANDOFF. Saved Agent conversations: P5B-AGENT-CONVERSATION-SAVE. Play reverb readback: P5B-AI-AUDIO-MIX-READBACK. Comparison tables in Agent: P5B-AGENT-REPLY-TABLES. One New Project form: P5B-AI-ONE-NEW-PROJECT. Focused Lua list edits: P5B-AI-LUA-LIST-EDIT-GUIDANCE. Readable Script list targets: P5B-AI-REFERENCE-LIST-READABILITY. Player history conflicts: P5B-AI-PLAYER-HISTORY-CONFLICT. Agent startup feedback: P5B-AGENT-STARTUP-DIAGNOSTIC. Agent group attachments: P5B-AGENT-MULTI-SELECTION.
- **Audit repairs.** R-REDO, R-RECORDS, R-LOCALE, R-DOCK, R-EXPORT, R-CAM-TIME, R-JOIN, R-BULK, R-SAMPLES ([inventory](REFERENCE-PROJECTS.md)), R-RECOVER, R-MEM, R-MESH, R-CLIPS. All thirteen approved repairs are done.
- **Correctness repairs (2026-12-03).** Terrain picking (`Terrain::ray_hit`), HDR mip downsampling (`downsample_hdr`), MSAA selection (`HdrSampleCounts`), standalone collider offsets (`StaticColliderSlot`).

Details are in `git log` and the archives:
[2026-11-27](archive/BACKLOG-2026-11-27.md),
[2026-11-25](archive/BACKLOG-2026-11-25.md).

Find a package's commits with `git log --grep '^<id>'`.

[Completed Phase 1–5B, Repair and UX packages](archive/BACKLOG-completed-phases-2026-12-03.md).
