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

- Motion Lab source packaging still needs readable redistribution texts for gilrs-core 0.6.8, profiling-procmacros 1.0.18 and rapier3d-f64 0.36.1.
- Music Composer follow-up requested by the user: import external MIDI and turn a hummed or played melody into editable notes, with pitch and rhythm correction.
- Flaky under load: `conflict_never_reads_back_and_mismatched_readback_fails_closed`
  (`connection/worker.rs`) failed once, likely `ETXTBSY` on a fresh script.
- Audio effects next: reverb size and decay, echo time and feedback, EQ, effects on Master, a mixer panel, snapshots. Bus effects are measured in rendered audio by tests but nobody has listened to them, and no build with one was captured.
- Material shaders next: graph texture nodes, Animate Materials in the Game view's edit preview and remembering it, emission on Unlit, Legacy SDR, more graph outputs. `normal_texture` was not probed on the GPU; the parameter and texture rows sit below the dialog's first screen; the help line names only `base_texture`. Materials draw plain until a worker compiles the shader; a new mesh kind compiles on first draw. Unchecked: idle repaint. Thumbnails (`asset_thumbnails/render.rs`) show no functions. The shader box: injected keys only.
- Build next: profiles, a development build, a size report in the Build card, an installer. `rot-editor --build`: debug binary, Linux only; the dialog does not refuse a destination inside `Assets`; it adds the `ctrlc` crate (helper's choice).
- Toggle next: dropdowns; `set_on` ignores the group.
- Packages next: an MCP tool, picking single assets, dependencies outside the folder, Windows. Native dialogs not driven.
- Editor scripts next: rebinding script shortcuts (no native key press was sent, P5B-86), one pane per script, a file watcher, MCP access. Script Panels: keyboard reach, scale 1.5 and the palette entry were not checked natively. Tooltips and scale 1.5: egui tests only. `refresh_prefab` in a rollback: untested.
- 2D next: tiles set from Lua, rule and animated tiles, tilemap layers, fill tools, sorting layers, named clips, an edit-mode animation preview, a Character Controller plane lock. `paint_tiles` arguments are in `rot_tools describe` only; strokes: tests only. Play Values shows the authored Frame. P5B-71's Constrain to 2D and Create items were not clicked natively.
- Localization later: a separate default-language setting, edit-mode preview, plurals and non-Latin font coverage. The user considers the existing foundation sufficient for now.
- Input Field next (P5B-36 left out): a movable caret, selection, copy and paste, IME, multi-line, masking. Gamepad buttons reach gameplay during focus. The legacy keyboard guard in `host.rs::route_keyboard` has no test of its own.
- Particles next (P5B-42, 43 left out): a sphere cast, collision in the Scene preview, hit callbacks, sub-emitters, trails.
- MCP refusals name wrong or missing keys only (P5B-42), not wrong values.
- Script list properties next (P5B-41 left out): lists of numbers (three numbers are a vector), vectors and references (which need remapping).
- Scrolling next: drag to scroll, a draggable bar, inertia, scroll position from Lua. Under 6 units of trailing padding the bar overlays the children's edge. The wheel was tested with injected events only.
- UI layout next: a fixed row count and fill direction for grids, wrapping, flexible sizes, a group that fits its content, scroll views, per-child alignment.
- Joint motors next (P5B-20 left out): position and spring drives, Ball joints, breakable joints. Scripts that set a motor velocity reversed in P5B-61; only files are converted. The joint's Limits, Collide Connected and Motor checkboxes report an empty name when focused by keyboard.
- Timeline next: curves, multi-select, Animator state previews and clips without states, event parameters and reusable sequence assets.
- Water next: foam; a sun glint; vertex waves; buoyancy. From above it looks quilted. Not run as a built game.
- Terrain next: stamps on Edit → Undo, per-layer tiling and normal maps, layers on Legacy SDR, new empty terrains, level of detail, a height field collider. Unverified: Shift-click and the menu-bar Terrain from Selected Image in a focused window. P5B-66 standalone untested. Drags (P5B-83): injected events only; the Paint bar overlaps the Inspector at 1280 wide; preview cost at 257 × 257 unmeasured; `ui_drive.py` copies miss `.rotmeta` assets.
- Navigation next: ground under roofs and bridges, moving obstacles, crowd avoidance, MCP path queries. Height awaits stacked ground.
- Shortcuts do nothing while an Inspector control has focus.
- CI: try `Swatinem/rust-cache` or a slimmer target cache.
- AI app handoff: a catalog-only MCP adapter holds no socket. After reading
  a scene, an idle adapter kept its socket for 35 s. A second client could
  read only after explicit disconnect. Improve the occupied-editor message.
- `Component::Skin` stores inverse bind matrices in the scene file for every
  instance. Reference the model's skin so reimport updates them.
- Unmet checks that need a focused window: first-frame time of a new shadowed Basic 3D project (`P5B-11`); open time and idle frames of the new-scene look (`P5B-08`); Slider drag and keys (`P5B-13`), Input Field typing (`P5B-36`) and Toggle clicks (`P5B-46`) in the Game view and a built game.
- Editor RSS with the Basic 3D template measured 361 MB in a release build (365 MB with the new look, Pss 272 and 274). The 300 MB budget row does not say which metric it uses.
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
- Networking next: UDP, encryption, prediction, status UI. Editor Play was not run with a live peer (P5B-63, 72, 82); Controlled By was not seen on screen. `join` can stall a tick up to 1 s. A pose arriving in its Spawn's tick is dropped. A large join greeting can pass the 1 MiB peer queue. Discovery (P5B-90): loopback tests only; one announcing game per computer.
- The Game Stats panel covers Canopy’s top-left hearts and coin counter. Keep diagnostics clear of authored HUD content in P5A-15.

## Now

Keep shared workspace, Inspector and string edits small across lanes.

Repair, UX and [Phase 4](../examples/rot-platformer/README.md) are complete. The user finished the Nov 29 walkthrough.

## Next

### Immediate repairs — Claude

Finish active packages. Take these in order as lanes free up, starting with Redo and export in parallel. [Approved scope](decisions/2026-12-03-audit-follow-up.md).

| Package | Status |
| --- | --- |
| [Script Redo](briefs/R-REDO.md) | open |
| [Motion Lab export](briefs/R-EXPORT.md) | open |
| [Bulk hierarchy edits](briefs/R-BULK.md) | open |
| [Parity scorecard](briefs/R-RECORDS.md) | open |
| [Nonblocking join](briefs/R-JOIN.md) | open |
| [Crash recovery](briefs/R-RECOVER.md) | open |
| [Memory baseline](briefs/R-MEM.md) | open |
| [Clip loading](briefs/R-CLIPS.md) | open |
| [Mesh accounting](briefs/R-MESH.md) | open |
| [Sample coverage](briefs/R-SAMPLES.md) | open |

### Correctness repairs — Antigravity

- MSAA selection (`target_mode` / `HdrSampleCounts`): in progress — Antigravity, 2026-12-03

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
| [P5B-88](briefs/P5B-88.md) | Water: depth and shore | in progress — Opus helper, 2026-12-03 |
| [P5B-91](briefs/P5B-91.md) | Sync Dynamic bodies | in progress — Opus helper, 2026-12-03 |

- **Phase 6 — High end and reach.**

## Done

- **P5B-SEQUENCER.** [Signal Run](../examples/content/signal-run/README.md) directs two cameras in the docked Timeline.

- **P5B-REFLECTION-PROBES.** [Beacon Workshop](../examples/content/beacon-workshop/README.md) bakes local reflections.

- **P5B-NAV-LINKS.** [Bridge Delivery](../examples/content/bridge-delivery/README.md) crosses gaps using a directed Navigation Link.

- **P5B-MATERIAL-GRAPH.** [Belt Crossing](../examples/content/belt-crossing/README.md) uses one graph and opposite speed settings.

- **P5B-ANIMATOR-MASKS.** Layer an arm gesture over the stride. [Runner Wave](../examples/content/runner-wave/README.md) supports native and MCP authoring and standalone playback.

- **P5B-CHASE-CAMERA.** An authored third-person camera follows a target, avoids walls and recovers its distance. [Cart course](../examples/content/chase-camera/README.md)

- **P5B-MUSIC-COMPOSER.** Edit patterns and arrange a game cue in the editor or through MCP. [Harbor Bell](../examples/content/harbor-bell/README.md) ships an editable score and its rendered Sound.

- SDR study. Gallery and Night Market measured on the RTX 4060 Laptop GPU, including [blind creator feedback](DISPLAY-TRANSFORMS.md#matched-game-frames-on-the-rtx-4060-laptop-gpu).

- **RENDER-QUALITY, RENDER-DISPLAY-LAB.** Performance AA preserves the authored look. Quantitative SDR reference.

- **UX-EDITOR-FEEDBACK.** Orthographic orbit, Inspector cards, field alignment and AI activity.

- **Phase 5B.** Lighting and look: P5B-01, 08 to 12. Screen colour shader: 02, 03. Materials: 04 to 07. Material shaders (base colour, emission, roughness, metallic, normal, Play time, background compile, Animate Materials, texture reads): 29 to 32, 34, 35, 45, 55. Game UI (Slider, Layout Group with grid and scroll, Input Field, Toggle): 13, 14, 21, 36 to 40, 46 to 48. Navigation: 15, 25. Terrain: 16, 17. Timeline (tracks, scrub, events, delete): 19, 24, 26, 27. Joint motors: 20. Audio bus effects: 22, 23. Hierarchy keys from a focused row: 28, 33. A list of text as a script property: 41. Particle collision, drag and force: 42, 43, 50, 51. Bus echo and high-pass: 44, 49. Localization runtime and table authoring: 52, 64, 73. Sprites: 53. Asset packages: 54. Walkable ground overlay: 56. Terrain sculpting: 57. Gray PNG as Base Color: 58. Build card with progress, path and Open Build Folder: 59. Visual Script files: 60. Joint direction follows the owner: 61. Networking, host.net: 63. Sprite sheets, animation, sorting order: 65. Visual Script editor: 62. Tagged-object loops and shared source editing: P5B-VSCRIPT-TAGS. Timeline activation, audio, camera cuts: 67. Terrain texture layers: 66. Instanced foliage: 74. Prefab Mode: 75. AI Controller: 76. Editor scripts: 68. Walkable ground while editing: 69. 2D physics workflow: 71. Shader maps and parameters: 70. Net Sync: 72. Canvas editing: P5B-CANVAS. Timeline dope sheet: 78. Timeline animations: 77. Water: 80. Tilemap: 79. Editor script arguments: 81. Synced spawns: 82. Terrain drag sculpting: 83. Script Panels: 85. Shared net values: 84. Script shortcuts: 86. Command-line build: 89. Shader textures: 87. Local game discovery: 90.

Details are in `git log` and the archives:
[2026-11-27](archive/BACKLOG-2026-11-27.md),
[2026-11-25](archive/BACKLOG-2026-11-25.md).

Find a package's commits with `git log --grep '^<id>'`.

[Completed Phase 1–5A, Repair and UX packages](archive/BACKLOG-completed-phases-2026-12-03.md).
