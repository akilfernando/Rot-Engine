# Parity plan: scorecard detail and queues as of 2026-12-04

Moved out of [PARITY-PLAN](../PARITY-PLAN.md) when it was trimmed. This is the
text as it stood at `75f25907`; it is history and is not kept up to date.

## Where we were

Updated on 2026-11-30 from the Phase 4 candidate at `570fa99d`. The
independent reviewer read the sample and phase changes, ran the full gate
and Vulkan probes, measured a focused release build and exercised the
editor, native MCP and a relocated Linux build. The levels are the
reviewer's judgement. The user completed the Phase 4 physical walkthrough.

On 2026-12-03 an agent re-rated five rows under the user-approved
[audit follow-up](../decisions/2026-12-03-audit-follow-up.md) (`R-RECORDS`):
Extensibility, Networking and the former combined row, now split into 2D,
Visual scripting and Localization. Each re-rated row names its creator job,
sample, tests and what is **not verified**. Those levels are the agent's,
from the source at `87bbf1db`, and await the next review. Other rows are
unchanged.

Levels: **0** absent. **1** prototype: works on one narrow path. **2**
usable: the common job can be done, with clear gaps. **3** solid: what most
small projects need. **4** parity for the common jobs.

| Area | Level | Works today | Missing for the common jobs | Planned |
| --- | --- | --- | --- | --- |
| Editor shell | 2 | Docked panels, saved layouts, standard menus, Play toolbar, command palette, shortcuts, Preferences, Rot and Plain styles. The user completed the six-task Linux walkthrough. In a Git repository the Assets pane and scene list mark modified, new and conflicted files and the title shows the branch, read-only | Commit, revert, diff and history in the editor; native Windows authoring and cross-platform M1 walkthrough | 5A |
| Hierarchy | 2 | Search, drag to reparent and reorder, multi-select, rename, duplicate, hide, lock, type icons and more space for names | Larger production hierarchies | 5A |
| Inspector | 2 | Immediate field commits with Undo; reset, copy, paste and reorder components; live Transform scrub; math in fields; multi-edit for common components including Point and Spot Lights, declared script fields and reference pickers | Broader multi-object component editing | 5B |
| Scene view | 2 | Gizmos, local and world, pivot modes, grid and angle snap, orbit, pan, fly, frame, view presets, box select, 11 view modes, stats, collider outlines in edit and Play, pickable speaker icons with range guides | None found by the 2026-12-02 check; due a review | 5A |
| Game view and Play | 2 | Camera preview, aspect ratios, Maximize on Play, live edits, saved Play Checks, docked Script Debugger. The Canopy replay reaches the Level 1 flag. Run All runs every scene's Play Check and lists the failures, and `rot-editor --test` does the same without a window | Tests written in Lua, more than one check per scene, expectations before the final tick | 5A |
| Assets and import | 2 | Files-first assets, stable IDs, Linux reimport, OBJ, glTF and GLB with hierarchy, lights, cameras, clips, skins, vertex colors and Unlit materials, static models from binary FBX 7.0 to 7.7 through the engine's own reader (verified against Blender exports only), standalone PNG, WAV, OGG, MP3 and FLAC. Sidecars store sound load type, texture role and mesh normal policy | FBX skinning, animation and text files, and FBX from Maya, 3ds Max or Mixamo (unverified); morph targets, a second UV set, and import controls for texture size and mipmaps | 5A, 5B |
| Prefabs | 2 | Prefab Mode edits assemblies in isolation and can place one prefab inside another, which stays linked through scenes, builds and spawns. Linked instances, apply and revert for transform, tint and material, per-instance tags and script values, unpack, spawning a prefab subtree from Lua | Prefab variants, overrides for every property, scene overrides on an inner prefab | 5B |
| Materials | 2 | Metallic-roughness PBR with six maps, emission above white, Unlit shading, alpha modes, double-sided, tiling, material files. A Decal component projects a texture onto the opaque surfaces in its box, lit with them, in the Surface HDR display. A material instance file names a parent and holds only its overrides, follows later parent edits, and shares the parent's shader | Instances made in code at runtime, a preview in the material editor, and the remaining glTF material extensions | 5B |
| Shaders | 2 | *Job: give a surface a custom moving or textured look without leaving the editor.* Author moving base colors in a typed Material Graph that can sample two textures by channel with scrolled coordinates and drive emission, roughness, metallic and opacity, with maths nodes (sine, smoothstep, clamp, power) and world position, or use WGSL for screen color, base color, emission, roughness, metallic and shading normals. Material functions can read every material map, animate with Play time expose four named parameters and read two textures of their own. Native and MCP edits share Undo and ship in standalone builds. Samples: Belt Crossing, `examples/content/material-shader`. Rated 2 by the user on 2026-12-03 on the agent's recommendation, from tests and GPU probes | A normal output, noise and subgraphs in the graph, and per-camera shader settings. **Not verified:** a graph wired by hand, a real AI client on the graph tools, a graph material in a built game | 5B |
| Lighting and shadows | 2 | One sun with four shadow cascades, up to 1,024 point and spot lights, a 16-tile local shadow atlas, procedural or HDRI sky with image-based lighting and local specular probes baked from scene geometry. A Light Probe baked from the scene gives objects in its radius the room's ambient light in place of the sky's | Baked lightmaps, probe grids and more than one bounce, area lights, soft shadow options | 5B |
| Post-processing | 2 | Ambient occlusion, bloom, color grading, four tonemappers, MSAA and FXAA, vignette, distance and height fog. Depth of field blurs what is outside a focus band, and auto exposure adapts brightness over time, in the Surface HDR display | Per-camera or volume settings; motion blur, TAA; bokeh shapes and exposure metering choices | 5B |
| Rendering at scale | 2 | Instancing, frustum culling, mesh LOD, occlusion by opaque cube walls. In the native editor the stock 50,000-object scene met 16.67 ms whole-frame work at p95 and the mixed one did not ([section 5](#5-performance-budgets)) | Occlusion by meshes other than large cubes, streaming, an attributed mixed-scene tail | 5A |
| Scripting | 2 | Lua modules with live reload, repeatable random numbers, time, lifecycle and physics callbacks, coroutines, events, prefab spawning, object references, tags, declared Inspector fields including lists of text, and a [Lua reference](../LUA-API.md) | Lists of numbers and references, and nested Inspector fields | Future scripting work |
| Physics | 2 | Rigid bodies, primitive/mesh colliders, character controller, sensors, five joint types, hinge and slider motors, ray/shape casts, contact data and outlines. Layer names, collision matrix and query masks work in authoring, MCP, Play and Build. Create Ragdoll gives a rigged character bodies and limited joints, and a script switches it from animation to physics. A Vehicle gives a rigid body up to eight sprung wheels that a script drives with throttle, brake and steer | Vehicle gears, an engine curve, anti-roll, drift tuning and wheel effects; getting up from a ragdoll, partial ragdolls, self-collision control | 5A, 5B |
| Animation | 2 | Skinned clips, state machines, crossfades, 1D blend trees, events and masked override layers authored in the Inspector or through MCP. Runner Wave combines an independently timed gesture with locomotion. Root Motion moves the object, or its Character Controller, by the root bone's travel and turn. Two Bone IK bends an arm or leg so a hand or foot reaches a target, after animation | Additive layers, 2D trees, vertical root motion, foot placement on ground, look-at and longer IK chains, retargeting | 5B |
| Audio | 2 | WAV, OGG, MP3 and FLAC, disk streaming, spatial sources and listeners, mixer buses with low-pass and high-pass filters, reverb and echo, Lua gain and pause, Inspector Preview, editable pattern cues with MIDI export and WAV rendering | A parametric EQ, compression, effect timing controls, a mixer panel, and Windows listening | 5A, 5B |
| Input | 2 | Keyboard, mouse, gamepad actions and dead zones, raw look, cursor lock, menu focus, saved rebinding and device-free replay. Virtual gamepad coverage includes the three courses | Broader physical controller and Windows coverage | 5A |
| Game UI | 2 | Move and resize Canvas elements in Game at different aspects. Anchored text, images, Lua buttons, sliders, toggles with radio groups and single-line input fields, column, row and grid layout groups that scroll by wheel, drag or a draggable bar, with focus, keyboard, mouse and gamepad navigation | Dropdowns, and caret movement, selection and IME in input fields | Future UI work |
| Cameras | 2 | Perspective and orthographic cameras, priorities, runtime switching and timed blending. Canopy blends to the finish camera. Third Person Follow tracks heading, avoids walls and turns with the player's look actions in Play and builds. Its Arm Distance offers two framings to try, closer and wider, in the Inspector and as an MCP topic | Cursor lock with a real mouse, camera rails and volumes | 5A, 5B |
| Scenes and game flow | 2 | Ordered build scenes, Lua load and restart, pause, scaled and unscaled waits, cross-scene globals and quit. A script's scene reference lets `host.load_additive` add another saved scene's objects to the running world and `host.destroy` remove them | Streaming (a part's assets load with the scene that refers to it), a Canvas or Timeline inside a part, objects that survive a scene change, loading progress | 5B |
| Save data | 2 | Transactional Lua key/value stores with named slots, backup recovery, persistent mixer/bindings and per-project editor Play saves. Canopy stores unlocks and best times across relocated launches | Native Windows end-to-end proof and a creator-facing save inspector | 5A; inspector unplanned |
| Particles and effects | 2 | Deterministic CPU systems, textured billboards, collision with solid colliders in Play, drag and a constant force, Lua controls and editor preview | Trails, sub-emitters, hit events, GPU simulation and deeper authoring | 5B |
| Terrain, foliage, water | 2 | *Job: shape ground, paint it, add plants and water.* Object → 3D Object → Terrain makes a flat terrain with a collider, or a height image becomes a `.terrain` file, by hand or through MCP, that imports as a mesh for the Mesh Renderer, Mesh collider and Nav Agent; a Scene view brush and `terrain_sculpt` raise, lower, smooth and flatten it and paint up to three extra ground textures, each with its own tiling, by click or by drag, each stroke one step on Edit → Undo and MCP `scene_undo`. Brush or stamp instanced foliage in Scene or via MCP. A Water component draws a blended sheet with moving ripples and sky reflection, deepens in colour with the depth below it, fades at the shore and draws foam there and on crests, and scripts read its wave height. Dynamic bodies float on it by its Buoyancy and Drag. Rated 2 by the user on 2026-12-03, to take effect when `P5B-103` landed | Large worlds (a higher grid limit with chunks and level of detail), floating bodies that right themselves. **Not verified:** sculpting and painting by hand (injected events only), water in a built game | 5B |
| Navigation and AI | 2 | Nav Agents route over walkable ground, avoid other agents and use directed Navigation Links across gaps. Native and MCP authoring share Undo. A guard can patrol, pursue a tagged target and resume its route without Lua | Ground under roofs, moving obstacles and behavior trees | 5B |
| Timeline and cinematics | 2 | Dock and scrub a Timeline with zoom, pan, draggable marks and directed Game shots. Transform and activation tracks preview in Edit. Play adds audio, events and Animator starts. Native and MCP shot authoring share Undo | Curves, Animator states in Edit preview, clip blending, reusable sequence assets | 5B |
| Build and platforms | 1 | One-click Linux folder/archive and Build and Run, with a card for progress, time, destination, size and largest files. A Development Build tick ships the game with pause, step, reset and Stats. A relocated three-course build plays and persists settings. `rot-editor --build` makes the same folder or archive with no window, for scripts and CI | Physical Windows proof of export and editor, an installer | 5A |
| Profiling and debugging | 2 | On Linux the Profiler records CPU, GPU, memory and Lua callback self time with source and owner lookup. Frame Debugger inspects Scene and Game draws. Lua supports breakpoints, locals and stepping | Standalone player capture, profile export and physical Windows verification | 5A |
| AI workflow | 3 | Linux local discovery, approval, shared scene Undo, screenshots, Play Checks, component and Lua references | ChatGPT first-run trial, new gameplay assets and levels, MCP build initiation, physical Windows transport proof. [Routes and gaps](../DIRECTION.md#agent-access-through-mcp) | 5A, 5B |
| Documentation | 2 | Nine creator workflows verified in the editor, linked from Help, and a Lua reference checked against the runtime | Coverage for later phases | Ongoing |
| Extensibility | 2 | *Job: add a project command, Inspector button or panel that edits the scene, and share assets between projects.* Lua files in a project's `Editor/` folder add Tools commands that edit the scene as one Undo step; a command can declare arguments, asked for in a dialog, and buttons shown in the Inspector of objects with a named Script. A script can also declare a panel: the dockable Script Panels pane shows its fields, buttons and the lines it reports, with rows that select objects. A script can declare a keyboard shortcut, shown in Tools, the palette and Preferences. Asset packages: a folder of Assets exports to one file and imports into another project with its references intact (Linux). Sample: [Rot Yard](../../examples/rot-yard/README.md) `Editor/` (Scatter Copies, Sliding Gate buttons). Tests: `the_sample_scatter_copies_places_twenty_copies_in_one_step`, `a_folder_round_trips_into_another_project_with_its_ids` | Custom-drawn panels and inspectors, a package registry, MCP access to scripts. **Not verified:** dialogs, panels and shortcuts by hand (injected events only); the package dialogs were not driven | 5B |
| Networking | 1 | *Job: players on two computers see each other move, spawn objects and share a score.* Lua hosts or joins a TCP session, learns of peers and sends named messages; the player and editor Play own the driver. A Net Sync component, set in the Inspector or through `scene_components_edit`, replicates an object's transform from the game that controls it, smoothed elsewhere, without a script; a Dynamic body is simulated by its controller and follows as a kinematic body elsewhere, keeping its velocity on handover. `host.net.spawn` creates a prefab in every game, late joiners included, and only its controller or the host removes it. The controller of a Net Sync object sets small named values that every game reads, late joiners included. A host can announce itself and other copies search the local network for it. Sample: `examples/content/net-session`. Test: `two_players_host_join_and_see_each_others_capsule_follow` runs three games over loopback with a late joiner, thrown balls and scores. Two release builds connected on one machine in headless compositors (`P5B-63`). Level 1 until a session runs between two machines Each connection is pinged, a silent peer is dropped after 5 s, and scripts and the Stats overlay read ping and data rate | UDP gameplay traffic, encryption, prediction. **Not verified:** two machines, discovery beyond loopback, editor Play with a live peer, the sample by hand | 5B, 6 |
| 2D | 2 | *Job: build a small 2D platformer.* A Sprite Renderer draws a texture unlit and blended in the object's XY plane under an orthographic camera, with sheets, frame animation and a sorting order. A Tilemap is painted from a Tile Palette in the Scene view, one Undo per stroke, or through `paint_tiles` in MCP; it draws as one mesh and its painted cells collide. Physics on frozen axes, a 2D Scene view and Create → 2D items. Samples: `examples/content/platformer-2d` (a tilemap level) and `examples/content/sprites`. Tests: `platformer_2d_sample_lands_runs_jumps_onto_a_platform_and_takes_a_coin`, `a_stroke_is_one_undo_entry_written_on_release_and_escape_cancels_it`, `mcp_paints_cells_and_fills_as_one_guarded_edit_and_pages_rows`, `a_body_lands_on_a_painted_row_and_falls_through_an_erased_gap`, GPU `tilemap_cells_probe` | Sorting layers, rule and animated tiles, tilemap layers, tiles set from Lua, an edit-mode animation preview. **Not verified:** tile strokes by hand (in-process tests only), a built 2D game, the Create → 2D items clicked natively | 5B, 6 |
| Visual scripting | 2 | *Job: give objects behaviour without writing Lua.* A `.vscript` file of events and actions (move, rotate, set and add variables, if, wait, spawn, destroy, emit, play sound, load scene, for each tagged object) compiles to Lua and runs as a Script. The Visual Script editor edits its event and action lists; MCP creates a new file from the Assets template and reads and replaces its source under scene and asset guards. Samples: `examples/content/visual-script`, [Shutter Puzzle](../../examples/content/shutter-puzzle/README.md). Tests: `visual_script_sample_opens_the_gate_and_turns_the_fan`, `shutter_puzzle_sensor_lifts_the_three_shutters_in_order`. Shutter Puzzle matched in Play and a relocated build after an MCP edit; a real `claude -p` client authored a script (`P5B-60`) | A node canvas, general loops, math, drag to reorder, breakpoints. **Not verified:** typing in the editor by hand (in-process tests only) | 5B, 6 |
| Localization | 2 | *Job: translate a game's UI text and let the player choose a language.* The project string table `strings.csv` is edited in Project Settings or through `project_localization_inspect` and `project_localization_edit`, with shared Undo. Canvas Text resolves its key at runtime and the built player remembers the chosen language. Sample: `examples/content/localization`. Tests: `localization_sample_switches_its_menu_between_two_languages`, `localization_mcp_shares_history_and_checks_exact_strings_bytes`. A real Codex client edited a cell, and a relocated Linux player kept French across a relaunch in a private compositor (`P5B-73`) | Plurals, fonts for non-Latin scripts, edit-mode preview, a separate default-language setting. **Not verified:** a physical walkthrough; the Game view language toggle ignored injected clicks | 5B |

Of 34 areas, 0 are at level 4, 1 at level 3, 31 at level 2, 2 at level 1
and 0 at level 0. Before the 2026-12-03 re-rating, 32 areas counted 1, 25,
3 and 3 at levels 3, 2, 1 and 0.

The **Missing** column was checked against the code on 2026-12-02 by an
agent and corrected in eleven rows where it named things that exist: the
Profiler and frame debugger, mesh LOD, JPEG, TGA and HDR import, cooked
and compressed build assets, asset thumbnails, camera preview, surface
snap, Scene icons, side-by-side Scene and Game, physics diagnostics, joint
motors, several camera outputs, Recent Activity and several AI apps at
once. The levels were not changed: they are the reviewer's, and several
rows are due a new judgement at the next review. A subsequent source and
acceptance review raised profiling to level 2. In the independent Linux
check at `bcd96392`, the reviewer identified the slow callback, opened its
source line and selected its owner.

### Breadth-first queue

The agent's proposed order on 2026-12-02, after the user reaffirmed
breadth first; the user may reorder it. One area at a time, each to the
sufficient state in [DIRECTION](../DIRECTION.md) (level 2), then the next.
Refinements of usable areas wait in the Inbox for a later pass.

1. Localization: string tables, a language setting, localized Canvas text. Runtime string lookup landed in `P5B-52` and project CSV files in `P5B-64`. `P5B-73` adds authoring those files by hand and through MCP.
2. 2D: sprites with sorting, an orthographic 2D workflow, 2D colliders. Done to the first step in `P5B-53` (the Sprite Renderer); sheets, animation and sorting order in `P5B-65`; a 2D physics workflow on frozen axes in `P5B-71`; tilemaps in `P5B-79`; sorting layers wait for a later pass.
3. Timeline: activation, audio and camera tracks. Done in `P5B-67`, which also lets the runtime switch objects on and off without Lua modules.
4. Navigation: an edit-time bake with an overlay, ground under roofs. The Play overlay is done in `P5B-56` and the edit-time outline in `P5B-69`; ground under roofs needs a multi-level grid.
5. Terrain: sculpting and texture layers in the editor. Sculpting is done in `P5B-57` and painted texture layers in `P5B-66`.
6. Extensibility: packages of assets and scripts shared between projects. Done to the first step in `P5B-54`; editor scripts in `P5B-68`, `P5B-81`, `P5B-85` and `P5B-86`.
7. Shaders: textures in material shaders. Done to the first step in `P5B-55` (the Base Color texture); every map and named parameters in `P5B-70`.
8. Networking: a first replicated session on one machine. Done to the first step in `P5B-63` (host, join, messages) `P5B-72` (Net Sync) `P5B-82` (spawns), `P5B-84` (values) `P5B-90` (discovery) and `P5B-91` (Dynamic bodies).
9. Visual scripting. Files run in `P5B-60`; the list editor in `P5B-62`.

Every item above has its foundation, delivered in Phase 5B. On the
2026-12-03 scorecard Networking stays at level 1 until a session is shown
between two machines. The user rated Shaders 2 on 2026-12-03. Terrain moved to 2 when
`P5B-103` (a blank terrain, sculpting on Edit → Undo) landed, as the user agreed. The other items are at level 2. Their remaining
depth, such as a node canvas, a full 2D toolset and production networking,
stays in the Phase 6 list and the Inbox. The user's phase order is
unchanged.

The user clarified on 2026-12-02 that a localization foundation is sufficient
for now. P5B-73 provides shared authoring. Further language features wait for a later pass.
P5B-74 added terrain foliage. Foxglove Ridge demonstrates painting and erasing a stand by hand or through MCP.
The current navigation, timeline and terrain refinements remain in the Inbox.
P5B-75 added isolated prefab editing. Builds resolve the current assembly in every included scene. P5B-76 raised Navigation and AI to level 2 in the coordinator’s assessment. Guard Patrol matched editor and relocated Linux player positions at six simulation ticks, including pursuit and return. A later Motion candidate is masked animation layers, so a
character can gesture with its upper body while its legs keep running.

Windows export and authoring stay behind the physical Windows evidence.

The Phase 4 review reproduced 905 Rust tests, 28 Python tests and 11 native
Vulkan probes. In a fresh relocated folder, Level 1 completed with 10/10
coins; the native MCP replay reached its results screen at tick 268.
The independent review of the six menu states and the editor captures found
two presentation issues: exported games show developer controls, and Game
Stats covers Canopy's HUD. Both are in [BACKLOG](../BACKLOG.md#inbox).

### Second queue (2026-12-03)

Proposed by the agent from features Unity and Unreal have and Rot has no
code for; the user approved this order on 2026-12-03. One first step
each, two to four at a time, one per area. An area gets no second
package until the queue has been through once.

1. Root motion. Landed in `P5B-106`.
2. Nested prefabs and prefab variants. Nesting landed in `P5B-104`; variants wait for a later pass.
3. Decals. Landed in `P5B-105`.
4. Depth of field and auto exposure. Landed in `P5B-107`.
5. Two-bone IK for feet and hands. Landed in `P5B-109`.
6. Additive scene loading. Landed in `P5B-108`, without streaming.
7. Material instances. Landed in `P5B-110`.
8. Ragdolls. Landed in `P5B-111`.
9. Diffuse light probes. Landed in `P5B-113`.
10. Version control status in the editor. Landed in `P5B-112`, read-only.
11. Vehicles. Landed in `P5B-115`.
12. An in-editor test runner. Landed in `P5B-114` as running every scene's Play Check; tests written in Lua would reverse the Play Check decision and wait for the user.

FBX import: on 2026-12-04 the user chose a reader written in this
repository ([decision](../decisions/2026-12-04-own-fbx-reader.md)); its first
step, static models, landed in `P5B-117`. Skinning and animation follow.

Left out by the agent: volumetric fog, motion blur, area lights, morph
targets, retargeting and a Game UI Dropdown.

## Closed phases

**Phase 1 — Shell: the editor feels right.** Closed 2026-11-19, reopened
2026-11-27, and closed again after the six-task walkthrough on 2026-11-29.
*Exit:* a Unity user completes the six-task walkthrough in the
[editor comparison](../research/EDITOR-WORKFLOW-COMPARISON.md) without help, by
hand. Every surface passes the
[UI checklist](../UX-STANDARDS.md#10-ui-review-checklist).

**Phase 2 — Core: real scenes.** Closed 2026-11-26. Objects with components,
free parenting, text scene files, assets as files, glTF import, prefabs,
scripts as files, general MCP tools, one-click Build.

**Phase 3A and 3B — Look.** Closed 2026-11-26. PBR materials, sky and
image-based lighting, transparency, culling and instancing, clustered
lights, shadows, fog, post-processing, debug views. `R-01` repaired its
probes on 2026-11-27.

**Phase 4 — Play: real games.** Complete. The Linux export of
[Canopy Crossing](../../examples/rot-platformer/README.md) contains a title
and three courses with animated locomotion, two enemy types, checkpoints,
menus, audio, particles, camera blending and persistent settings/progress.
The user saved an editor edit, finished Level 1 with a controller, and confirmed Build and Run.
*Exit:* a third-person platformer (animated character, enemies, pickups,
menus, sound, gamepad) built in the editor and shipped, reviewed by the
strongest available model and played by the user.

