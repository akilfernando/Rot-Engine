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
| [P5A-GAME-ID](briefs/P5A-GAME-ID.md) | Separate player progress for unrelated games | Repair | in progress — Sol, 2026-12-13 |
| [P5A-OPEN-PROJECT](briefs/P5A-OPEN-PROJECT.md) | Browse to a project folder and open its startup scene | UX | in progress — Sol, 2026-12-13 |
| [P5B-235](briefs/P5B-235.md) | Assets: packages on Windows, with what the folder uses from outside | Play | in review — Codex draft PR #273 |
| [P5B-244](briefs/P5B-244.md) | Windows system language; gamepad rumble in editor Play | Play | in review — Codex draft PRs #274 and #275 |
| [P5B-245](briefs/P5B-245.md) | Visual scripting: edit a Visual Script as boxes and wires | Play | in review — Codex draft PR #276 |
| [P5B-273](briefs/P5B-273.md) | Rendering: fade between levels of detail | Play | ready |
| [P5B-274](briefs/P5B-274.md) | Animation: faces with blend shapes | Play | ready |
| [P5B-277](briefs/P5B-277.md) | Terrain: holes, and roads along a path | Play | in progress — Opus helper, 2026-12-29 |
| [P5B-278](briefs/P5B-278.md) | Localization: assets by language, dates and money | Play | in progress — Opus helper, 2026-12-29 |
| [P5B-279](briefs/P5B-279.md) | Visual scripting: call Lua, and stop on an action | Play | in progress — Opus helper, 2026-12-29 |
| [P5B-280](briefs/P5B-280.md) | Lighting: rectangle and disc lights, and a pattern through a light | Play | ready |
| [P5B-281](briefs/P5B-281.md) | Prefabs: add and remove child objects on one instance | Play | ready |
| [P5B-282](briefs/P5B-282.md) | Animation: states in groups, and getting up from a ragdoll | Play | ready |
| [P5B-283](briefs/P5B-283.md) | Game UI: a Canvas in the 3D world | Play | ready |
| [P5B-284](briefs/P5B-284.md) | Effects: particles as meshes, and lens flares | Play | ready |
| [P5A-04](briefs/P5A-04.md) | Build and run Canopy on Windows | Ship | deferred — physical Windows validation |
| [P5A-EXIT](briefs/P5A-EXIT.md) | Ship the platformer on Windows and Linux | Ship | deferred — P5A-04 |

### Phase 5B — Production tools

All former Codex lanes are open to Claude.

