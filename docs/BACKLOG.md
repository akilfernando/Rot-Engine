# Backlog

The ordered work for the [parity plan](PARITY-PLAN.md). How to work is in the
[PLAYBOOK](PLAYBOOK.md). This file is an index: one line per package. The
instructions for a package are in its brief under `docs/briefs/`.

- **Pick.** Take the first `open` package in your lane, top to bottom. Skip
  one whose brief names a dependency that is not done. With no lane given:
  the Repair lane until it is empty, then the UX lane.
- **Read.** Its brief, and nothing else in `docs/briefs/`.
- **Status.** `open`, `open — from step N`, `in progress — who, date`,
  `review — commit`, or `deferred — dependency`. What you did and how you
  checked it go in the commit message. A finished package leaves the table:
  delete its brief and add its id under Done.
- **Size.** S is half a session. M is one session.
- **A package with no brief** is not ready. Do not start it. See
  [who writes briefs](PLAYBOOK.md#10-briefs).

## Needs the user

- **External leftovers.** Two MCP entries in `~/.codex/config.toml` and the
  projects in `~/Projects/Ruster-Creations` still use pre-rename names.

## Inbox

- P5A-04 still needs Windows hardware Vulkan, Windows.Gaming.Input controller and stereo device or loopback evidence. Hosted Windows verified native release startup, relocated gameplay and saves, and software Vulkan. [Hosted native release verification](https://github.com/akilfernando/Ruster/actions/runs/46451674906)
One line each. Anyone may add. The user or a planning pass orders them.

- Portable component Play Checks need per-scene packaging and an independently verified cooked-content identity. The standalone `--play-check` command uses legacy sessions. Current component checks run in the editor and through MCP.

- Motion Lab source packaging still needs readable redistribution texts for gilrs-core 0.6.8, profiling-procmacros 1.0.18 and rapier3d-f64 0.36.1.
- Future feature requested by the user: a built-in MIDI song composer inspired by Bosca Ceoil, with editable note patterns, song arrangement, instrument selection and playback, MIDI import and export, and full MCP operation. Let creators hum or play a melody into a microphone, review and correct the detected pitches and rhythms, then use the result as a MIDI track for the instrument they choose.
- Flaky under load: `conflict_never_reads_back_and_mismatched_readback_fails_closed`
  (`connection/worker.rs`) failed once, likely `ETXTBSY` on a fresh script.
- Earlier idle repaint report (3 frames per 10 s) needs a reproducer.
- Audio effects next: reverb size and decay, echo time and feedback, EQ, effects on Master, a mixer panel, snapshots. Bus effects are measured in rendered audio by tests but nobody has listened to them, and no build with one was captured.
- Material shaders next: Animate Materials in the Game view's edit preview and remembering it, emission on Unlit, reading textures other than Base Color, Legacy SDR, a graph. Until a new function has compiled on its worker the material draws plain, also in a build's first frames; a pipeline for a mesh kind that appears later still compiles on first draw. Unchecked: the idle repaint when the worker finishes. Material thumbnails (`asset_thumbnails/render.rs`) show no functions. The shader box was driven by injected keys only.
- Toggle next: dropdowns; `set_on` ignores the group.
- Packages next: an MCP tool, picking single assets, dependencies outside the folder, Windows. The native dialogs were not driven by the test driver.
- Editor scripts next: custom inspectors, script arguments, shortcuts, a file watcher, clearer `editor.call` error messages.
- 2D next: an edit-mode animation preview, named clips, native size, nearest filtering (sheets look soft), sorting layers, 2D physics, tilemaps. Play Values shows the authored Frame, not the playing one.
- Localization next (after P5B-64; a relaunched built player restoring the language was not run): an editor table and Project Settings page, a default-language setting, a Game view preview language, MCP edits, plurals, non-Latin fonts.
- Input Field next (P5B-36 left out): a movable caret, selection, copy and paste, IME, multi-line, masking. Gamepad buttons still reach gameplay while a field has focus. The legacy keyboard guard in `host.rs::route_keyboard` has no test of its own.
- Particles next (P5B-42, 43 left out): a sphere cast, collision in the Scene preview, hit callbacks, sub-emitters, trails.
- MCP refusals name wrong or missing keys only (P5B-42), not wrong values.
- Script list properties next (P5B-41 left out): lists of numbers (three numbers are a vector), vectors and references (which need remapping).
- The Inspector's text fields keep a typed draft only while the editor window is focused (`Response::has_focus`), so the hidden test window cannot type into them; test typing with a focused `egui` context, as `component_declared_properties.rs` does.
- Scrolling next: drag to scroll, a draggable bar, inertia, scroll position from Lua. Under 6 units of trailing padding the bar overlays the children's edge. The wheel was tested with injected events only.
- UI layout next: a fixed row count and fill direction for grids, wrapping, flexible sizes, a group that fits its content, scroll views, per-child alignment.
- Joint motors next (P5B-20 left out): position and spring drives, Ball joints, breakable joints. Scripts that set a motor velocity reversed in P5B-61; only files are converted. The joint's Limits, Collide Connected and Motor checkboxes report an empty name when focused by keyboard.
- Timeline next: editing keys while previewing, playing the preview in real time, a dope sheet, event parameters and marks on the preview slider, showing activation and cuts while scrubbing, animation clip tracks, quaternion rotation, timeline assets. P5B-67's sound was asserted, not heard; its sample was not run in editor Play.
- Terrain next: drag painting, stamps on Edit → Undo, per-layer tiling and normal maps, layers on Legacy SDR, new empty terrains, level of detail, a height field collider. Unverified: Shift-click and the menu-bar Terrain from Selected Image in a focused window. P5B-66's sample was not run as a built game.
- Navigation next: ground under roofs and bridges, moving obstacles, repathing round a standing crowd, velocity-based avoidance, MCP path queries. The agent has no Height because one layer cannot use it.
- Shortcuts are ignored while the editor window is unfocused (`workspace_shortcuts`), so injected Ctrl+Z and Delete on the hidden test window do nothing; use the rig in `component_dock.rs` tests or the menus. Shortcuts still do nothing while an Inspector control has focus.
  Stock Canopy and a custom button scene presented zero buffers over 30 s idle on private KWin.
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
- Visual Script next: loops, math, a node canvas, drag to reorder, breakpoints on actions. Typing in the editor and the Create menu item were tested in-process only; a combo opened by an injected click swallowed the first Escape.
- Networking next (P5B-63 left out): UDP, encryption, discovery, a replicated-transform component, editor status UI. Editor Play wiring has no test and was not run in a window; `bench_10k_script_updates_per_frame` was too noisy to compare under load; joining an unreachable address can stall a tick for 1 s.
- The Game Stats panel covers Canopy’s top-left hearts and coin counter. Keep diagnostics clear of authored HUD content in P5A-15.

## Now

Three lanes. They mostly touch different files and can run at the same
time. Files several packages edit: `rot-editor/src/strings.rs`,
`scene_editor/component_workspace.rs` and `component_inspector.rs`. Keep
changes there small and merge often.

### Repair lane

Work reported done that the 2026-11-27 review found broken, unverified or
undocumented.

All ten Repair packages are complete.

### UX lane

The editor shell that Phase 1 built and the Phase 2 cutover removed, plus
the gaps the user named in their own walkthrough.

All UX packages are complete. The user finished the six-task walkthrough on 2026-11-29.

### Play lane (Phase 4)

The Phase 4 sample is in [examples/rot-platformer](../examples/rot-platformer/README.md).

Phase 4 is complete.

## Next

### Phase 5A — Ship and scale

P4-EXIT is complete. Within a lane, use the first open
package whose dependencies are done. The package order and lane names are
the reviewer's proposed implementation sequence.

| Package | Outcome | Lane | Status |
| --- | --- | --- | --- |
| [P5A-04](briefs/P5A-04.md) | Build and run Canopy on Windows | Ship | deferred — physical Windows validation |
| [P5A-EXIT](briefs/P5A-EXIT.md) | Ship the platformer on Windows and Linux | Ship | deferred — P5A-04 |

### Phase 5B — Production tools

The user deferred the remaining Windows check on 2026-11-30 so independent
production tools can proceed.

Claude coordinates P5B-70 through P5B-72. Codex coordinates P5B-73. Check origin/main for claims before starting a package.

| Package | Outcome | Status |
| --- | --- | --- |
| [P5B-70](briefs/P5B-70.md) | Material shaders: read every map and take named parameters | in progress — Opus helper, 2026-12-02 |
| [P5B-71](briefs/P5B-71.md) | 2D: a physics workflow and a platformer sample | in progress — Sonnet helper, 2026-12-02 |
| [P5B-72](briefs/P5B-72.md) | Networking: Net Sync replicates an object's transform | in progress — Opus helper, 2026-12-02 |
| [P5B-73](briefs/P5B-73.md) | Author localization strings in Project Settings and through MCP | in progress — Codex / Sol, 2026-12-02 |

- **Phase 6 — High end and reach.**

## Done

- **Phase 5B.** Git history has each package. Lighting and look: P5B-01, 08 to 12. Screen colour shader: 02, 03. Materials: 04 to 07. Material shaders (base colour, emission, roughness, metallic, normal, Play time, background compile, Animate Materials, texture reads): 29 to 32, 34, 35, 45, 55. Game UI (Slider, Layout Group with grid and scroll, Input Field, Toggle): 13, 14, 21, 36 to 40, 46 to 48. Navigation: 15, 25. Terrain: 16, 17. Timeline (tracks, scrub, events, delete): 19, 24, 26, 27. Joint motors: 20. Audio bus effects: 22, 23. Hierarchy keys from a focused row: 28, 33. A list of text as a script property: 41. Particle collision, drag and force: 42, 43, 50, 51. Bus echo and high-pass: 44, 49. Localization: 52. Sprites: 53. Asset packages: 54. Walkable ground overlay: 56. Terrain sculpting: 57. Gray PNG as Base Color: 58. Build card with progress, path and Open Build Folder: 59. Visual Script files: 60. Joint direction follows the owner: 61. Networking, host.net: 63. Localization strings.csv: 64. Sprite sheets, animation, sorting order: 65. Visual Script editor: 62. Timeline activation, audio, camera cuts: 67. Terrain texture layers: 66. Editor scripts: 68. Walkable ground while editing: 69.

Details are in `git log` and the archives:
[2026-11-27](archive/BACKLOG-2026-11-27.md),
[2026-11-25](archive/BACKLOG-2026-11-25.md).

Find a package's commits with `git log --grep '^<id>'`.

- **Phase 1 — Shell**, 2026-11-17 to 19. The reopened UX lane passed its exit on 2026-11-29.
- **Phase 2 — Core**, closed 2026-11-26 (`62fe99c`).
- **Phase 3A and 3B — Look**, closed 2026-11-26 (`7283208`, `35ae05c`).
- **Phase 4:** `P4-01` `df7d23b`, `P4-02` `d3d1316`, `P4-03` `1c02b15`,
  `P4-04` `2fa2bbb`, `P4-05` `0688733`, `P4-06` `c67b7d3`, `P4-S1` `2b0c7ca6`,
  `P4-11`, `P4-12a`, `P4-12b`, `P4-08a`, `P4-08b`, `P4-09b`, `P4-09a`, `P4-09c`, `P4-10a`, `P4-07a`, `P4-07b`, `P4-10b`, `P4-10c`, `P4-13`, `P4-14`, `P4-EXIT`.
- **Phase 5A:** `P5A-01`, `P5A-02`, `P5A-03`, `P5A-05`, `P5A-06`, `P5A-07`, `P5A-08`, `P5A-09`, `P5A-10`, `P5A-11`, `P5A-12`, `P5A-13`, `P5A-14`, `P5A-15`, `P5A-16`, `P5A-17`, `P5A-18`, `P5A-19`, `P5A-20`, `P5A-21`, `P5A-22`, `P5A-23`, `P5A-R1`, `P5A-R2`, `P5A-R3`.
- **Repair lane:** R-01, R-02, R-03, R-04, R-05, R-06, R-07, R-08, R-09, R-10.
- **UX lane:** U-01, U-02, U-03, U-04, U-05, U-06, U-EXIT.
