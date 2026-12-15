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
| [P5B-216](briefs/P5B-216.md) | Animation: root motion with height and from layers; editing the humanoid map, with fingers | Play | in progress — Opus helper, 2026-12-15 |
| [P5B-217](briefs/P5B-217.md) | Scripting: pcall, group properties, data a kept script carries | Play | in progress — Opus helper, 2026-12-15 |
| [P5B-218](briefs/P5B-218.md) | 2D: layers inside a Tilemap; polygon colliders | Play | in progress — Opus helper, 2026-12-15 |
| [P5B-219](briefs/P5B-219.md) | Script debugger: step into and out, watches, stops in called scripts | Play | ready — after 217 |
| [P5B-220](briefs/P5B-220.md) | Water: waves that move the surface; floating bodies that right themselves | Play | in progress — Opus helper, 2026-12-15 |
| [P5B-221](briefs/P5B-221.md) | Inspector: multi-object editing for the remaining common components | Play | ready — after 217 |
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
- **Phase 5B.** Earlier packages are in the [archive](archive/BACKLOG-phase-5b-2026-12-09.md). Foliage Draw Distance, quality density and wind: 155. Scene view script gizmos: 160. A Canvas and a Timeline in an added scene: 157. Materials from scripts and an editor preview: 156. Fixed Game resolution, Mute Audio: 158. Timeline Record, event values: 161. Shader vertex movement: 159. Generated LODs: 162. Line, Trail Renderers: 163. Script property sliders and dropdowns: 167. Rule Tiles: 166. Post Process Volume: 165. Maximize any pane and saved layouts: 168. Game Variables: 170. Navigation Obstacle: 169. Guide pages for input and localization: 173. Profiler in a Development Build: 171. Texture Compression choice: 174. Hierarchy type and tag filter, whole-branch expand: 175. Animation Clip and Animation Player: 172. Objects kept across a scene change: 176. Prefab Variant: 178. Particle Noise and Sub Emitters: 177. Audio Mixer pane: 179. Visual Script component properties: 180. Inspector lock: 181. Play From Scene View: 183. Game view Language preview: 184. Several gamepads: 182. Loading screen: 185. Curve script property: 186. Vertex snap: 187. A camera's own look: 188. Visual Script functions: 189. Script Inspector layout: 190. Material Graph node preview: 191. Navigation under roofs and bridges: 193. Timeline files: 192. Project-wide Input Actions: 194. Behavior Tree: 195. Static flag and draw counts, batching measured and not built: 196. Camera motion blur: 197. Humanoid clip retargeting: 198. Material Graph functions: 199. Temporal anti-aliasing: 201. Pop-out panes: 200. Material Graph noise and normals: 204. Baked lighting: 202. Object motion vectors: 203. Script calls and late updates: 205. Profiler passes, systems and captures: 207. Culling layers, camera areas and 2D follow: 206. Timeline sound and animation clips: 210. Sprite frames, pivots and clips: 209. In-editor guide, search and tips: 208. Timeline curves: 211. Physics overlap lists and Physics Material files: 212. Script handles, asset file calls and report rows: 213. Particle size curve, preview collision and hit callback: 214. Shader colour parameters, nested Functions and screen taps: 215. Input interactions, processors: 164. Third queue, a first step in each of shaders, documentation, 2D, input, rendering at scale, extensibility, timeline, particles, post-processing, localization and cameras, and wording the same in every style: 130 to 141. Fourth queue, a first step in each of assets and import, profiling, visual scripting, prefabs, navigation, animation, build and platforms, and lighting and shadows: 142 to 149. Lua vec3 and euler maths, lists of numbers and references, completion files: 150. Sound variations, fades and crossfades, Audio Reverb Zone: 151. Sliced Images, a Dropdown, moving and fading UI from a script, a Font per Text: 152. Scene view drop on a surface, icons by kind, Isolate Selection, Move to View: 153. Network ping, idle timeout, Stats row and staying connected while paused: 96, 98. A scene for every game, synced Animators, messages to one object: 154. Earlier AI packages: [rollout archive](archive/BACKLOG-ai-authoring-2026-12-11.md). Authoring: P5B-AGENT-INTERRUPTED-TURN, P5B-AI-ASSET-LOOKUP, P5B-AI-ROOM-PLAY-CHECK, P5B-AI-GAME-HUD-CAPTURE, P5B-AI-RECORD-PLAY-CHECK, P5B-AI-PROJECT-START, P5B-AI-BUILT-PLAY-CHECK, P5B-AGENT-SCENE-CONTINUITY, P5B-AI-CANVAS-CAPTURE, P5B-AI-VISUAL-SCRIPT-REVIEW, P5B-AI-PLAY-INPUT, P5B-AI-ASSET-HANDOFF, P5B-AGENT-GAME-REPLY, P5B-GUIDANCE-INDEX, P5B-AI-COMPONENT-EDIT-GUIDE, P5B-AI-OBJECT-HANDOFF, P5B-AGENT-CONVERSATION-SAVE, P5B-AI-AUDIO-MIX-READBACK, P5B-AGENT-REPLY-TABLES, P5B-AI-ONE-NEW-PROJECT, P5B-AI-LUA-LIST-EDIT-GUIDANCE, P5B-AI-REFERENCE-LIST-READABILITY, P5B-AI-PLAYER-HISTORY-CONFLICT, P5B-AGENT-STARTUP-DIAGNOSTIC, P5B-AGENT-MULTI-SELECTION, P5B-AI-COMMAND-SEARCH, P5B-AI-BASALT-RELEASE, P5B-AI-CANOPY-UPDATE, P5B-AGENT-PREFAB-DRAFT, P5B-AI-EMPTY-OBJECTS, P5B-AI-DIRECT-DESCRIBE, P5B-AI-COMPONENT-REFERENCE, P5B-AGENT-ASSET-CONTEXT, P5B-AGENT-MODEL-CHOICE, P5B-AI-REUSE-PROJECT-HUB, P5B-AI-PREFAB-VARIANT-REFERENCE, P5B-AI-PREFAB-READBACK, P5B-AI-PROFILER-FRAME, P5B-AGENT-PREFAB-ATTACHMENT, P5B-AGENT-COMPACT-TRANSCRIPT, P5B-AGENT-ANTIGRAVITY-ACP, P5B-AI-COMPONENT-ADD-HELP, P5B-AGENT-MATERIAL-ATTACHMENT, P5B-AI-MATERIAL-READBACK, P5B-AGENT-CONNECTION-SETUP, P5B-AGENT-CONVERSATION-LOCK, P5B-AGENT-CONSOLE-FAULT, P5B-AGENT-ANIMATION-CLIP, P5B-AI-LUA-SECTION, P5B-AGENT-MODEL-ATTACHMENT, P5B-AGENT-MODEL-CLIP, P5B-AI-WINDOWS-HANDOFF, P5B-AI-WINDOWS-SCRIPT-WRITE, P5B-AI-WINDOWS-VISUAL-REVIEW, P5B-AI-WINDOWS-SCENE-OPEN, P5B-AGENT-WINDOWS-BINDING, P5B-AGENT-WINDOWS-WORKER, P5B-AGENT-WINDOWS-DOCK, P5B-AGENT-WINDOWS-GAME-REPLY, P5B-AGENT-WINDOWS-SCENE-CONTINUITY, P5B-AI-WINDOWS-SCENE-CREATE, P5B-AI-WINDOWS-BUILD-REVIEW, P5B-AGENT-WINDOWS-CONSOLE-FAULT, P5B-AI-WINDOWS-LUA-REVIEW, P5B-AI-WINDOWS-LUA-STARTER, P5B-AI-WINDOWS-VISUAL-STARTER, P5B-AGENT-WINDOWS-IMPORTED-ASSET, P5B-AGENT-WINDOWS-PREFAB-DRAFT, P5B-AI-WINDOWS-PROJECT-START, P5B-AGENT-WINDOWS-CONVERSATION-SAVE, P5B-AI-PLAY-CHECK-REFRESH, P5B-AI-BOUND-TOOLS, P5B-AGENT-WINDOWS-MATERIAL, P5B-AGENT-WINDOWS-PREFAB-ASSET, P5B-AGENT-WINDOWS-CLIP, P5B-AGENT-TURN-FEEDBACK, P5B-AGENT-SOURCE-REVIEW, P5B-AGENT-CHECK-REFRESH, P5B-AGENT-BUILD, P5B-AGENT-NEW-SCENE, P5B-AGENT-OPEN, P5B-AGENT-REVEAL. Technical authoring exit: P5B-AI-EXIT.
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
