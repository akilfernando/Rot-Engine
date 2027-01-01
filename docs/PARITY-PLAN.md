# Parity plan: Rot Engine to Unity and Unreal

Written 2026-11-17 at the user's request. Reviewed against the code on
2026-11-27, again at the user's request; that review rewrote sections 2, 3
and 5 and added decisions A13 to A16. The ordered work is in
[BACKLOG](BACKLOG.md); how to do it is in the [PLAYBOOK](PLAYBOOK.md). Trimmed on
2026-12-04: per-job detail moved to [parity.csv](parity.csv).

**User requirements (2026-11-17):** feature and UX parity with Unity and
Unreal; performance and efficiency as a core requirement; two workflows
(the editor by hand, and the editor beside an AI app working through MCP with
manual tweaks in between); MCP setup as hands-off as possible; the Rot brand
as an appealing, subtle theme with themed copy that a user can switch off;
editor UI that follows industry standards instead of feeling unfinished or
cluttered; a framework that lets mid-tier agents do high-quality work
without overbuilt process.

Everything else in this document (the order, the architecture choices, the
numbers, the levels) was selected by an agent and is open to the user's
veto. The earlier confirmed requirements still hold: Rust, Vulkan, openness,
no mandatory AI account, creators own their game logic, and lighting, shaders
and textures as core scope with LOD and ray tracing later
([direction](DIRECTION.md)).

The user's December 2 [rendering direction](RENDERING.md) gives the renderer its product criteria. Unity and Unreal are workflow and capability references. A Rot game keeps its creator's visual identity. Near-term work protects authored looks across quality settings and establishes an SDR display reference. Comparative display-transform research and HDR qualification proceed alongside the breadth-first queue.

