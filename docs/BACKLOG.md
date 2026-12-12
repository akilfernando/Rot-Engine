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
- Navigation performance after P5B-169 ([PR #152](https://github.com/akilfernando/Rot-Engine/pull/152)): profile ground updates, route validation and A* separately in the moving-obstacle stress case. Compare reusable A* scratch first, with identical routes and replan counts. Consider tile-local connectivity if whole-grid relabeling remains dominant.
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
| [P5B-198](briefs/P5B-198.md) | Animation: play one character's clips on another skeleton | Play | in progress — Opus helper, 2026-12-11 |
| [P5B-199](briefs/P5B-199.md) | Shaders: reuse a group of nodes across materials | Look | in progress — Opus helper, 2026-12-11 |
| [P5B-200](briefs/P5B-200.md) | Editor shell: pop a pane out into its own window | Editor | ready |
| [P5B-201](briefs/P5B-201.md) | Post-processing: temporal anti-aliasing | Look | ready |

### Phase 5B — Production tools

All former Codex lanes are open to Claude.

| Package | Outcome | Status |
| --- | --- | --- |

### AI authoring

Sol leads this lane through the [AI authoring rollout](DIRECTION.md#ai-authoring-rollout).

| Package | Outcome | Status |
| --- | --- | --- |
| [P5B-AGENT-NEW-SCENE](briefs/P5B-AGENT-NEW-SCENE.md) | New Scene review | in progress — Sol, 2026-12-12 |

### Authoring guidance rollout

Phase 5B. The creator assigned rollout leadership to a separate Sol session.
Use the [handoff](GUIDANCE-ROLLOUT.md) for dependencies and later work.

The first two trials and the shared guide index are complete. Review their
results in the [handoff](GUIDANCE-ROLLOUT.md#decisions-after-the-first-two-packages).

- **Phase 6 — High end and reach.**

## Done

- **Phase 5B.** Earlier packages are in the [archive](archive/BACKLOG-phase-5b-2026-12-09.md). Foliage Draw Distance, quality density and wind: 155. Scene view script gizmos: 160. A Canvas and a Timeline in an added scene: 157. Materials from scripts and an editor preview: 156. Fixed Game resolution, Mute Audio: 158. Timeline Record, event values: 161. Shader vertex movement: 159. Generated LODs: 162. Line, Trail Renderers: 163. Script property sliders and dropdowns: 167. Rule Tiles: 166. Post Process Volume: 165. Maximize any pane and saved layouts: 168. Game Variables: 170. Navigation Obstacle: 169. Guide pages for input and localization: 173. Profiler in a Development Build: 171. Texture Compression choice: 174. Hierarchy type and tag filter, whole-branch expand: 175. Animation Clip and Animation Player: 172. Objects kept across a scene change: 176. Prefab Variant: 178. Particle Noise and Sub Emitters: 177. Audio Mixer pane: 179. Visual Script component properties: 180. Inspector lock: 181. Play From Scene View: 183. Game view Language preview: 184. Several gamepads: 182. Loading screen: 185. Curve script property: 186. Vertex snap: 187. A camera's own look: 188. Visual Script functions: 189. Script Inspector layout: 190. Material Graph node preview: 191. Navigation under roofs and bridges: 193. Timeline files: 192. Project-wide Input Actions: 194. Behavior Tree: 195. Static flag and draw counts, batching measured and not built: 196. Camera motion blur: 197. Input interactions, processors: 164. Third queue, a first step in each of shaders, documentation, 2D, input, rendering at scale, extensibility, timeline, particles, post-processing, localization and cameras, and wording the same in every style: 130 to 141. Fourth queue, a first step in each of assets and import, profiling, visual scripting, prefabs, navigation, animation, build and platforms, and lighting and shadows: 142 to 149. Lua vec3 and euler maths, lists of numbers and references, completion files: 150. Sound variations, fades and crossfades, Audio Reverb Zone: 151. Sliced Images, a Dropdown, moving and fading UI from a script, a Font per Text: 152. Scene view drop on a surface, icons by kind, Isolate Selection, Move to View: 153. Network ping, idle timeout, Stats row and staying connected while paused: 96, 98. A scene for every game, synced Animators, messages to one object: 154. Earlier AI packages: [rollout archive](archive/BACKLOG-ai-authoring-2026-12-11.md). Docked Stop follow-up: P5B-AGENT-INTERRUPTED-TURN. Exact registered asset lookup: P5B-AI-ASSET-LOOKUP. Room-load Play Checks: P5B-AI-ROOM-PLAY-CHECK. Inactive Game HUD captures: P5B-AI-GAME-HUD-CAPTURE. Recorded Play Check input: P5B-AI-RECORD-PLAY-CHECK. External New Project: P5B-AI-PROJECT-START. Relocated build Play Checks: P5B-AI-BUILT-PLAY-CHECK. Saved-scene Agent conversations: P5B-AGENT-SCENE-CONTINUITY. Canvas-only Game capture: P5B-AI-CANVAS-CAPTURE. Visual Script review: P5B-AI-VISUAL-SCRIPT-REVIEW. Verified live Button input: P5B-AI-PLAY-INPUT. Creator asset handoff: P5B-AI-ASSET-HANDOFF. Game images in Agent replies: P5B-AGENT-GAME-REPLY. Shared editor and MCP guide index: P5B-GUIDANCE-INDEX. Component edit help: P5B-AI-COMPONENT-EDIT-GUIDE. Creator object handoff: P5B-AI-OBJECT-HANDOFF. Saved Agent conversations: P5B-AGENT-CONVERSATION-SAVE. Play reverb readback: P5B-AI-AUDIO-MIX-READBACK. Comparison tables in Agent: P5B-AGENT-REPLY-TABLES. One New Project form: P5B-AI-ONE-NEW-PROJECT. Focused Lua list edits: P5B-AI-LUA-LIST-EDIT-GUIDANCE. Readable Script list targets: P5B-AI-REFERENCE-LIST-READABILITY. Player history conflicts: P5B-AI-PLAYER-HISTORY-CONFLICT. Agent startup feedback: P5B-AGENT-STARTUP-DIAGNOSTIC. Agent group attachments: P5B-AGENT-MULTI-SELECTION. Focused MCP command search: P5B-AI-COMMAND-SEARCH. Original two-room Linux release and bounded Lua reference: P5B-AI-BASALT-RELEASE. Established course and shared Coin release trial: P5B-AI-CANOPY-UPDATE. Docked Agent turns in Prefab Mode: P5B-AGENT-PREFAB-DRAFT. Mesh-free light and trigger discovery: P5B-AI-EMPTY-OBJECTS. Detailed help for advertised commands: P5B-AI-DIRECT-DESCRIBE. Single-component help: P5B-AI-COMPONENT-REFERENCE. Project asset attachments in Agent: P5B-AGENT-ASSET-CONTEXT. Model choice per Agent conversation: P5B-AGENT-MODEL-CHOICE. External New Project in an idle Hub: P5B-AI-REUSE-PROJECT-HUB. Focused Prefab Variant inputs: P5B-AI-PREFAB-VARIANT-REFERENCE. Exact saved prefab readback: P5B-AI-PREFAB-READBACK. Selected Profiler frame in MCP: P5B-AI-PROFILER-FRAME. Exact prefab attachments in Agent: P5B-AGENT-PREFAB-ATTACHMENT. Readable replies in a short Agent dock: P5B-AGENT-COMPACT-TRANSCRIPT. Antigravity ACP authentication gate: P5B-AGENT-ANTIGRAVITY-ACP. Direct Add in the component reference: P5B-AI-COMPONENT-ADD-HELP. Project material attachments in Agent: P5B-AGENT-MATERIAL-ATTACHMENT. Exact registered material readback: P5B-AI-MATERIAL-READBACK. Manual connection setup in Agent: P5B-AGENT-CONNECTION-SETUP. Prompt conversation lock release: P5B-AGENT-CONVERSATION-LOCK. Selected Console faults in Agent: P5B-AGENT-CONSOLE-FAULT. Exact Animation Clip attachment: P5B-AGENT-ANIMATION-CLIP. Named Lua reference pages: P5B-AI-LUA-SECTION. Model and generated clip attachments (P5B-AGENT-MODEL-ATTACHMENT, P5B-AGENT-MODEL-CLIP). On Windows, creator handoff (P5B-AI-WINDOWS-HANDOFF), graph replacement (P5B-AI-WINDOWS-SCRIPT-WRITE), graph review (P5B-AI-WINDOWS-VISUAL-REVIEW), scene switching (P5B-AI-WINDOWS-SCENE-OPEN), turn binding (P5B-AGENT-WINDOWS-BINDING), provider supervision (P5B-AGENT-WINDOWS-WORKER), Agent dock (P5B-AGENT-WINDOWS-DOCK), Game replies (P5B-AGENT-WINDOWS-GAME-REPLY), scene conversations (P5B-AGENT-WINDOWS-SCENE-CONTINUITY), scene creation (P5B-AI-WINDOWS-SCENE-CREATE) and Build review (P5B-AI-WINDOWS-BUILD-REVIEW). On Windows, Console faults (P5B-AGENT-WINDOWS-CONSOLE-FAULT), Lua review (P5B-AI-WINDOWS-LUA-REVIEW), Lua starters (P5B-AI-WINDOWS-LUA-STARTER), Visual Script starters (P5B-AI-WINDOWS-VISUAL-STARTER), imported asset attachment (P5B-AGENT-WINDOWS-IMPORTED-ASSET), Agent in Prefab Mode (P5B-AGENT-WINDOWS-PREFAB-DRAFT), external New Project (P5B-AI-WINDOWS-PROJECT-START) and saved Agent chats (P5B-AGENT-WINDOWS-CONVERSATION-SAVE). Reviewed Play Check refresh (P5B-AI-PLAY-CHECK-REFRESH). Bound session discovery (P5B-AI-BOUND-TOOLS). Windows material, prefab and clip attachments (P5B-AGENT-WINDOWS-MATERIAL, P5B-AGENT-WINDOWS-PREFAB-ASSET, P5B-AGENT-WINDOWS-CLIP). Docked feedback and reviews (P5B-AGENT-TURN-FEEDBACK, P5B-AGENT-SOURCE-REVIEW, P5B-AGENT-CHECK-REFRESH, P5B-AGENT-BUILD).
- **Audit repairs.** R-REDO, R-RECORDS, R-LOCALE, R-DOCK, R-EXPORT, R-CAM-TIME, R-JOIN, R-BULK, R-SAMPLES ([inventory](REFERENCE-PROJECTS.md)), R-RECOVER, R-MEM, R-MESH, R-CLIPS. All thirteen approved repairs are done.
- **Correctness repairs (2026-12-03).** Terrain picking (`Terrain::ray_hit`), HDR mip downsampling (`downsample_hdr`), MSAA selection (`HdrSampleCounts`), standalone collider offsets (`StaticColliderSlot`).

Details are in `git log` and the archives:
[2026-11-27](archive/BACKLOG-2026-11-27.md),
[2026-11-25](archive/BACKLOG-2026-11-25.md).

Find a package's commits with `git log --grep '^<id>'`.

[Completed Phase 1–5B, Repair and UX packages](archive/BACKLOG-completed-phases-2026-12-03.md).
