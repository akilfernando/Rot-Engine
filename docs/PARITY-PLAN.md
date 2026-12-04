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

For each breadth-first pass, look for where creators get stuck making a
first playable, finding the game's look and feel, adding content, or
shipping it. Within the current phase and among equally ready gaps, favor
the one that lets someone take the next step in the same project. For
example, if newcomers can open Basic 3D but cannot get a first interaction
working, address that obstacle. If creators have a good level but must
rebuild its pickups for every course, prioritize reuse. Use the manual and
assisted routes to locate the friction and the scorecard and budgets to
bound the work. A reproducible gameplay check is one way to earn trust
when reliability is the obstacle.
[Product positioning](DIRECTION.md#product-positioning)

### Agent access through MCP

Plan for a client that has Rot's MCP connection and no terminal or local
filesystem of its own. As each area comes up in the breadth-first queue,
follow a creator task through discovery, inspection, authoring, Play and
readback wherever they apply. This includes project and level setup,
code and reusable assets, input, physics and animation, terrain and
rendering, UI and audio, debugging, profiling and delivery. Reuse the
same editor services and native project formats. A shell shortcut can
help a coding agent today, but leaves a gap for a chat-only client.
For rapid iteration, return the IDs and revisions a follow-up needs, page
large reads, and group related scene edits into the same Undo step a
creator would expect by hand. Measure round trips and time spent waiting
on the editor before expanding the API.

| Route | Starting point on 2026-12-04 | Proposed next work |
| --- | --- | --- |
| Connect and start | The native stdio adapter discovers an open editor. In discovery mode, `project_connect` can launch an existing project or scene. | Trial the actual ChatGPT connection from a fresh session, including project selection, approval and reconnect. Track new-project creation separately. Native client success covers the native route. A browser view of the editor is a separate, deferred pilot. [Connection guide](../crates/rot-mcp/README.md#connecting) · [Pairing decision](decisions/2026-11-15-browser-project-pairing.md) |
| Author the foundation | The catalog describes components and Lua. An agent can edit hierarchies, materials and prefabs, attach an accepted Script, and create, inspect or replace a Visual Script (`visual_script_create`, Linux, landed in `P5B-MCP-BEHAVIOR`: a headless Claude Code client made a cube turn on a held button in new Basic 3D with MCP alone). | Address creating and editing Lua modules, preserving references through refactoring, and authoring another level from the same project. [Script tools](../crates/rot-mcp/src/visual_script_tools.rs) |
| Iterate in Play | MCP can reset, play, pause, step with named input, inspect committed state, use the Lua debugger and request a Game capture. | Exercise a tuning edit and a recoverable script error. Expose any missing diagnostic or profiling measurement through the shared service. Time the warm loop and count handoffs. [Runtime tools](../crates/rot-mcp/src/runtime_tools.rs) |
| Hand over a build | The editor and CLI start builds. MCP can edit Player settings and inspect build status and destination. | Give approved clients a project-scoped way to start the ordinary build and follow progress, errors and output. Exercise a relocated build after a gameplay change. [Build tools](../crates/rot-mcp/src/export_tools.rs) · [CLI builder](../crates/rot-editor/src/cli_build.rs) |

Use the [fantasy-game exercise](DIRECTION.md#from-a-creative-brief-to-a-playable-foundation)
to find the next missing operation. The agent should be able to resume
after a human edit from current project state, and the creator can take
over at any point in the conventional editor.

## 1. What parity means

Parity is not a feature count. It is this test, applied area by area:

> A creator who knows Unity or Unreal can do the common job in Rot Engine
> with the same or fewer steps, using names and shortcuts they already know,
> on real-world content, at competitive speed, by hand or through an AI app.

Unity and Unreal are each the product of decades of work, so parity arrives
in steps. Each step is accepted by building a reference project.

- **M1: a small game, shipped.** A creator from either engine builds and
  ships a small 3D game for Windows and Linux without help. This is the end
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
| Editor shell | 2 | not listed yet | Commit, revert, diff and history in the editor; native Windows authoring and cross-platform M1 walkthrough | 5A |
| Hierarchy | 2 | not listed yet | Larger production hierarchies | 5A |
| Inspector | 2 | not listed yet | Broader multi-object component editing | 5B |
| Scene view | 2 | not listed yet | None found by the 2026-12-02 check; due a review | 5A |
| Game view and Play | 2 | not listed yet | Tests written in Lua, more than one check per scene, expectations before the final tick | 5A |
| Assets and import | 2 | not listed yet | FBX skinning, animation and text files, and FBX from Maya, 3ds Max or Mixamo (unverified); morph targets, a second UV set, and import controls for texture size and mipmaps | 5A, 5B |
| Prefabs | 2 | 6 of 10 done, 1 partial | Prefab variants, overrides for every property, scene overrides on an inner prefab | 5B |
| Materials | 2 | not listed yet | Instances made in code at runtime, a preview in the material editor, and the remaining glTF material extensions | 5B |
| Shaders | 2 | not listed yet | A normal output, noise and subgraphs in the graph, and per-camera shader settings | 5B |
| Lighting and shadows | 2 | not listed yet | Baked lightmaps, probe grids and more than one bounce, area lights, soft shadow options | 5B |
| Post-processing | 2 | not listed yet | Per-camera or volume settings; motion blur, TAA; bokeh shapes and exposure metering choices | 5B |
| Rendering at scale | 2 | not listed yet | Occlusion by meshes other than large cubes, streaming, an attributed mixed-scene tail | 5A |
| Scripting | 2 | not listed yet | Lists of numbers and references, and nested Inspector fields | Future scripting work |
| Physics | 2 | 14 of 17 done, 3 partial | Vehicle gears, an engine curve, anti-roll, drift tuning and wheel effects; getting up from a ragdoll, partial ragdolls, self-collision control | 5A, 5B |
| Animation | 2 | not listed yet | Additive layers, 2D trees, vertical root motion, foot placement on ground, look-at and longer IK chains, retargeting | 5B |
| Audio | 2 | not listed yet | A parametric EQ, compression, effect timing controls, a mixer panel, and Windows listening | 5A, 5B |
| Input | 2 | not listed yet | Broader physical controller and Windows coverage | 5A |
| Game UI | 2 | not listed yet | Dropdowns, and caret movement, selection and IME in input fields | Future UI work |
| Cameras | 2 | not listed yet | Cursor lock with a real mouse, camera rails and volumes | 5A, 5B |
| Scenes and game flow | 2 | not listed yet | Streaming (a part's assets load with the scene that refers to it), a Canvas or Timeline inside a part, objects that survive a scene change, loading progress | 5B |
| Save data | 2 | not listed yet | Native Windows end-to-end proof and a creator-facing save inspector | 5A; inspector unplanned |
| Particles and effects | 2 | not listed yet | Trails, sub-emitters, hit events, GPU simulation and deeper authoring | 5B |
| Terrain, foliage, water | 2 | not listed yet | Large worlds (a higher grid limit with chunks and level of detail), floating bodies that right themselves | 5B |
| Navigation and AI | 2 | not listed yet | Ground under roofs, moving obstacles and behavior trees | 5B |
| Timeline and cinematics | 2 | not listed yet | Curves, Animator states in Edit preview, clip blending, reusable sequence assets | 5B |
| Build and platforms | 1 | not listed yet | Physical Windows proof of export and editor, an installer | 5A |
| Profiling and debugging | 2 | not listed yet | Standalone player capture, profile export and physical Windows verification | 5A |
| AI workflow | 3 | not listed yet | ChatGPT first-run trial, new gameplay assets and levels, MCP build initiation, physical Windows transport proof | 5A, 5B |
| Documentation | 2 | not listed yet | Coverage for later phases | Ongoing |
| Extensibility | 2 | not listed yet | Custom-drawn panels and inspectors, a package registry, MCP access to scripts | 5B |
| Networking | 1 | not listed yet | UDP gameplay traffic, encryption, prediction | 5B, 6 |
| 2D | 2 | not listed yet | Sorting layers, rule and animated tiles, tilemap layers, tiles set from Lua, an edit-mode animation preview | 5B, 6 |
| Visual scripting | 2 | not listed yet | A node canvas, general loops, math, drag to reorder, breakpoints | 5B, 6 |
| Localization | 2 | not listed yet | Plurals, fonts for non-Latin scripts, edit-mode preview, a separate default-language setting | 5B |

Of 34 areas, 0 are at level 4, 1 at level 3, 31 at level 2, 2 at level 1
and 0 at level 0. Build and platforms waits for a physical Windows machine
and Networking for a session between two machines.

Both breadth-first queues are complete: nine first foundations (2026-12-02)
and twelve first steps (2026-12-03), with the first step of the FBX reader
the user chose on 2026-12-04
([decision](decisions/2026-12-04-own-fbx-reader.md)). What each row could do
on 2026-12-04, the queues and the review notes are in the
[archive](archive/PARITY-PLAN-2026-12-04.md). The next queue is ordered in
[BACKLOG](BACKLOG.md) from the `none` and `partial` rows of parity.csv.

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

*Exit:* the platformer ships on Windows and Linux; a 50,000-object scene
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

These remove the structural reasons the prototype could not reach parity.
Each is the default unless the user objects. There are no external users
yet, and on 2026-11-17 the user chose a rename with no backward
compatibility, so these favor a clean result over compatibility with old
files. [ARCHITECTURE](ARCHITECTURE.md) maps them onto the code.

**A1. Objects with components.** A scene is a tree of objects. Every object
has an id, a name, an enabled flag, a parent, a local transform and a list
of components. Use a closed Rust enum of component types with serde tags,
not a general ECS; the runtime keeps its own flat arrays for speed.

**A2. One evolving text format.** Scene, prefab and material files are
readable, diff-friendly text with stable ordering. One format with a version
number that the editor upgrades in place on open. Features add optional
fields; they do not add versions. Undo history is never written into scene
files.

**A3. Files-first projects.** A project is a folder. Its `Assets/` folder is
the source of truth. Each asset gets a stable id and import settings in a
small sidecar file. Imported data goes to a rebuildable cache. The editor
watches the folder and reimports on change.

**A4. One command layer.** Every editor action is a registered command with
an id, a label, a default shortcut, an enabled test and an Undo label. Menus,
context menus, toolbar buttons, the command palette, the Shortcuts editor
and MCP tools all call the same commands. A registered command with no
handler is a defect.

**A5. UI kit, docking crate, string table.** Panels are built only from the
[standard components](UX-STANDARDS.md#5-components) with design tokens.
Docking uses `egui_tiles`. All text comes from one string table with Plain
and Rot wording.

**A6. The editor carries its player.** Build writes a runnable folder from a
player binary shipped with the editor. Build and Run is one command.

**A7. Renderer.** wgpu with the Vulkan backend. Clustered forward shading
with a standard PBR material; instancing and culling are the default path.
Add techniques when a reference scene needs them and a measurement supports
them.

**A8. Scripting.** Lua script components with one API that grows. Scripts
are files, edited in the creator's own code editor, reloaded on save.

**A9. Physics.** Rapier.

**A10. AI connection.** The editor always listens on a local per-user
endpoint while a project is open. The MCP adapter finds the running editor
with no configuration. The user connects an AI app once and is never
prompted again; trust is a per-app token that survives rebuilds. AI edits
interleave with human edits on one Undo history. Tools are few and general.
The AI is limited to the open project's folder.

**A11. Platform seams.** Code that touches sockets, processes, file dialogs,
file watching, OS directories or audio devices goes behind a small per-OS
module.

**A12. Limits.** No fixed caps on objects, assets, lights, scripts or file
sizes beyond generous safety limits on untrusted input. Scale is governed by
the performance budgets. Unsupported content imports with a warning.

**A13. Game UI is objects and components** (agent, 2026-11-27). Canvas, Rect,
Text, Image and Button components on objects in the Hierarchy, as in Unity.
The separate HUD dialog is legacy.

**A14. Scripts are modules that declare their properties** (agent,
2026-11-27). Scripts share code with `require`. A script lists its
properties and the Inspector shows them. The older `update()` script model
with numbered host versions gets no new features.

**A15. Sound is components and buses** (agent, 2026-11-27). Audio Source and
Audio Listener components, mixer buses, one output path for every platform.

**A16. Reference projects are tests** (agent, 2026-11-27). Each playable
project in `examples/` has a headless Play test in the gate that checks its
behaviour at a known tick. Render-only samples rely on the GPU route or a
manual look, and import fixtures on their importer tests.
[Reference projects](REFERENCE-PROJECTS.md) names each project's route and
the stated exceptions. The sample of the active phase gains something from
every package of that phase.

## 5. Performance budgets

Performance is a requirement, not a later pass. These are targets on the
development machine (laptop RTX 4060, release builds), set by an agent. The
Measured column holds the latest number and where it came from; older
measurements are in `git log`. Do not present them as comparisons with other
engines.

| What | Budget | Measured |
| --- | --- | --- |
| Editor idle, nothing changing | No frames, under 1% of a core | Hub 0 frames. Open scene 3 frames per 10 s, 0.2% (`P-01`) |
| Cold start to the project hub | 1.5 s | 306 ms median (`P-01`) |
| Open a small project | 2 s | 319 ms median (`P-01`) |
| Gizmo drag or field scrub | Visible on the next frame | Checked in app-scoped tests. Physical latency not measured |
| Enter Play, small scene | 300 ms | Canopy Level 1, five private focused release runs: 48.5–66.5 ms from the Play request to a Wayland buffer (P4-EXIT review) |
| AI edit of one object, round trip | 30 ms at p95 | 3.8 ms p50, 6.6 ms p95 (`P-01`) |
| AI screenshot | 250 ms | 58 ms median (`P-01`) |
| MCP tool list | 15 KB | 14,982 bytes for a compact native JSON-RPC tools/list response with 34 tools (P4-EXIT review) |
| Editor memory, empty project | 300 MB | [Memory baseline](#memory-figures) (`R-MEM`): peak RSS, median (range) of five trials. Hub: cold 302.2 MiB (300.4–303.1), **over**; warm 259.1 (258.1–259.4). Basic 3D project open: cold 319.7 (317.5–320.2), **over**; warm 279.1 (278.8–279.2). PSS at the end, cold/warm: hub 220.6/180.4, Basic 3D 233.8/196.1. The older `P-01` and `P5B-08` figures used unrecorded or mixed metrics |
| Editor UI frame, 5,000 objects, without 3D | 4 ms at p95 | 0.49 to 1.35 ms with docked panels. Active scrubbing across 5,000 objects measured 1.462–1.484 ms p95 (`U-04`, 2026-11-29) |
| Scene view, 5,000 objects, 1 M triangles, 1080p | 60 fps | 190 to 218 fps on the desktop (`C-EXIT`); offscreen 1.45 ms p50, 1.90 ms p95 (`L-3B-EXIT`) |
| Lit interior, gallery scene, 1080p, 4× MSAA | 60 fps | 3.32 ms p50, 3.87 ms p95 offscreen (2026-11-27) |
| Scene view, 50,000 instanced objects | 60 fps; 16.67 ms whole-frame work at p95 | [Native editor benchmark](decisions/2026-11-30-native-editor-benchmark.md), three 30 s runs each (`P5A-23`, 2026-11-30). Stock scene, 600,000 triangles: 90.4–99.0 fps presented, whole-frame work p95 15.07 ms (15.57 ms counting unpaired frames as slow), within target. Mixed scene, 3.7 M base triangles with LODs and an imported mesh: 60.3–64.9 fps, p95 20.37 ms (20.76 ms), **over** target. `rot-render --write-scene PATH --objects 50000` writes the stock scene; the mixed fixture and the frame observer are not in the repository. The mixed tail is not yet attributed |
| Changed asset file to visible | 1 s | 507 ms, one fixture |
| Import a 50 MB model | 3 s, editor responsive | 251 to 314 ms (`C-EXIT`) |
| Build a small project | 10 s | Folder 1.3 ms, archive 232 ms (`C-09`) |
| Built game, empty scene | Starts in 1 s, under 150 MB | First frame 156 ms warm, 365 ms cold (`C-EXIT`). [Memory baseline](#memory-figures) (`R-MEM`): peak RSS cold 163.8 MiB (162.6–164.5), **over**; warm 125.9 (125.5–126.2). PSS 106.5 cold, 80.7 warm |
| Built game, Basic 3D template | No budget; baseline for clip and mesh work | [Memory baseline](#memory-figures) (`R-MEM`): peak RSS cold 314.7 MiB (313.9–314.9), warm 271.1 (271.0–310.7; one warm trial at 310.7). PSS 188.7 cold, 158.8 warm |
| Built game, 16 animation clips, 38.0 MiB encoded, 68.5 MiB decoded heap | No budget; per-file limit only | `R-CLIPS`, [memory method](#memory-figures), cold peak RSS median (range) of five trials, before → after decoding once and sharing unchanged clips. Startup 230.6 (227.1–231.5) → 228.6 (227.2–229.0). Switch to a scene with the same clips 333.7 (331.9–334.9) → 231.7 (231.0–232.5). Switch to 16 different clips 334.2 (332.6–334.9) → 294.2 (293.6–296.4). PSS medians 172.4 → 171.3, 277.5 → 175.7, 276.3 → 237.4. Synthetic package, 2026-12-03, machine busy |
| Built Canopy, Level 1 at 1920×1080 | 60 fps | Focused private Wayland on RTX 4060, three release runs: Stats CPU p50/p95 medians 2.822/3.202 ms, 301 frames per run. These are CPU work times. Title first buffer at authored size: 778.6 ms fresh profile and 166.0–166.6 ms warm (P4-EXIT review) |
| 10,000 script updates per frame | 2 ms | Five CPU-pinned release runs, shipping limits. Independent median p50/p95: logic 1.596/1.654 ms, transform writes 1.760/1.870 ms (P4-EXIT) |
| 1,000 active rigid bodies | 4 ms per step | Full step 0.646 ms p50, 1.555 ms p95 in the same five runs (P4-EXIT) |
| 100,000 mesh triangles with 1,000 resting and sliding boxes | 4 ms per steady step | Full step 2.456–2.575 ms p50, 3.703–3.842 ms p95 on the integrated editor and player, five pinned runs. Settling p95 reached 4.203 ms (`P4-11`) |
| 100,000 live particles | 2 ms CPU, 1 ms GPU | Release p50/p95 CPU step and extraction 1.125/1.346 ms. Offscreen Vulkan GPU scene pass 0.160/0.160 ms across three runs, 1080p at 1× MSAA on RTX 4060 Laptop GPU, one system with two-pixel billboards (`P4-10b`) |
| 1,000 colliding particles | 0.5 ms CPU | Whole tick with 1,000 particles bouncing on a floor, one ray each: median 0.111 to 0.147 ms, p95 0.183 to 0.230 ms over two runs, against 0.013 to 0.019 ms without collision (release, 2026-12-02) |
| 100 timelines | 0.2 ms CPU | Whole tick with 100 looping timelines of 4 tracks moving 400 objects: median 0.030 ms, p99 0.034 ms (release, 2026-12-01) |
| One chase camera among 1,000 static colliders | Measure rig cost | Five paired Linux release trials on one core, 10,000 ticks each. Median tick p95 was 0.196 µs with an ordinary camera and 1.607 µs with the chase rig. The rig performed one sweep per tick, the ordinary camera zero. |
| 100 Nav Agents | 0.5 ms CPU median | Release, 2026-12-03. On the 40-box floor, whole tick median 0.438 ms and p99 0.687 ms; first bake/path 28.97 ms (base median 0.432 ms, p99 0.709 ms, first 29.85 ms). On two banks with 64 links, median 0.365 ms, p99 4.033 ms, first 10.52 ms and 500 completed crossings per run. Each figure is the median of three runs. |
| 500 game UI elements | 0.5 ms CPU | 0.156 ms p95 with tessellation for 250 labels and 250 images. For a separate grid of 500 buttons, input, layout and paint during keyboard navigation took 0.135 ms p95 before tessellation (release, 1920×1080, 2026-11-29) |

### Memory figures

Memory rows use cold peak process RSS as the primary figure, with Linux PSS
alongside (decided 2026-12-03). Reproduce with
`python3 scripts/measure_memory.py --trials 5` after
`cargo build --release --locked -p rot-editor -p rot-player --features rot-editor/inspection`.
The script's docstring has the full definition.

- **Units.** MiB (2^20 bytes). The budgets say MB; 300 MB is 286.1 MiB and
  150 MB is 143.1 MiB. Every exceedance marked above holds under either
  reading, and every figure not marked is under both.
- **Scope.** The editor or game process and its descendants (none were seen).
  The compositor, gamescope and the harness are excluded.
- **Peak RSS.** The kernel high-water mark `VmHWM`, read at the end of the
  trial, or the highest whole-tree `VmRSS` sampled every 0.1 s if that is
  larger (they differed by at most 0.3 MiB). **PSS** is `Pss` from
  `smaps_rollup` at the end of the trial; it shifts with whatever else maps
  the same libraries, so its range is wider.
- **Trial.** Launch, wait for the hub's New Project… or the Basic 3D Cube
  label, or for the game process, then settle 10 s (editor) or 15 s (game).
  The editor ran on hidden workspace 2 at 1280×800 through `ui_drive.py`;
  games ran in a private headless gamescope at 1280×720.
- **Cold** is a fresh private HOME, XDG directories, driver shader cache and
  project copy, with the OS page cache as found (never dropped). **Warm**
  reuses one primed profile and shader cache. Cold and warm trials
  alternate. Content: the Basic 3D and Empty New Project templates, built
  with `rot-editor --build`.
- **Machine.** 2026-12-03, `1547e40c` sources, release build with the
  editor's inspection feature; i9-13900H, 31.0 GiB, RTX 4060 Laptop GPU
  with NVIDIA 620.73.04, kernel 7.3.6, gamescope 3.17.0. Other agents were
  compiling; no timing is reported.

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
[ROADMAP](ROADMAP.md) and the milestone sections of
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