**Scope (user, 2026-12-04).** "For parity, it will always be gaining parity
with Unity and Unreal." Other considerations for Rot as a whole, such as
where creators get stuck and how agents reach the editor through MCP, are
led by the Sol session and live in
[DIRECTION](DIRECTION.md#choosing-work-from-creator-friction). This plan
holds only what steers parity; per-job detail is in [parity.csv](parity.csv)
and leftovers are in [follow-ups.csv](follow-ups.csv). Who owns which
document is in [AGENTS](../AGENTS.md#who-owns-which-plan-document).

## 1. What parity means

Parity is not a feature count. It is this test, applied area by area:

> A creator who knows Unity or Unreal can do the common job in Rot Engine
> with the same or fewer steps, using names and shortcuts they already know,
> on real-world content, at competitive speed, by hand or through an AI app.

**Linux first (user, 2027-01-01).** Windows support can be present and is not
assured. It blocks no row, package, phase or milestone. New features wait while
Rot is proved and repaired ([decision](decisions/2027-01-01-linux-first.md)).

Unity and Unreal are each the product of decades of work, so parity arrives
in steps. Each step is accepted by building a reference project.

- **M1: a small game, shipped.** A creator from either engine builds and
  ships a small 3D game for Linux without help. This is the end
  of Phase 5A. Every everyday area in section 2 is at level 2 or above and
  the editor itself is at level 3.
- **M2: production tools.** The world, look, motion and tooling depth that
  mid-sized projects use every day. End of Phase 5B.
- **M3: high end and reach.** Phase 6 and the list in section 6.

## 2. Where we are

Each area's common jobs are rows in [parity.csv](parity.csv): the job, what
Unity and Unreal call it, and whether Rot does it (`done`, `partial`,
`none`). Flaws, unverified claims and things a package left out are rows in
[follow-ups.csv](follow-ups.csv). This table is the summary.

Levels: **0** absent. **1** prototype: works on one narrow path. **2**
usable: the common job can be done, with clear gaps. **3** solid: what most
small projects need. **4** parity for the common jobs. A level is the
judgement of the reviewer or the user, not of the agent that built the
feature. Most levels date from the review of 2026-11-30; five rows were
re-rated by an agent on 2026-12-03 and the user rated Shaders and Terrain.

| Area | Level | Common jobs | Missing against Unity and Unreal | Planned |
| --- | --- | --- | --- | --- |
| Editor shell | 2 | 15 of 16 done, 1 partial | Commit, revert, diff and history in the editor; native Windows authoring and cross-platform M1 walkthrough; the Agent pane in its own window | 5A |
| Hierarchy | 2 | 18 of 18 done, 0 partial | Larger production hierarchies; editing objects the game created during Play | 5A |
| Inspector | 2 | 19 of 19 done, 0 partial | Multi-object editing for the rarer components, a second Inspector pane, curve tangents and zoom | 5B |
| Scene view | 2 | 17 of 17 done, 0 partial | Saved views and several viewports; edge and face snapping; a vertex drag by hand | 5A |
| Game view and Play | 2 | 15 of 15 done, 0 partial | Tests that click a Canvas, a Play From Scene View start checked against colliders | 5A |
| Assets and import | 2 | 14 of 17 done, 2 partial | FBX blend shapes and text files, and FBX from Maya, 3ds Max or Mixamo (unverified); morph targets, a second UV set, named compression formats, rescaling placed models | 5A, 5B |
| Prefabs | 2 | 10 of 10 done, 0 partial | Variants that add or remove child objects, Replace Prefab, scene overrides on an inner prefab | 5B |
| Materials | 2 | 15 of 15 done, 0 partial | Decals on blended surfaces, changing maps or the shader from a script, and the remaining glTF material extensions | 5B |
| Shaders | 2 | 17 of 17 done, 0 partial | Extra passes and blending at a volume's edge in screen effects, texture parameters, graph nodes for branches and loops | 5B |
| Lighting and shadows | 2 | 15 of 15 done, 0 partial | Lightmaps on rounded meshes, more than one bounce, area lights, probes placed by the scene's shape | 5B |
| Post-processing | 2 | 18 of 18 done, 0 partial | Motion vectors for transparent objects and particles; bokeh shapes and exposure metering choices; a camera's own anti-aliasing | 5B |
| Rendering at scale | 2 | 8 of 9 done, 0 partial | Static batching (measured small gain), occlusion across the joins between pieces, streaming, an attributed mixed-scene tail | 5A, 5B |
| Scripting | 2 | 18 of 20 done, 2 partial | Per-frame callbacks, completion checked in a language server, lists of groups, error values that are tables | Future scripting work |
| Physics | 2 | 17 of 17 done, 0 partial | Vehicle anti-roll, engine braking, drift tuning and wheel effects; getting up from a ragdoll, partial ragdolls, self-collision control | 5A, 5B |
| Animation | 2 | 17 of 17 done, 0 partial | State machines on layers, foot placement on ground, look-at and longer IK chains, retargeting beyond humanoids | 5B |
| Audio | 2 | 17 of 17 done, 0 partial | Mixer snapshots, ducking, more EQ bands and a free effect order, and Windows listening | 5A, 5B |
| Input | 2 | 13 of 15 done, 2 partial | Two real gamepads at once, a join flow and a keyboard-only player, rumble in the editor's Play view, physical controller and Windows coverage | 5A, 5B |
| Game UI | 2 | 17 of 18 done, 1 partial | Composed text (IME) and Undo in Input Fields | Future UI work |
| Cameras | 2 | 17 of 17 done, 0 partial | Cursor lock with a real mouse, camera rails, group framing and 3D confiners | 5A, 5B |
| Scenes and game flow | 2 | 12 of 12 done, 0 partial | Streaming (a part's assets load with the scene that refers to it), loading progress by size, a timed built-game load | 5B |
| Save data | 2 | 9 of 9 done, 0 partial | Native Windows end-to-end proof, a creator-facing save inspector, and saving a spawned object's children | 5A; inspector unplanned |
| Particles and effects | 2 | 20 of 20 done, 0 partial | Curves beyond size, sub emitters on birth, sphere-cast collision, GPU simulation | 5B |
| Terrain, foliage, water | 2 | 16 of 16 done, 0 partial | Large worlds (a higher grid limit with chunks and level of detail), a height field collider, water that reflects the scene | 5B |
| Navigation and AI | 2 | 15 of 15 done, 0 partial | Behavior Tree decorators and a list of a Script's functions; floors inside one mesh collider and an agent height | 5B |
| Timeline and cinematics | 2 | 15 of 15 done, 0 partial | Tangents per channel, clip blending | 5B |
| Build and platforms | 1 | 14 of 17 done, 1 partial | Physical Windows proof of export and editor, an installer | 5A |
| Profiling and debugging | 2 | 17 of 17 done, 0 partial | Memory by scene object, watches on globals, attaching to a game on another machine and physical Windows verification | 5A |
| AI workflow | 3 | 6 of 11 done, 3 partial | ChatGPT first-run trial, new gameplay assets and levels, MCP build initiation, physical Windows transport proof | 5A, 5B |
| Documentation | 2 | 10 of 10 done, 0 partial | A docs website, tooltips audited beyond the core panes, an in-editor tutorial | Ongoing |
| Extensibility | 2 | 11 of 13 done, 1 partial | Clicks and images in script drawings, binary assets from scripts, Undo for script file changes, a package registry, MCP access to scripts | 5B |
| Networking | 1 | 13 of 15 done, 0 partial | UDP gameplay traffic, encryption, prediction | 5B, 6 |
| 2D | 2 | 16 of 16 done, 0 partial | Animated tiles, edge colliders, shared sprite sheets, sprite clips in Animators, 2D lights | 5B, 6 |
| Visual scripting | 2 | 16 of 17 done, 1 partial | A node canvas, drag to reorder, breakpoints, vector and Collider properties; functions shared between files | 5B, 6 |
| Localization | 2 | 14 of 14 done, 0 partial | Right-to-left text, number and date formats, places and plurals in the stopped preview | 5B |

<<<<<<< HEAD
Across the 34 areas parity.csv lists 524 common jobs: 500 done, 15 partial and 9 absent.
||||||| eb6046c42
Across the 34 areas parity.csv lists 524 common jobs: 501 done, 14 partial and 9 absent.
=======
Across the 34 areas parity.csv lists 524 common jobs: 502 done, 13 partial and 9 absent.
>>>>>>> 1df3d082650002db4151d5dce206d5f016f0cb22

Of 34 areas, 0 are at level 4, 1 at level 3, 31 at level 2, 2 at level 1
and 0 at level 0. Build and platforms was rated while it waited for Windows and is due
a new rating. Networking waits for a session between two machines.

Four breadth-first queues are complete: nine first foundations
(2026-12-02), twelve first steps (2026-12-03) with the first step of the FBX
reader the user chose on 2026-12-04
([decision](decisions/2026-12-04-own-fbx-reader.md)), eleven first steps
ordered by the user on 2026-12-04 (P5B-130 to 141), and eight approved by
the user on 2026-12-05 (P5B-142 to 149, finished 2026-12-05; Visual
scripting's shared variables were left out). What each row could do on
2026-12-04, the first two queues and the review notes are in the
[archive](archive/PARITY-PLAN-2026-12-04.md).

Later queues are chosen by the coordinator from the `none` and `partial`
rows of parity.csv, one first step per area, under the user's standing
permission of 2026-12-05, and posted as each starts.

The fifth queue, the coordinator's choice on 2026-12-05, started as slots
freed: Scripting, Audio, Game UI, Scene view, Networking, Terrain, foliage
and water, Materials, Scenes and game flow, Game view and Play, Shaders,
Extensibility, Timeline. All twelve first steps have landed.

The sixth queue, the coordinator's choice on 2026-12-08: Rendering at
scale (generated LODs), Particles and effects (Line and Trail Renderers),
Input, 2D, Post-processing, Navigation and AI, Inspector, Profiling and
debugging, Animation, Visual scripting, Editor shell, Assets and import,
Documentation.

## 3. Phases

Phases 1 to 4 are closed: the editor shell, real scenes, the look, and a
shipped platformer ([Canopy Crossing](../examples/rot-platformer/README.md))
that the user played with a controller. Their exits are in the
[archive](archive/PARITY-PLAN-2026-12-04.md#closed-phases).

**Phase 5A — Ship and scale.**

- **Windows.** The editor and the player run on Windows: file watching,
  dialogs, local IPC, audio, Build. Remove the Linux-only gates or put them
  behind the platform modules.
- **Cooked assets.** Binary scenes and meshes for the player, GPU texture
  compression, audio compression, a rebuildable cook cache. JPEG, TGA and
  HDR texture files. Larger asset limits.
- **Scale.** Mesh LOD, occlusion culling, several 3D views in one frame
  (camera preview, Scene beside Game, split-screen, render textures),
  50,000 objects at 60 fps.
- **Tools.** A profiler for CPU, GPU, memory and script time; a frame
  debugger; physics debug drawing; Scene view icons for lights, cameras and
  sounds; surface snapping; thumbnails for models and materials; editable
  import settings; an Undo history panel; an AI activity list and several
  AI apps connected at once.
- **Build.** Build settings (icon, version, window, quality) and Build and
  Run for both platforms.

*Exit:* the platformer ships on Linux; a 50,000-object scene
holds 60 fps; a creator finds a slow script with the profiler.

**Phase 5B — Production tools.** Four groups. Their order is not set.

- **World.** Terrain with sculpting and painting, foliage, water, navigation
  mesh and agents, additive scene loading.
- **Look.** Custom shaders and a material graph, material instances, HDRI
  skies, reflection probes, light probes and baked lighting, area lights,
  soft shadow options, decals, volumetric fog, depth of field, motion blur,
  TAA, auto exposure, post-process volumes, vertex painting, a second UV set, deeper particles.
- **Motion.** Animation layers and masks, 2D blend trees, root motion, IK,
  retargeting, morph targets, a timeline with a curve editor, camera rigs,
  joint motors, ragdolls, vehicles.
- **Tools.** Nested prefabs and variants with overrides for every property,
  editor extensions, version control integration, localization, FBX
  import, game UI depth (layout groups, sliders, scroll views, fonts,
  world-space UI), audio effects and a mixer panel, a test runner.

**Phase 6 — High end and reach.** Ray tracing, virtualized geometry, large
streamed worlds, networking, macOS, consoles, mobile, web, XR, a 2D toolset,
visual scripting, an asset store. Scoped when Phase 5 is in sight.
Since 2026-12-02 the breadth-first queue has delivered first foundations
for networking, 2D and visual scripting in Phase 5B. Phase 6 keeps their
depth.

Every gap in section 2 has a home in a package, a phase list above, or
section 6. When a review finds a gap with no home, it adds one.

The reference projects live in `examples/` and grow with the features. They
are the acceptance test for each phase, the demo content, and the benchmark
scenes.

## 4. Architecture decisions

Decisions A1 to A16 remove the structural reasons the prototype could not
reach parity. They are in [ARCHITECTURE](ARCHITECTURE.md#7-decisions). Each
is the default unless the user objects.

## 5. Performance budgets

Performance is a requirement, not a later pass. The budgets and the latest
measurement of each are rows in [budgets.csv](budgets.csv): targets on the
development machine (laptop RTX 4060, release builds), set by an agent.
Older measurements are in `git log`. Do not present them as comparisons with
other engines. Of 36 rows: 22 within, 3 mixed, 10 no budget, 1 not measured. Over or mixed:
Editor memory, empty project; Scene view, 50,000 instanced objects; Built game, empty scene.

### Memory figures

Memory rows use cold peak process RSS with Linux PSS alongside (decided
2026-12-03). The method is in [PERFORMANCE](PERFORMANCE.md#memory-figures).

How to stay inside them:

- Do work when something changes, not every frame. Cache by revision.
- Keep runtime data in flat arrays. No per-frame allocation in hot loops.
- A system with nothing to do costs nothing: skip it when its component
  count is zero.
- Never block the UI thread on disk, import or the network.
- Virtualize long lists. Load thumbnails in the background.
- Measure in release, with the limits the player ships with, on the
  reference scenes, before and after touching a hot path. A slowdown over
  10% needs a reason written in the commit.
- Do not optimize without a measurement, and do not keep an optimization
  that did not help.

## 6. Not yet

Out of the first five phases unless the user says otherwise: a 2D toolset,
visual scripting, multiplayer, consoles, mobile, XR, web export, an asset
store and collaborative editing. They are listed under Phase 6.

*Annotated 2026-12-03 (agent, `R-RECORDS`).* The list above is the
2026-11-17 scope. After the user reaffirmed breadth first on 2026-12-02,
Phase 5B shipped first foundations for three of these items. They are a
2D sprite, tilemap and frozen-axis physics workflow, list-based visual
scripts and a TCP session with Net Sync on one machine. Section 2 rates
them. A full 2D toolset, a node canvas and production multiplayer remain
Phase 6 work.

## 7. Changing this plan

**Planning authority.** This plan and [BACKLOG](BACKLOG.md) choose the
work ([decision, 2026-11-17](decisions/2026-11-17-parity-plan-and-working-framework.md)).
[ROADMAP](archive/ROADMAP.md) and the milestone sections of
[DIRECTION](DIRECTION.md) are history. The
[2026-12-03 audit decisions](decisions/2026-12-03-audit-follow-up.md) hold
for recovery, building on [0039](decisions/0039-pending-recovery-repair.md),
and keep [browser pairing](decisions/2026-11-15-browser-project-pairing.md)
deferred. They keep native MCP as the desktop route under
[Trust AI apps once](decisions/2026-11-17-trust-ai-apps-once.md) and
[independent sessions](decisions/2026-11-30-independent-ai-sessions.md).

**The two lists.** A parity.csv row is one job a Unity or Unreal user
expects, named as those engines name it, marked `common` or `advanced`.
The package that changes what Rot does updates the row's state. A row is
added when a review finds a job the list lacks. The list of jobs is an
agent's and is open to the user's correction.

The user sets the order of phases. Agents propose changes as one line under
**Inbox** in BACKLOG with the reason.

A phase closes in three steps: the implementer finishes its exit package and
sets it to `review`; the strongest available model, in a new session, reruns
the checks, updates section 2 from the code and writes the next phase's
briefs; the user tries the result by hand.

**Agent choices made on 2026-11-27,** when the user asked for the plan and
its management to be put right. The user reviewed them on 2026-12-02 and
vetoed none. The new-scene daylight look (`P5B-08`) was kept the same day.

1. A Repair lane and a UX lane now run before or beside the remaining Phase
   4 work. Phase 1 counts as reopened until `U-EXIT`.
2. Phase 4's remaining packages were split into single features and ordered
   around a sample game that starts at once (`P4-S1`).
3. Phase 4 gained physics essentials, script essentials, locomotion blending
   and collision layers (`P4-11` to `P4-14`), because its exit sample cannot
   be built without them.
4. Decisions A13 to A16.
5. The new limits (`R-02`, done).
6. The contents listed for Phases 5A, 5B and 6. Shader authoring, a user
   requirement with no package before, is placed in 5B.
7. The level given to each area in section 2.