| Package | Outcome | Status |
| --- | --- | --- |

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
- **Phase 5B.** Earlier packages are in the archives: [before 2026-12-09](archive/BACKLOG-phase-5b-2026-12-09.md), [to 2026-12-14](archive/BACKLOG-phase-5b-2026-12-15.md) and [to 2026-12-16](archive/BACKLOG-phase-5b-2026-12-16.md). Earlier AI packages: [rollout archive](archive/BACKLOG-ai-authoring-2026-12-11.md). Authoring: P5B-AGENT-INTERRUPTED-TURN, P5B-AI-ASSET-LOOKUP, P5B-AI-ROOM-PLAY-CHECK, P5B-AI-GAME-HUD-CAPTURE, P5B-AI-RECORD-PLAY-CHECK, P5B-AI-PROJECT-START, P5B-AI-BUILT-PLAY-CHECK, P5B-AGENT-SCENE-CONTINUITY, P5B-AI-CANVAS-CAPTURE, P5B-AI-VISUAL-SCRIPT-REVIEW, P5B-AI-PLAY-INPUT, P5B-AI-ASSET-HANDOFF, P5B-AGENT-GAME-REPLY, P5B-GUIDANCE-INDEX, P5B-AI-COMPONENT-EDIT-GUIDE, P5B-AI-OBJECT-HANDOFF, P5B-AGENT-CONVERSATION-SAVE, P5B-AI-AUDIO-MIX-READBACK, P5B-AGENT-REPLY-TABLES, P5B-AI-ONE-NEW-PROJECT, P5B-AI-LUA-LIST-EDIT-GUIDANCE, P5B-AI-REFERENCE-LIST-READABILITY, P5B-AI-PLAYER-HISTORY-CONFLICT, P5B-AGENT-STARTUP-DIAGNOSTIC, P5B-AGENT-MULTI-SELECTION, P5B-AI-COMMAND-SEARCH, P5B-AI-BASALT-RELEASE, P5B-AI-CANOPY-UPDATE, P5B-AGENT-PREFAB-DRAFT, P5B-AI-EMPTY-OBJECTS, P5B-AI-DIRECT-DESCRIBE, P5B-AI-COMPONENT-REFERENCE, P5B-AGENT-ASSET-CONTEXT, P5B-AGENT-MODEL-CHOICE, P5B-AI-REUSE-PROJECT-HUB, P5B-AI-PREFAB-VARIANT-REFERENCE, P5B-AI-PREFAB-READBACK, P5B-AI-PROFILER-FRAME, P5B-AGENT-PREFAB-ATTACHMENT, P5B-AGENT-COMPACT-TRANSCRIPT, P5B-AGENT-ANTIGRAVITY-ACP, P5B-AI-COMPONENT-ADD-HELP, P5B-AGENT-MATERIAL-ATTACHMENT, P5B-AI-MATERIAL-READBACK, P5B-AGENT-CONNECTION-SETUP, P5B-AGENT-CONVERSATION-LOCK, P5B-AGENT-CONSOLE-FAULT, P5B-AGENT-ANIMATION-CLIP, P5B-AI-LUA-SECTION, P5B-AGENT-MODEL-ATTACHMENT, P5B-AGENT-MODEL-CLIP, P5B-AI-WINDOWS-HANDOFF, P5B-AI-WINDOWS-SCRIPT-WRITE, P5B-AI-WINDOWS-VISUAL-REVIEW, P5B-AI-WINDOWS-SCENE-OPEN, P5B-AGENT-WINDOWS-BINDING, P5B-AGENT-WINDOWS-WORKER, P5B-AGENT-WINDOWS-DOCK, P5B-AGENT-WINDOWS-GAME-REPLY, P5B-AGENT-WINDOWS-SCENE-CONTINUITY, P5B-AI-WINDOWS-SCENE-CREATE, P5B-AI-WINDOWS-BUILD-REVIEW, P5B-AGENT-WINDOWS-CONSOLE-FAULT, P5B-AI-WINDOWS-LUA-REVIEW, P5B-AI-WINDOWS-LUA-STARTER, P5B-AI-WINDOWS-VISUAL-STARTER, P5B-AGENT-WINDOWS-IMPORTED-ASSET, P5B-AGENT-WINDOWS-PREFAB-DRAFT, P5B-AI-WINDOWS-PROJECT-START, P5B-AGENT-WINDOWS-CONVERSATION-SAVE, P5B-AI-PLAY-CHECK-REFRESH, P5B-AI-BOUND-TOOLS, P5B-AGENT-WINDOWS-MATERIAL, P5B-AGENT-WINDOWS-PREFAB-ASSET, P5B-AGENT-WINDOWS-CLIP, P5B-AGENT-TURN-FEEDBACK, P5B-AGENT-SOURCE-REVIEW, P5B-AGENT-CHECK-REFRESH, P5B-AGENT-BUILD, P5B-AGENT-NEW-SCENE, P5B-AGENT-OPEN, P5B-AGENT-REVEAL. Technical authoring exit: P5B-AI-EXIT. Debugger step into and out, watches: 219. Vehicle engine curve, gears and handbrake: 224. Saving and restoring level objects: 225. Runtime objects in the Hierarchy: 226. Visual Script access to every runtime field: 232. Prefab Variants with any field and added or removed components: 231. Decal normal maps, roughness and metallic: 227. A kept object's sound across a scene change: 236. Animator state machine graph on a canvas shared with the Material Graph: 234. Timeline tracks for every field a script can set: 233. Play with several players from the editor: 242. Memory snapshots by asset with a comparison: 239. A normal map for each painted terrain layer: 228. A Timeline file's keys edited in the Timeline pane: 230. Notes, labels and drawing in script Inspectors and panels: 241. A Light Probe Volume for moving objects: 229. The editor's Profiler attached to a running Development Build: 240. Branches, loops and helper functions in a material shader: 237. Any simple opaque mesh hides what is behind it: 243. A behaviour tree graph and tasks written in Lua: 246. A full-screen effect that reads depth for a scene or camera or volume: 238. The Scene and Game views in their own windows: 248. Baked lighting for each texel of a surface: 247. A volume that pushes the bodies inside it: 250. Bus ducking and mix snapshots: 249. A slow test connection and a server with no window: 251. Look At and feet that find the ground: 252. Rich Text and a Text that sizes its box: 253. Script timing markers and typed commands: 254. A Path and a camera that rides it: 255. Animated tiles: 256. Doppler and Occlusion on Audio Sources: 258. Pixel Size and Snap to Pixels: 257. Remembered and saved Scene views and Measure: 259. A test language, numbers by language and the localization Check list: 261. Hierarchy order by name and Inspector search: 260. Target Group, Fit Group and Confine To: 262. Clip Children and UI that follows an object: 264. Timeline fades, effect starts and nested Timelines: 263. Input prompts that follow the player's device: 265. Save upgrades, noticing edited saves and a save writer thread: 266. AI view cones, hearing and spot scoring: 267. Components added and removed while the game runs: 268. Lights limited to chosen layers: 269. Changing an instance's prefab and applying to a chosen one: 270. Asset labels and bulk import settings: 271. Build configurations and editor scripts from the command line: 276. Breakable objects and joints: 275. P5B-272 (shared shader values and switches) is done.
- **Renderer.** P5A-DRAW-GROUPS.
- **Audit repairs.** R-REDO, R-RECORDS, R-LOCALE, R-DOCK, R-EXPORT, R-CAM-TIME, R-JOIN, R-BULK, R-SAMPLES ([inventory](REFERENCE-PROJECTS.md)), R-RECOVER, R-MEM, R-MESH, R-CLIPS. All thirteen approved repairs are done.
- **GPU shutdown.** P5A-GPU-EXIT.
- **Correctness repairs (2026-12-03).** Terrain picking (`Terrain::ray_hit`), HDR mip downsampling (`downsample_hdr`), MSAA selection (`HdrSampleCounts`), standalone collider offsets (`StaticColliderSlot`).
- **Desktop usability.** P5A-UX-PICKER, P5A-UX-BUILD-RESULT.
- **Standalone builds.** P5A-SOURCE-EXAMPLE.
- **Desktop performance.** P5A-MEM-START.
- **Windows builds.** P5A-WIN-BUILD, P5A-WIN-STARTER, P5A-WIN-MATERIAL, P5A-WIN-USES, P5A-WIN-MOVE.
- **Assets.** P5A-ASSET-RECEIPT.

Details are in `git log` and the archives:
[2026-11-27](archive/BACKLOG-2026-11-27.md),
[2026-11-25](archive/BACKLOG-2026-11-25.md).

Find a package's commits with `git log --grep '^<id>'`.

[Completed Phase 1–5B, Repair and UX packages](archive/BACKLOG-completed-phases-2026-12-03.md).
