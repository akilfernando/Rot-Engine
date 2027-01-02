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

- On hold since 2027-01-01, as Rot is [Linux first](decisions/2027-01-01-linux-first.md): P5A-04 still needs Windows hardware Vulkan, Windows.Gaming.Input controller and stereo device or loopback evidence. Hosted Windows verified native release startup, relocated gameplay and saves, and software Vulkan. [Hosted native release verification](https://github.com/akilfernando/Ruster/actions/runs/46451674906)
- The user wants “the first playable prototype through release, both with and without AI.” [Creator trials](DIRECTION.md#what-to-try-with-creators) cover a Basic 3D handoff and a Canopy update. See the dry run 2026-12-04 rows in [follow-ups](follow-ups.csv).
- The user wants agents to “interface with all aspects of it easily via MCP and iterate rapidly.” Use the [first-draft exercise](DIRECTION.md#from-a-creative-brief-to-a-playable-foundation) to order the remaining connection, Lua, level, profiling and build gaps alongside the breadth queue.
- The user wants a “comprehensive collection of all best-practices and presets” with room for distinct games. The [Sol handoff](GUIDANCE-ROLLOUT.md) links the investigation to the [rollout lane](#authoring-guidance-rollout).
- Navigation performance after P5B-169 ([PR #152](https://github.com/akilfernando/Rot-Engine/pull/152)): profile ground updates, route validation and A* separately in the moving-obstacle stress case. Compare reusable A* scratch first, with identical routes and replan counts. Consider tile-local connectivity if whole-grid relabeling remains dominant.
- Shipping candidate: package saved component Play Checks per scene in native development builds, verify identity from the cooked content and reproduce Rot Yard's gate failure after moving the build. [Verification example](DIRECTION.md#verification-example)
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

### First desktop release

The user asked to prepare Rot for public launch. Test the editor and the moved game separately. Keep hardware and creator acceptance open until tried.

[Start a private Linux or Windows trial](guide/getting-started.md). Use a fresh profile and copy the sample before editing.

### Phase 5A — Ship and scale

P4-EXIT is complete. Use the first open package with completed dependencies in each reviewer-proposed lane.

| Package | Outcome | Lane | Status |
| --- | --- | --- | --- |
| [P5A-GAME-ID](briefs/P5A-GAME-ID.md) | Separate player progress for unrelated games | Repair | in progress — Codex, 2026-12-29 (PR #246) |
| [P5B-235](briefs/P5B-235.md) | Assets: packages on Windows, with what the folder uses from outside | Play | in review — Codex draft PR #273 |
| [P5B-244](briefs/P5B-244.md) | Windows system language; gamepad rumble in editor Play | Play | in review — Codex draft PRs #274 and #275 |
| [P5B-245](briefs/P5B-245.md) | Visual scripting: edit a Visual Script as boxes and wires | Play | in review — Codex draft PR #276 |
| [P5B-311](briefs/P5B-311.md) | Particles: lines and trails with a picture, a width curve and a gradient | Rendering | ready |
| [P5B-317](briefs/P5B-317.md) | Input: no press lost while the game is busy, and the tests that fail by chance | Play | ready |
| [P5B-318](briefs/P5B-318.md) | Assets and import: blend shapes from an FBX file | Assets | held — proof before breadth |
| [P5B-319](briefs/P5B-319.md) | Game view and Play: play tests that click a Canvas and use a menu | Play | held — proof before breadth |
| [P5B-320](briefs/P5B-320.md) | Physics: a Cloth component for flags, curtains and banners | Physics | held — proof before breadth |
| [P5A-04](briefs/P5A-04.md) | Build and run Canopy on Windows | Ship | on hold — Linux first |
| [P5A-EXIT](briefs/P5A-EXIT.md) | Ship the platformer on Linux | Ship | waits for the user's own small game |

### Phase 5B — Production tools

All former Codex lanes are open to Claude.

| Package | Outcome | Status |
| --- | --- | --- |
| [P5B-322](briefs/P5B-322.md) | Keyboard edits act on the focused pane | ready |
| [P5B-323](briefs/P5B-323.md) | Linux builds start the saved game | ready |
| [P5B-324](briefs/P5B-324.md) | Rerun a Play Check while tuning a scene | ready |
| [P5B-325](briefs/P5B-325.md) | A spawn or a pickup no longer repeats every collision | ready |
| [P5B-326](briefs/P5B-326.md) | See a value change in the Scene view while dragging it | ready |
| [P5B-327](briefs/P5B-327.md) | Cameras follow game time, and a loaded save shows its own view | ready |
| [P5B-328](briefs/P5B-328.md) | Prefab copies keep the prefab's order, and its parts can be deleted | ready |

### AI authoring

[AI authoring rollout](DIRECTION.md#ai-authoring-rollout).

| Package | Outcome | Status |
| --- | --- | --- |

### Authoring guidance rollout

Phase 5B. The creator assigned rollout leadership to a separate Sol session.
Use the [handoff](GUIDANCE-ROLLOUT.md) for dependencies and later work.

The first two trials and the shared guide index are complete. Review their
results in the [handoff](GUIDANCE-ROLLOUT.md#decisions-after-the-first-two-packages).

- **Phase 6 — High end and reach.**

## Done

- **AI authoring.** P5B-AI-BRIEF, P5B-AI-GOAL, P5B-AI-CONSENT.
- **Repair.** P5A-RECOVERY-INPUT, P5A-MOVE-PATHS, P5A-APP-TOOLS.
- **First desktop release.** P5A-LINUX-EDITOR, P5A-WIN-IMPORT, P5A-WIN-SCENE, P5A-VK-EXPOSURE, P5A-UX-GRAPH, P5A-GAME-HANDOFF, P5A-WIN-EDITOR, P5A-KIT-NOTICES.
- **Phase 5B.** Earlier packages are in the archives: [before 2026-12-09](archive/BACKLOG-phase-5b-2026-12-09.md), [to 2026-12-14](archive/BACKLOG-phase-5b-2026-12-15.md), [to 2026-12-16](archive/BACKLOG-phase-5b-2026-12-16.md) and [to 2026-12-30](archive/BACKLOG-phase-5b-2026-12-30.md). Earlier AI packages: [rollout archive](archive/BACKLOG-ai-authoring-2026-12-11.md). Authoring: P5B-AGENT-INTERRUPTED-TURN, P5B-AI-ASSET-LOOKUP, P5B-AI-ROOM-PLAY-CHECK, P5B-AI-GAME-HUD-CAPTURE, P5B-AI-RECORD-PLAY-CHECK, P5B-AI-PROJECT-START, P5B-AI-BUILT-PLAY-CHECK, P5B-AGENT-SCENE-CONTINUITY, P5B-AI-CANVAS-CAPTURE, P5B-AI-VISUAL-SCRIPT-REVIEW, P5B-AI-PLAY-INPUT, P5B-AI-ASSET-HANDOFF, P5B-AGENT-GAME-REPLY, P5B-GUIDANCE-INDEX, P5B-AI-COMPONENT-EDIT-GUIDE, P5B-AI-OBJECT-HANDOFF, P5B-AGENT-CONVERSATION-SAVE, P5B-AI-AUDIO-MIX-READBACK, P5B-AGENT-REPLY-TABLES, P5B-AI-ONE-NEW-PROJECT, P5B-AI-LUA-LIST-EDIT-GUIDANCE, P5B-AI-REFERENCE-LIST-READABILITY, P5B-AI-PLAYER-HISTORY-CONFLICT, P5B-AGENT-STARTUP-DIAGNOSTIC, P5B-AGENT-MULTI-SELECTION, P5B-AI-COMMAND-SEARCH, P5B-AI-BASALT-RELEASE, P5B-AI-CANOPY-UPDATE, P5B-AGENT-PREFAB-DRAFT, P5B-AI-EMPTY-OBJECTS, P5B-AI-DIRECT-DESCRIBE, P5B-AI-COMPONENT-REFERENCE, P5B-AGENT-ASSET-CONTEXT, P5B-AGENT-MODEL-CHOICE, P5B-AI-REUSE-PROJECT-HUB, P5B-AI-PREFAB-VARIANT-REFERENCE, P5B-AI-PREFAB-READBACK, P5B-AI-PROFILER-FRAME, P5B-AGENT-PREFAB-ATTACHMENT, P5B-AGENT-COMPACT-TRANSCRIPT, P5B-AGENT-ANTIGRAVITY-ACP, P5B-AI-COMPONENT-ADD-HELP, P5B-AGENT-MATERIAL-ATTACHMENT, P5B-AI-MATERIAL-READBACK, P5B-AGENT-CONNECTION-SETUP, P5B-AGENT-CONVERSATION-LOCK, P5B-AGENT-CONSOLE-FAULT, P5B-AGENT-ANIMATION-CLIP, P5B-AI-LUA-SECTION, P5B-AGENT-MODEL-ATTACHMENT, P5B-AGENT-MODEL-CLIP, P5B-AI-WINDOWS-HANDOFF, P5B-AI-WINDOWS-SCRIPT-WRITE, P5B-AI-WINDOWS-VISUAL-REVIEW, P5B-AI-WINDOWS-SCENE-OPEN, P5B-AGENT-WINDOWS-BINDING, P5B-AGENT-WINDOWS-WORKER, P5B-AGENT-WINDOWS-DOCK, P5B-AGENT-WINDOWS-GAME-REPLY, P5B-AGENT-WINDOWS-SCENE-CONTINUITY, P5B-AI-WINDOWS-SCENE-CREATE, P5B-AI-WINDOWS-BUILD-REVIEW, P5B-AGENT-WINDOWS-CONSOLE-FAULT, P5B-AI-WINDOWS-LUA-REVIEW, P5B-AI-WINDOWS-LUA-STARTER, P5B-AI-WINDOWS-VISUAL-STARTER, P5B-AGENT-WINDOWS-IMPORTED-ASSET, P5B-AGENT-WINDOWS-PREFAB-DRAFT, P5B-AI-WINDOWS-PROJECT-START, P5B-AGENT-WINDOWS-CONVERSATION-SAVE, P5B-AI-PLAY-CHECK-REFRESH, P5B-AI-BOUND-TOOLS, P5B-AGENT-WINDOWS-MATERIAL, P5B-AGENT-WINDOWS-PREFAB-ASSET, P5B-AGENT-WINDOWS-CLIP, P5B-AGENT-TURN-FEEDBACK, P5B-AGENT-SOURCE-REVIEW, P5B-AGENT-CHECK-REFRESH, P5B-AGENT-BUILD, P5B-AGENT-NEW-SCENE, P5B-AGENT-OPEN, P5B-AGENT-REVEAL. Technical authoring exit: P5B-AI-EXIT. P5B-285 (underwater fog and a waterline) is done. P5B-292 (depth from a height map and clear coat) is done. P5B-287 (2D lights and sprite atlases) is done. P5B-291 (light shafts in fog) is done. P5B-301 (right-to-left text) is done. P5B-294 (2D characters on bones) is done. P5B-296 (no message ends the host's game) is done. P5B-300 (a timeline saved as pictures and sound) is done. P5B-298 (several Scene views and Simulate) is done. P5B-299 (partly loose ragdolls and Wind Zones) is done. P5B-305 (folders in the Hierarchy) is done. P5B-304 (the Version Control pane) is done. P5B-302 (walkable ground that follows the level) is done. P5B-297 (World Parts that load by distance) is done. P5B-306 (particles on the graphics processor) is done. P5B-307 (assets loaded by address) is done. P5B-303 (screen reflections) is done. P5B-308 (mixer snapshots with effects) is done. P5B-310 (Testing: play tests written in Lua) is done. P5B-312 (Extensibility: Lua when an asset is imported, and before and after a build) is done. P5B-313 (Profiling and debugging: the script debugger on a running Development Build) is done. P5B-309 (Game UI: an Input Field with several lines, and passwords) is done. P5B-315 (Documentation: an interactive tutorial inside the editor) is done. P5B-321 (Prefabs keep their size and save refreshed copies) is done. P5B-314 (Terrain: large terrain with chunks and levels of detail) is done.
- **Renderer.** P5A-DRAW-GROUPS.
- **GPU shutdown.** P5A-GPU-EXIT.
- **Desktop usability.** P5A-UX-PICKER, P5A-UX-BUILD-RESULT, P5A-OPEN-PROJECT.
- **Standalone builds.** P5A-SOURCE-EXAMPLE.
- **Desktop performance.** P5A-MEM-START.
- **Windows builds.** P5A-WIN-BUILD, P5A-WIN-STARTER, P5A-WIN-MATERIAL, P5A-WIN-USES, P5A-WIN-MOVE.
- **Assets.** P5A-ASSET-RECEIPT.

Details are in `git log` and the archives:
[2026-11-27](archive/BACKLOG-2026-11-27.md),
[2026-11-25](archive/BACKLOG-2026-11-25.md).

Find a package's commits with `git log --grep '^<id>'`.

[Completed Phase 1–5B, Repair and UX packages](archive/BACKLOG-completed-phases-2026-12-03.md).
