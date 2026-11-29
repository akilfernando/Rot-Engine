# Backlog

The ordered work for the [parity plan](PARITY-PLAN.md). How to work is in the
[PLAYBOOK](PLAYBOOK.md). This file is an index: one line per package. The
instructions for a package are in its brief under `docs/briefs/`.

- **Pick.** Take the first `open` package in your lane, top to bottom. Skip
  one whose brief names a dependency that is not done. With no lane given:
  the Repair lane until it is empty, then the UX lane.
- **Read.** Its brief, and nothing else in `docs/briefs/`.
- **Status.** `open`, `open — from step N`, `in progress — who, date`, or
  `review — commit`. Keep it to that one phrase. What you did and how you
  checked it go in the commit message. A finished package leaves the table:
  delete its brief and add its id under Done.
- **Size.** S is half a session. M is one session.
- **A package with no brief** is not ready. Do not start it. See
  [who writes briefs](PLAYBOOK.md#10-briefs).

## Needs the user

- **Try the editor by hand** when the UX lane reaches
  [U-EXIT](briefs/U-EXIT.md), and play the sample at
  [P4-EXIT](briefs/P4-EXIT.md). About 20 minutes each.
- **Veto window.** The 2026-11-27 review reordered work inside Phase 4 and
  chose designs listed under "Agent choices" in the
  [plan](PARITY-PLAN.md#7-changing-this-plan). Say so if any is wrong.
- **External leftovers.** Two MCP entries in `~/.codex/config.toml` and the
  projects in `~/Projects/Ruster-Creations` still use pre-rename names.

## Inbox

One line each. Anyone may add. The user or a planning pass orders them.

- U-EXIT: Mesh Renderer shows a generated GLB mesh hash as Geometry; show the model and mesh name without scanning the catalog per frame (`inspector-mesh-collider-1280x800.png`).
- U-EXIT: At 960 px AI Connection clips the Assets type filter and Inspector actions; keep both usable with the connection panel open (`ai-connection-960x1080.png`).
- U-EXIT: External Tools requires entering a JSON array of arguments; provide an argument editor that preserves literal spaces and placeholders (`preferences-external-tools-1280x800.png`).
- U-EXIT: Empty Script property groups each reserve a permanent Add button; consolidate property creation and collapse unused groups (`inspector-script-960x1080.png`).
- U-EXIT: Distinct Sliding Gate assets have the same truncated grid caption; keep their type and full filename discoverable from the keyboard (`assets-populated-1920x1080.png`).
- U-EXIT: Skin's list of 58 joints reads as four rows with no visible continuation until hovered; expose the scroll affordance in long lists, including Scene Display (`inspector-skin-960x1080.png`, `scene-display-1280x800.png`).

- Flaky under load: `conflict_never_reads_back_and_mismatched_readback_fails_closed`
  (`connection/worker.rs`) failed once, likely `ETXTBSY` on a fresh script.
- Idle repaints: an open scene repaints about 3 frames per 10 s.
- CI: try `Swatinem/rust-cache` or a slimmer target cache.
- AI authoring: repeat the village workflow with a real client after `R-03`.
- `rot-mcp` adapters stay alive under a long-running AI app (17 idle under
  one Codex process on 2026-11-27). Confirm an idle adapter holds no editor
  connection.
- `Component::Skin` stores inverse bind matrices in the scene file for every
  instance. Reference the model's skin so reimport updates them.
- A new scene uses the Legacy SDR display. HDR, sky and post-processing are
  opt-in. Decide the default a creator should get.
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
- Copied objects live in a buffer per open scene, so Paste does not work
  after switching scenes (`U-02`).
- Not tried in a running window: Focus Game Controls during Play, Exit with
  unsaved changes, and Help, Documentation opening a browser (`U-02`).
- The old HUD caps label text at 32 KiB and panel metadata at 16 KiB, so the
  1,024 labels it now allows do not fit. `P4-09a` replaces it.

## Now

Three lanes. They mostly touch different files and can run at the same
time. Files several packages edit: `rot-editor/src/strings.rs`,
`scene_editor/component_workspace.rs` and `component_inspector.rs`. Keep
changes there small and merge often.

### Repair lane

Work reported done that the 2026-11-27 review found broken, unverified or
undocumented.

All five Repair packages are complete.

### UX lane

The editor shell that Phase 1 built and the Phase 2 cutover removed, plus
the gaps the user named in their own walkthrough.

| Package | Outcome | Size | Status |
| --- | --- | --- | --- |
| [U-EXIT](briefs/U-EXIT.md) | UI checklist on every surface, then the user's walkthrough | M | in progress — Codex, 2026-11-29 |

### Play lane (Phase 4)

The first playable sample is in [examples/rot-platformer](../examples/rot-platformer/README.md).
The packages below extend it in order.

| Package | Outcome | Size | Status |
| --- | --- | --- | --- |
| [P4-12b](briefs/P4-12b.md) | Declared script properties, references, tags, prefab spawn | M | in progress — Codex, 2026-11-29 |
| [P4-08a](briefs/P4-08a.md) | Mouse look, scroll, cursor lock, modifier keys | M | open |
| [P4-08b](briefs/P4-08b.md) | Gamepad and runtime rebinding | M | open |
| [P4-09b](briefs/P4-09b.md) | Camera priority, switching and blending | S | open |
| [P4-07a](briefs/P4-07a.md) | Audio Source and Listener, cross-platform, live 3D sound | M | open |
| [P4-07b](briefs/P4-07b.md) | OGG and MP3, streaming, mixer buses | M | open |
| [P4-09a](briefs/P4-09a.md) | Game UI as objects: Canvas, Text, Image, bars | M | open |
| [P4-09c](briefs/P4-09c.md) | Game UI buttons, focus, gamepad menus | M | open |
| [P4-10a](briefs/P4-10a.md) | Load scenes, pause, time scale, quit | M | open |
| [P4-10b](briefs/P4-10b.md) | Particle System | M | open |
| [P4-10c](briefs/P4-10c.md) | Save data and settings | S | open |
| [P4-13](briefs/P4-13.md) | Locomotion blend tree and animation events | M | open |
| [P4-14](briefs/P4-14.md) | Collision layers and matrix | M | open |
| [P4-EXIT](briefs/P4-EXIT.md) | Sample game complete, reviewed, played by the user | M | open |

## Next

No briefs yet. The reviewer of `P4-EXIT` writes them. Contents are listed
under each phase in the [plan](PARITY-PLAN.md#3-phases).

- **Phase 5A — Ship and scale.** Windows editor and builds, profiler, cooked
  assets and texture compression, LOD, occlusion culling, several 3D views
  per frame, 50,000 objects at 60 fps.
- **Phase 5B — Production tools.** World, look, motion and tool depth.
- **Phase 6 — High end and reach.**

## Done

Details are in `git log` and the archives:
[2026-11-27](archive/BACKLOG-2026-11-27.md),
[2026-11-25](archive/BACKLOG-2026-11-25.md).

Find a package's commits with `git log --grep '^<id>'`.

- **Phase 1 — Shell**, 2026-11-17 to 19. Reopened: see the UX lane.
- **Phase 2 — Core**, closed 2026-11-26 (`62fe99c`).
- **Phase 3A and 3B — Look**, closed 2026-11-26 (`7283208`, `35ae05c`).
- **Phase 4:** `P4-01` `df7d23b`, `P4-02` `d3d1316`, `P4-03` `1c02b15`,
  `P4-04` `2fa2bbb`, `P4-05` `0688733`, `P4-06` `c67b7d3`, `P4-S1` `2b0c7ca6`,
  `P4-11`, `P4-12a`.
- **Repair lane:** R-01, R-02, R-03, R-04, R-05.
- **UX lane:** U-01, U-02, U-03, U-04, U-05, U-06.
