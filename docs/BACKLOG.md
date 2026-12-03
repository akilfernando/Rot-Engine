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

- P5A-04 still needs Windows hardware Vulkan, Windows.Gaming.Input controller and stereo device or loopback evidence. Hosted Windows verified native release startup, relocated gameplay and saves, and software Vulkan. [Hosted native release verification](https://github.com/akilfernando/Ruster/actions/runs/46451674906)
Anyone may add a line. The user or planner orders them.

- Portable component Play Checks need per-scene packaging and an independently verified cooked-content identity. The standalone `--play-check` command uses legacy sessions. Current component checks run in the editor and through MCP.

- Motion Lab binary packaging still refuses: no redistribution texts for gilrs-core 0.6.8 and rapier3d-f64 0.36.1 (they need fetching from upstream). In the exported kit (R-EXPORT) 14 tests fail at run time because they read example projects that are not exported; the kit run was by hand, on a warm registry cache.
- Music Composer follow-up requested by the user: import external MIDI and turn a hummed or played melody into editable notes, with pitch and rhythm correction.
- Flaky under load: `conflict_never_reads_back_and_mismatched_readback_fails_closed`
  (`connection/worker.rs`) failed once, likely `ETXTBSY` on a fresh script.
- Audio effects next: reverb size and decay, echo time and feedback, EQ, effects on Master, a mixer panel, snapshots. Bus effects are measured in rendered audio by tests but nobody has listened to them, and no build with one was captured.
- Material shaders next: graph texture nodes, Animate Materials in the Game view's edit preview and remembering it, emission on Unlit, Legacy SDR, more graph outputs. `normal_texture` was not probed on the GPU; the parameter and texture rows sit below the dialog's first screen; the help line names only `base_texture`. Materials draw plain until a worker compiles the shader; a new mesh kind compiles on first draw. Unchecked: idle repaint. Thumbnails (`asset_thumbnails/render.rs`) show no functions. The shader box: injected keys only.
- Build next: profiles, a development build, a size report in the Build card, an installer. `rot-editor --build`: debug binary, Linux only; the dialog does not refuse a destination inside `Assets`; it adds the `ctrlc` crate (helper's choice).
- Toggle next: dropdowns; `set_on` ignores the group.
- Packages next: an MCP tool, picking single assets, dependencies outside the folder, Windows. Native dialogs not driven.
- Editor scripts next: rebinding script shortcuts (no native key press was sent, P5B-86), one pane per script, a file watcher, MCP access. Script Panels: keyboard reach, scale 1.5 and the palette entry were not checked natively. Tooltips and scale 1.5: egui tests only. `refresh_prefab` in a rollback: untested. R-REDO: a rollback whose own Undo fails and runs in Prefab Mode are untested.
- 2D next: tiles set from Lua, rule and animated tiles, tilemap layers, fill tools, sorting layers, named clips, an edit-mode animation preview, a Character Controller plane lock. `paint_tiles` arguments are in `rot_tools describe` only; strokes: tests only. Play Values shows the authored Frame. P5B-71's Constrain to 2D and Create items were not clicked natively.
- R-LOCALE: with no save store, Reset returns to the first language; the asynchronous scene load is untested. The mixed 50k scene and the frame observer are not in the repository (R-RECORDS).
- Localization later: a separate default-language setting, edit-mode preview, plurals and non-Latin font coverage. The user considers the existing foundation sufficient for now.
- Input Field next (P5B-36 left out): a movable caret, selection, copy and paste, IME, multi-line, masking. Gamepad buttons reach gameplay during focus. The legacy keyboard guard in `host.rs::route_keyboard` has no test of its own.
- Particles next (P5B-42, 43 left out): a sphere cast, collision in the Scene preview, hit callbacks, sub-emitters, trails.
- MCP refusals name wrong or missing keys only (P5B-42), not wrong values.
- Script list properties next (P5B-41 left out): lists of numbers (three numbers are a vector), vectors and references (which need remapping).
- Scrolling next: drag to scroll, a draggable bar, inertia, scroll position from Lua. Under 6 units of trailing padding the bar overlays the children's edge. The wheel was tested with injected events only.
- UI layout next: a fixed row count and fill direction for grids, wrapping, flexible sizes, a group that fits its content, scroll views, per-child alignment.
- Joint motors next (P5B-20 left out): position and spring drives, Ball joints, breakable joints. Scripts that set a motor velocity reversed in P5B-61; only files are converted. The joint's Limits, Collide Connected and Motor checkboxes report an empty name when focused by keyboard.
- Timeline next: curves, multi-select, Animator state previews and clips without states, event parameters and reusable sequence assets.
- Water next: foam, sun glint, vertex waves, buoyancy. Looks quilted from above. Not run as a built game. Water in a second camera or render texture: unprobed (R-CAM-TIME). P5B-88: frame about 3% slower without water (noisy run).
- Terrain next: stamps on Edit → Undo, per-layer tiling and normal maps, layers on Legacy SDR, new empty terrains, level of detail, a height field collider. Unverified: Shift-click and the menu-bar Terrain from Selected Image in a focused window. P5B-66 standalone untested. Drags (P5B-83): injected events only; the Paint bar overlaps the Inspector at 1280 wide; preview cost at 257 × 257 unmeasured; `ui_drive.py` copies miss `.rotmeta` assets.
- Navigation next: ground under roofs and bridges, moving obstacles, crowd avoidance, MCP path queries. Height awaits stacked ground.
- Shortcuts do nothing while an Inspector control has focus.
- R-DOCK: only the Profiler path is tested; no native run.
- Rot Yard's saved Play Check is stale; re-pin it. Nothing reads `examples/logistics.scenario.json` or the hdri-sky sample.
- R-RECOVER: the Recovery window's Accept button and typing box are untested and unseen; no real crash; typing is captured in Inspector fields only; an older installed editor cannot read draft records. Pruning only restored slots and never applying typed text are the helper's choices.
- R-BULK timings came from a busy machine; the delete summary now lists objects in scene order.
- `phase3b_interior_exit_gate_probe` (16.67 ms frame p95) fails on trunk while four compiler slots are busy: 3 of 3 runs on 2026-12-03. It passed 34 of 34 at load 5 on `a78264d5`. Run `check.py --gpu` on a quiet machine or loosen the probe.
- CI: try `Swatinem/rust-cache` or a slimmer target cache.
- AI app handoff: a catalog-only MCP adapter holds no socket. After reading
  a scene, an idle adapter kept its socket for 35 s. A second client could
  read only after explicit disconnect. Improve the occupied-editor message.
- `Component::Skin` stores inverse bind matrices in the scene file for every
  instance. Reference the model's skin so reimport updates them.
- Unmet checks that need a focused window: first-frame time of a new shadowed Basic 3D project (`P5B-11`); open time and idle frames of the new-scene look (`P5B-08`); Slider drag and keys (`P5B-13`), Input Field typing (`P5B-36`) and Toggle clicks (`P5B-46`) in the Game view and a built game.
- Memory (R-MEM, cold peak RSS, MiB): hub 302, Basic 3D editor 320 and empty player 164 are over their budgets; warm figures are under. Measured on an inspection build; one warm Basic 3D game trial read 311 against a 271 median, cause unknown.
- About 320 `cfg(unix)` and `cfg(target_os = "linux")` gates remain in
  `rot-editor`, 102 of them in `component_workspace.rs`. Passing
  `cargo check` on Windows does not mean a feature exists there.
- Legacy code still compiled: the v1 to v22 `Scene`, `update()` scripts with
  numbered host APIs, legacy MCP operations. Plan its removal once the
  examples use only module scripts.
- Six source files are over 4,000 lines. Split one by moving code only when
  a package is about to change it heavily.
- No gate test loaded an example project before `P4-S1`. Add the Rot Yard
  lift Play Check to the gate the same way.
- Cross-scene Paste still needs safe transfer for material and asset dependencies, scripts and other scene-local data.
- The legacy Game HUD caps label text at 32 KiB and panel metadata at 16 KiB.
  Canvas stores its text on individual objects.

- Build card next (P5B-59 left out): it shares the AI toast's corner and the two can overlap; Open Build Folder was not clicked natively; no tabwalk, Light or Plain check.
- AI Play: a real client did not find that `behavior_runtime_reset` must come before play (P5B-60); say so in the tool descriptions.
- Visual Script next: general loops, math, a node canvas, drag to reorder, breakpoints on actions. Typing in the editor and the Create menu item were tested in-process only; a combo opened by an injected click swallowed the first Escape.
- Networking next: UDP, encryption, prediction, status UI. Editor Play was not run with a live peer (P5B-63, 72, 82); Controlled By was not seen on screen. R-JOIN: editor Play and a built player were not run; hosting still binds synchronously; accept has no per-poll limit. A pose arriving in its Spawn's tick is dropped. A large join greeting can pass the 1 MiB peer queue. Discovery (P5B-90): loopback tests only; one announcing game per computer. Dynamic sync (P5B-91): sample not run by hand; `bench_1k_active_rigid_bodies` hit a slow band more often than trunk in noisy runs.
- The Game Stats panel covers Canopy’s top-left hearts and coin counter. Keep diagnostics clear of authored HUD content in P5A-15.

## Now

Keep shared workspace, Inspector and string edits small across lanes.

Repair, UX and [Phase 4](../examples/rot-platformer/README.md) are complete. The user finished the Nov 29 walkthrough.

## Next

### Immediate repairs — Claude

Take these in order as lanes free up. [Approved scope](decisions/2026-12-03-audit-follow-up.md).

| Package | Status |
| --- | --- |
| [Clip loading](briefs/R-CLIPS.md) | in progress — Opus helper, 2026-12-03 |
| [Mesh accounting](briefs/R-MESH.md) | in progress — Opus helper, 2026-12-03 |

### Phase 5A — Ship and scale

P4-EXIT is complete. Use the first open package with completed dependencies in each reviewer-proposed lane.

| Package | Outcome | Lane | Status |
| --- | --- | --- | --- |
| [P5A-04](briefs/P5A-04.md) | Build and run Canopy on Windows | Ship | deferred — physical Windows validation |
| [P5A-EXIT](briefs/P5A-EXIT.md) | Ship the platformer on Windows and Linux | Ship | deferred — P5A-04 |

### Phase 5B — Production tools

All former Codex lanes are open to Claude.

| Package | Outcome | Status |
| --- | --- | --- |
| [P5B-92](briefs/P5B-92.md) | Graph texture nodes | open |

- **Phase 6 — High end and reach.**

## Done

- **Phase 5B.** Lighting and look: P5B-01, 08 to 12. Screen colour shader: 02, 03. Materials: 04 to 07. Material shaders (base colour, emission, roughness, metallic, normal, Play time, background compile, Animate Materials, texture reads): 29 to 32, 34, 35, 45, 55. Game UI (Slider, Layout Group with grid and scroll, Input Field, Toggle): 13, 14, 21, 36 to 40, 46 to 48. Navigation: 15, 25. Terrain: 16, 17. Timeline (tracks, scrub, events, delete): 19, 24, 26, 27. Joint motors: 20. Audio bus effects: 22, 23. Hierarchy keys from a focused row: 28, 33. A list of text as a script property: 41. Particle collision, drag and force: 42, 43, 50, 51. Bus echo and high-pass: 44, 49. Localization runtime and table authoring: 52, 64, 73. Sprites: 53. Asset packages: 54. Walkable ground overlay: 56. Terrain sculpting: 57. Gray PNG as Base Color: 58. Build card with progress, path and Open Build Folder: 59. Visual Script files: 60. Joint direction follows the owner: 61. Networking, host.net: 63. Sprite sheets, animation, sorting order: 65. Visual Script editor: 62. Tagged-object loops and shared source editing: P5B-VSCRIPT-TAGS. Timeline activation, audio, camera cuts: 67. Terrain texture layers: 66. Instanced foliage: 74. Prefab Mode: 75. AI Controller: 76. Editor scripts: 68. Walkable ground while editing: 69. 2D physics workflow: 71. Shader maps and parameters: 70. Net Sync: 72. Canvas editing: P5B-CANVAS. Timeline dope sheet: 78. Timeline animations: 77. Water: 80. Tilemap: 79. Editor script arguments: 81. Synced spawns: 82. Terrain drag sculpting: 83. Script Panels: 85. Shared net values: 84. Script shortcuts: 86. Command-line build: 89. Shader textures: 87. Local game discovery: 90. Water depth and shore: 88. Synced Dynamic bodies: 91.
- **Audit repairs.** R-REDO, R-RECORDS, R-LOCALE, R-DOCK, R-EXPORT, R-CAM-TIME, R-JOIN, R-BULK, R-SAMPLES ([inventory](REFERENCE-PROJECTS.md)), R-RECOVER, R-MEM.
- **Correctness repairs (2026-12-03).** Terrain picking (`Terrain::ray_hit`), HDR mip downsampling (`downsample_hdr`), MSAA selection (`HdrSampleCounts`), standalone collider offsets (`StaticColliderSlot`).

Details are in `git log` and the archives:
[2026-11-27](archive/BACKLOG-2026-11-27.md),
[2026-11-25](archive/BACKLOG-2026-11-25.md).

Find a package's commits with `git log --grep '^<id>'`.

[Completed Phase 1–5B, Repair and UX packages](archive/BACKLOG-completed-phases-2026-12-03.md).
