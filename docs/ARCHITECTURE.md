# Architecture: where things live and how to change them

Read this before your first code change. It is a map, not a specification.
Checked against the code on 2026-11-27. When it disagrees with the code, the
code wins: correct this file in the same commit.

## 1. Crates

| Crate | Owns | Start in |
| --- | --- | --- |
| `rot-scene` | The scene data model, validation, save and load, Undo transactions, prefabs, input actions, animation data, scene-wide display settings | `component_scene.rs` (`ComponentScene`, `ObjectNode`, `Component`), `component_session.rs` (edits and Undo), `component_prefab.rs`, `input.rs`, `animation.rs`, `surface.rs`, `draw_frame.rs` |
| `rot-assets` | Importers, the project `Assets/` folder, sidecar `.rotmeta` files, the rebuildable cache | `lib.rs` (OBJ, limits), `glb.rs`, `glb_catalog.rs`, `texture.rs`, `audio.rs`, `project_files.rs`, `project_materials.rs` |
| `rot-render` | The wgpu renderer on Vulkan and every shader | `lib.rs` (pipelines, viewport), `surface.wgsl` (lit shading), `cluster_gpu.rs`, `shadow_gpu.rs`, `ibl_gpu.rs`, `post_gpu.rs`, `component_preview.rs` (scene to draw data), `profiler.rs` (per-frame viewport receipts; the 300-frame recorder and chart the editor and a Development Build share), `frame_debugger.rs` (armed frame captures) |
| `rot-behavior` | The game runtime: tick loop, Lua, physics, animation, audio cue requests | `component_runtime.rs` (tick), `lua_component.rs` (Lua API), `lua_modules.rs` (project module loading and reload dependencies), `component_lifecycle.rs` (activation and teardown), `physics.rs` (Rapier), `animator.rs`, `audio.rs` |
| `rot-app` | The window host shared by editor Play and the player: input events, gamepad polling, HUD drawing, audio output, the network driver, package loading | `host.rs`, `gamepad.rs`, `hud.rs`, `audio.rs`, `net.rs`, `creation.rs` |
| `rot-player` | The shipped game binary | `player.rs` |
| `rot-editor` | The editor | `scene_editor/component_chrome.rs` (menus, toolbar, status bar), `scene_editor/component_workspace.rs` (`command()`), `scene_editor/component_dock.rs` (the docked panels, layouts, `layout.json`, and the Hierarchy and Inspector bodies), `scene_editor/dock_layouts.rs` (Maximize Panel and saved named layouts), `scene_editor/profiler.rs` (the Profiler pane and script attribution), `scene_editor/frame_debugger.rs` (render event inspection), `workspace.rs` (`Action` registry, shortcuts, Preferences), `strings.rs`, `ui_kit/` |
| `rot-mcp` | The STDIO adapter that AI apps launch | `main.rs`, `tool_catalog.rs`, `component_tools.rs` |
| `rot-support` | Shared platform code: OS directories, local IPC, trust tokens, discovery, game and editor Play saves and the thread that writes them | `platform/`, `trust.rs`, `discovery.rs`, `save_data.rs`, `save_format.rs`, `save_writer.rs` |

`third_party/` holds patched copies of `mlua`, `wgpu-hal`, `egui-winit`, `egui_tiles` and
`transform-gizmo`. Read the crate's `ROT-PATCH.md` before touching one.

The [rendering direction](RENDERING.md) traces the current colour pipeline from texture import to the framebuffer, the boundaries for artistic extensions, and how future SDR and HDR paths will be qualified.

## 2. How a game runs

The editor's Play and the shipped player run the same runtime.

- **Play in the editor:** `rot-editor/src/behavior_worker.rs` owns one worker
  thread that holds a `rot_behavior::Engine`. The editor sends it the scene
  and live edits and receives draw frames.
- **Shipped game:** `rot-player/src/player.rs` reads `app.json` and the scene
  from the build folder and drives the same `Engine`. Build stages binary
  scenes and resolved mesh buffers on its worker and copies verified entries
  from the disposable project cook cache when available. Creation manifests
  still dispatch older JSON scenes, OBJ files and resolved model meshes.
- **Scene changes:** Project Settings orders the scenes in a build. The export
  writes their IDs, filenames and manifests to `scenes-in-build.json`.
  `rot-behavior/src/scene_flow.rs` commits Lua requests and session globals.
  The player prepares the next scene on a worker. The editor loads saved
  destinations on its behavior worker and retains the open editing document.
- **Scene views:** `scene_editor/scene_view.rs` holds what belongs to one
  view, `scene_editor/scene_views.rs` the up to four of them: the one in use
  is `ComponentWorkspace::view`, and the others take its place while they
  draw. `scene_editor/dock_views.rs` has their panes and Four Views, and
  `rot-render/src/still_image.rs` keeps the image of an unused view.
- **Simulate** is Play with a flag: `behavior_worker/simulate.rs` hides the
  player and the network from the run, `behavior_ui/simulate.rs` says which
  kind of run it is, and `scene_editor/apply_play_values.rs` copies running
  values to the scene.
- **Version control:** `scene_editor/version_control/` runs the user's `git`
  through one door (`run.rs`), on threads of its own; `repository.rs` refuses
  a repository whose own settings run programs, `commit.rs` and `discard.rs`
  write, `staged.rs` works on copies of Git's index, `kept.rs` exchanges
  files without losing one. The pane is
  `scene_editor/version_control_pane.rs` and the files named after it.
- **Prefab Mode:** `scene_editor/component_prefab_stage.rs` parks the host
  session while the draft uses the normal editing tools. Publishing commits the
  asset and its linked instances together. `component_build/placed_prefabs.rs`
  pins current assets and resolves them in transient copies of saved scenes.
- **Play tests:** `rot-behavior/src/play_test.rs` steps a game for a test in
  a project's `Tests/` folder. The test is a coroutine in a Lua state of its
  own (`play_test/script.rs`), with an editor script's globals and limits;
  each wait gives back the ticks to step, with the input the test holds
  (`play_test/input.rs`). It never runs inside a tick, so what it reads
  (`play_test/read.rs`) is committed. A component's field is read through the
  getter a game script uses (`component_read.rs`), for `RUNTIME_FIELDS` only.
  A scene the game loads starts in `scene_change.rs`, which Play Checks use
  too; the caller of `run_play_test` prepares the scene file. Only play tests
  bring the clips of kept objects along, so saved Play Checks keep their
  results. A script of a kept object is named as in the scene it came from.
  Run All and `--test` run them from `play_checks/suite/play_tests.rs` in
  `rot-editor`, which reads `Tests/` and prepares each scene as Play does.
  `component_play_tests.rs` writes the starter and opens a failed test.
- **Script debugger:** `rot-behavior/src/debug.rs` stops Lua and copies the
  stop; `coroutine_hooks.rs` arms coroutines that wait when it attaches in
  mid-run. `behavior_ui/runtime_debug.rs` holds the editor's own Play. For a
  running Development Build, `rot-app/src/debug_link.rs` has the game's
  `Port` and the editor's `Debugger` over the Profiler's link,
  `debug_wire.rs` the stop as text, `debug_scripts.rs` the scene's scripts,
  and `scene_editor/component_debugger_attach.rs` the pane's side.
- **Several scenes open:** `ComponentWorkspace::session` is always the active
  scene. `scene_editor/open_scenes.rs` holds the others as parked documents,
  the same type Prefab Mode parks (`parked_document.rs`), and
  `open_scenes_switch.rs` swaps one in. Object IDs may repeat between files,
  so what another scene draws has IDs of its own. `component_scene_move.rs`
  in `rot-scene` moves objects as one Undo step in both sessions. Play bakes
  the others as additive parts (`ComponentScene::open_parts`).
- **Hierarchy folders** (`component_folders.rs`,
  `component_session_folders.rs`) are the scene's own `folders`, not objects.
  `without_folders` takes them out of what runs.
- **World Parts:** `rot-scene/src/world_part.rs` holds the component and its
  distance rule. `rot-behavior/src/component_parts.rs` decides from the last
  committed tick what comes and goes, `world_part_job.rs` makes a part ready
  on another thread, and the placing tick is fixed beforehand and waits for
  it. Placing and removing are spawns and destroys in `component_topology.rs`,
  committed with the scripts' own; when a part fails the tick is committed
  without it. `part_ledger.rs` knows which part an object came with and what
  saves hold of it. A part's scene is baked as for `host.load_additive`. The
  host's `PartAssets` (`part_assets.rs`) reads what only that part uses on the
  same thread. The runtime takes in the meshes and clips before the placing
  tick and drops them once unused; `PartFiles` (`rot-app/src/creation/part_files.rs`)
  reads a build's files and `rot-player/src/player/held_parts.rs` holds the
  textures and sounds.
- **Assets by address:** `rot-assets/src/project_addresses.rs` reads the
  addresses, `rot-editor/src/scene_editor/addressed_assets.rs` finds what each
  one uses (by the rule in `rot-scene/src/asset_needs.rs`) for a build and for
  Play, and `rot-app/src/creation/addressed_files.rs` reads a build's
  `addressed/`. `rot-behavior/src/asset_loads.rs` decides when a
  script is told and when files go, `component_assets.rs` joins them to the
  running scene, and `lua_assets.rs` is `host.assets`. See
  [the decision](decisions/2026-12-30-assets-by-address.md).
- **Changing and applying prefabs:** `component_prefab_swap.rs` plans Change
  Prefab and `component_prefab_apply.rs` applies a value to a chosen prefab.
  Children an instance added or removed are listed on its link
  (`component_prefab_members.rs`), recorded by scene edits and carried
  through a refresh (`component_prefab_children.rs`), and applied to a
  prefab (`component_prefab_children_apply.rs`).
  `component_references.rs` is the one walk over the IDs a component names.
- **Script prefab references:** `script_prefab_assets.rs` resolves stable
  prefab IDs and their dependencies for Play, Play Checks and Build.
  `component_topology.rs` materializes each instance and
  `component_population.rs` stages its runtime scripts and animation.
  `component_changes.rs` adds and removes single components in the same
  rebuild; `rot-scene/src/component_edit.rs` checks each one by scene rules.
- **Audio:** Audio Source transport and one-shot commands commit in
  `rot-behavior`. Draw frames carry world-space emitters and the listener.
  Editor Play and the player deliver committed commands to the shared
  `rot-app` Kira mixer and refresh poses as frames are presented.
  The beat clock is counted twice with the arithmetic in
  `rot-scene/src/audio_beat.rs`: in ticks for scripts
  (`rot-behavior/src/source_audio/beat.rs`) and in samples for what is heard
  (`rot-app/src/audio/beat.rs`). Kira's own clock starts a sound at the edge
  of a 128 frame block, so a voice works out the frame its beat falls on and
  starts there. A commit is read by the audio callback as a whole or not at
  all, so sounds sent together start together.
- **Particles:** `rot-behavior/src/particles.rs` commits CPU emission and
  simulation after successful runtime updates. Game and the player use its
  shared draw frame, and the selected Scene-view preview uses the same
  simulator. `rot-render/src/particles.rs` submits each system in the
  transparent pass with depth testing and scene fog. A system that
  Simulates on GPU is only counted there (`rot-scene/src/particles/gpu_run.rs`);
  `rot-render/src/particles_gpu.rs` runs its ticks once for every view.
- **Sprites:** a sheet cell is the sprite material's texture transform
  (`rot-scene/src/sprite.rs`). `rot-behavior/src/sprite_animation.rs`
  advances Animation and script changes beside particles and publishes a
  `SpriteFrame` side table only while a cell or flip differs; the draw
  plan's own table holds non-zero Sorting Orders. The renderer sorts
  blended draws by Sorting Order, then depth.
- **2D Rigs:** a `.rig2d` file (`rot-assets/src/rig2d.rs`) is a mesh asset
  in the space of the built-in Plane, so a sheet cell or an atlas page maps
  it as it maps the Plane. The sprite's object carries an ordinary `skin`
  whose joints are the bone objects, and `rot-scene/src/sprite_rig.rs`
  makes its matrices: joint, inverse bind, then the sprite's own size.
- **World Canvas:** `rot-scene/src/game_ui_world.rs` keeps Canvases in the
  world in a plan of their own, with each object's place in the draw frame.
  `rot-render/src/world_ui.rs` has egui's renderer paint each into a cell of
  a mipmapped texture, only when its content changes, and draws the cells as
  quads sorted with the blended draws. Meshes in a pass with depth were
  measured too: no mipmaps, no fractional clips, and other blending.
- **Water:** `rot-scene/src/water.rs` lowers a surface to the built-in
  Plane with a blended material carrying the engine's own material
  shader (`WATER_SHADER`, one source for every water; values are
  parameters). `Water::height_at` evaluates the same waves for Lua;
  `rot-render/src/water_shader_tests.rs` runs the WGSL on the CPU to
  keep the two equal. `rot-scene/src/water_volume.rs` says which Water holds
  a point, for `Water:contains` and for the pass that draws a view under
  water (`rot-render/src/underwater.rs`), which runs before every other
  effect and only while the near plane may be in one.
- **Light shafts:** `rot-render/src/light_shafts.rs` draws the light in the
  scene's fog after the view under water. Its shader is put together from
  parts of the surface shader's own files, so shadows and Cookies have one
  source. `light_shafts_probe.rs` holds it to a CPU sum.
- **Screen reflections:** `rot-render/src/screen_reflections.rs` runs between
  the opaque and the blended draws. `surfaces.rs` beside it draws the meshes
  that mirror a second time, with a shader cut from the surface shader, to
  learn what each pixel mirrors; the rest reads that picture through
  `surface_at` alone. `reference.rs` is the same march on the CPU.
- **Terrain:** `rot-assets/src/terrain.rs` reads a `.terrain` height file
  and builds its mesh. `parse_mesh_source` picks it by extension for
  import, packaging and the player. `terrain_shape.rs` beside it holds the
  noise, stamps, erosion and paint rules, in arithmetic that gives the same
  file on every machine. `terrain_remesh.rs` brings a mesh up to its ground
  after a stamp, for the rows that changed. `terrain_resample.rs` gives ground
  another size or grid, and `terrain_join.rs` carries it on beside an edge
  or changes edges to meet the terrains beside them.
  `scene_editor/terrain_settings_window.rs` finds those terrains and hands the
  work to the asset worker. `rot-scene/src/foliage.rs` stores
  immutable local placements. Scene and Play append one prototype row per
  visible group after ordinary meshes and sprites. The renderer expands
  them into instances, and the Inspector and MCP share the terrain stamp
  transaction in `scene_editor/component_foliage.rs`.
  A terrain is drawn in chunks: `rot-render/src/terrain_chunks.rs` gives a
  chunk's triangles for its step and its neighbors', `terrain_detail.rs`
  finds on a worker how far each step departs from the full ground and lets
  a camera choose, and `terrain_draw.rs` gives each terrain a draw group of
  its own, with one index buffer in each view and the ranges a pass draws.
  Only indices change, so physics, picking and bakes keep the full mesh. See
  [the decision](decisions/2026-12-31-terrain-detail.md).
- **Timeline:** `rot-scene/src/timeline.rs` holds the tracks and samples a
  pose; `rot-behavior/src/timeline.rs` advances playing timelines at the
  start of each tick, before animators and scripts, and stages their
  activations and camera cuts as script writes (`TimelineWrites`), so a
  scene with no script rebuilds its population without Lua modules.
  `rot-scene/src/timeline_preview.rs` evaluates authored poses, visibility
  and shot changes for the docked Timeline, Game and MCP without ticking Play.
- **Render Sequence:** `rot-player/src/render_sequence.rs` plays a game off
  screen from a Timeline's start to its end. `rot-app/src/sequence.rs` holds
  the exact times, `rot-app/src/host_offscreen.rs` draws and reads back,
  `rot-render/src/accumulate.rs` averages samples, and
  `rot-assets/src/picture_sequence.rs` writes PNG and WAV files. The window in
  `scene_editor/component_render_sequence.rs` starts the player and reads its
  progress lines. See [the decision](decisions/2026-12-30-render-sequence.md).
- **Navigation:** `rot-behavior/src/navigation.rs` bakes a grid of walkable
  ground from fixed colliders on the first path request and moves Nav
  Agents each tick, after script writes and before the transform commit.
  `navigation_survey.rs` reads the colliders and bakes again only the cells
  a change reaches; `navigation_update.rs` does so on a worker, and
  `navigation_follow.rs` puts the result in place at a tick that depends
  only on the level. See
  [the decision](decisions/2026-12-30-ground-that-follows-the-level.md).
  `nav_preview.rs` bakes the same grids from the scene as authored for the
  editor's Walkable Ground outline, on a worker owned by
  `scene_editor/nav_overlay.rs`.
- **AI Controller:** `rot-scene/src/ai_controller.rs` validates ordered
  patrol rules. `rot-behavior/src/ai_controller.rs` stages decisions and sends
  Nav Agent commands before explicit Lua navigation. The Inspector uses
  `scene_editor/component_ai_controller.rs`. Play Values and component
  inspection read the same committed state IDs from the worker frame.
- **Behavior Tree:** `rot-scene/src/behavior_tree.rs` validates the tree
  and names a node by its index path. `rot-behavior/src/behavior_tree.rs`
  runs inside `AiRuntime` (one Nav Agent command list, staged and committed
  with the AI Controllers) after scripts, so a blackboard value Lua sets
  (`lua_behavior_tree.rs`) is read in the same tick. Can See's cone and ray
  are in `behavior_tree_sight.rs`. `hearing.rs` holds the noises
  `host.ai.noise` makes until the trees run; `behavior_tree_spots.rs` scores
  the points `navigation_sample.rs` gives, from the tick's navigation query
  budget. The Inspector card is `scene_editor/component_behavior_tree.rs`;
  `ai_overlay.rs` draws what a selected agent sees and the spots it scored.
- **Networking:** `rot-behavior/src/net.rs` keeps the session state, the
  inbox and the committed outbox; `lua_net.rs` is `host.net` and delivers
  events before `on_update`. The engine opens no socket.
  `rot-app/src/net.rs` (`NetDriver`, `std::net` TCP, polled once per
  tick) is owned by the player and by editor Play: `set_net_inbox(poll())`
  before a step, `apply(take_net_outbox())` beside the save flush. The
  session state commits on every advancing tick, with or without scripts.
  `rot-behavior/src/net_sync.rs` (Net Sync) poses objects owned elsewhere
  after Nav Agents and stages the owner's `Sync` after the commit; its
  slots follow the population when it is rebuilt.
  `rot-behavior/src/net_spawn.rs` is `host.net.spawn` and the destroy
  rule; the session's table of spawned objects lives in `net.rs`, and
  objects other games spawned join the tick's topology edits before the
  population is rebuilt. The host's driver keeps its own table to check
  clients' spawns, greet late joiners and remove a leaving peer's
  objects. `rot-behavior/src/net_value.rs` is `host.net.set_value` and
  `value`; values live in `NetState` and the host driver keeps the
  session's table, who controls each object, and replays the values
  after the spawns. The driver's `PROTOCOL` (8) changes with any frame.
  Net Sync's Send To is `rot-behavior/src/net_relevance.rs`, another child
  of `net_sync.rs`: after a tick commits, the host's engine decides which
  objects each game is sent and stages `Limit`, `Show` and `Hide`; the
  driver (`rot-app/src/net_relevance.rs`) leaves the rest out of each
  peer's frames. A client keeps what it was told in `NetState::told` and
  switches those objects off through the tick's staged enabled flags;
  `NetHidden` holds the flag scripts set, which the slot keeps until the
  object is shown.
  `rot-app/src/net_fast.rs` is the second path: Net Sync's `Sync` and
  `Anim` and unreliable messages as UDP datagrams on the listener's port
  number, per peer, once a key sent by TCP and a probe, reply, probe
  exchange show it works; TCP otherwise. Its module comment lists what a
  datagram must pass. `Settling` repeats each object's last update by TCP,
  so a lost datagram never leaves an object behind, and an update that TCP
  delivers late is merged by its owner's tick in the engine.
  Net Sync's Host Decides makes the host the one that sends an object's
  pose; the game that controls it sends `Input` and gets `Answer`, both by
  the fast path (`rot-app/src/net_predict.rs`). `component_predict.rs` runs
  each object's `on_predict` after coroutines, in the role the session
  gives this game; `lua_predict.rs` is the environment a run gets, loaded
  anew each time; `predict_net.rs` holds the host's queue and allowance,
  the playing game's history and the glide; `net_predict.rs` holds the
  forms of state and input; `physics_predict.rs` the read-only move and
  ray.
  Each side pings each of its connections once a second (`Ping`/`Pong`),
  closes one silent for `IDLE_TIMEOUT` (5 s) as if its socket had closed,
  and once a second hands the engine a `NetEvent::Quality` with each
  connection's median round trip and the bytes a second sent and
  received; `NetState::stats` turns it into `host.net.stats()` and the
  Stats overlay's Network row. The driver reads time from a `Clock` that
  this crate's tests hold still and advance.
  A Dynamic body with Net Sync that another game controls is driven:
  `NetSyncRuntime::drive_bodies` switches its Rapier body to kinematic
  position-based in place before the physics step
  (`rot-behavior/src/physics_net.rs`), it follows the staged pose and is
  not written back; `Sync` carries the controller's velocities, which a
  body keeps when control arrives.
  Net Sync's Sync Animator is `rot-behavior/src/net_anim.rs`, a child of
  `net_sync.rs` sharing its slots: before Animators step,
  `follow_animators` merges `Anim` updates and, two send intervals after
  one arrives, writes it into the followed Animator's state, which then
  steps with `animator::step_following` (no transitions, no Root Motion);
  after commit `animator_sends` stages the owner's `NetCommand::Anim`.
  `host.net.send_to` is `ObjectMsg`, relayed like `Msg`; each listening
  script's `on_net_message` runs from
  `rot-behavior/src/component_net_messages.rs` after `host.on` dispatch.
  `host.net.load_scene` is `Scene{g}` from the host, `Loaded{g, error?}`
  from each client and `Ready{g, waiting}` from the host. `g` numbers the
  session's loads; the host keeps each peer's last `Loaded` and ignores
  its object, value and message frames until it matches, and a game
  sends none between hearing a load and `NetDriver::scene_ready`. A poll
  ends at `NetEvent::LoadScene`; the tick that hears it commits, then
  `Runtime::take_scene_request` returns `SceneRequest::NetLoad`, and the
  player or editor Play installs the scene from
  `Runtime::net_scene_session_for`, keeping its driver.
  `SCENE_LOAD_TIMEOUT` (30 s) bounds the wait and suspends the idle
  timeout for a loading game. A game that joins after a load gets
  `Scene` in its greeting and is announced at its `Loaded`.
  `rot-app/src/net_discovery.rs` finds games on the local network: UDP on
  port 47,777, a 32-byte request to the IPv4 broadcast address and
  `127.0.0.1`, and an answer of at most 78 bytes from an announcing host.
  Requests and answers carry `PROTOCOL` and a game key, FNV-1a of the
  build's game name (the project folder's name), which the player and
  editor Play pass in through `Discovery::for_game`. Tests use
  `Discovery::with_targets` so they search only loopback.
- **Screen-space UI:** `rot-scene/src/game_ui.rs` flattens Canvas
  objects in draw order. The shared `rot-app` painter lays out that plan in
  Game and the player, beneath the legacy HUD. The stopped Game pane's
  **Edit Canvas** tool (`component_canvas_design.rs`) uses optional geometry
  capture from that same paint pass for clipped picking and handles. A drag
  previews one Rect Transform against the existing draw plan, including its
  descendants, then commits one guarded object edit on release.
  `rot-app/src/game_ui_navigation.rs`
  resolves Button hit targets and focus before the native gameplay latch.
  Button, menu and binding events use the behavior transaction in
  `rot-behavior/src/component_ui.rs` without advancing the simulation clock.
- **Dragged Inspector numbers:** `component_field::number` writes its
  unfinished value into a draft that the editor puts back after each frame.
  `component_value_preview.rs` draws from a copy of the scene with that
  value. An overlay that should follow a drag reads `shown_scene()` and
  `shown_stamp()` rather than `session`. A field that keeps its own state
  while dragged is wrapped in `component_field::on_release`.
- **Input Actions** belong to the project: `.rot-project.json` `actions`,
  read with `Observation::input_actions` (`scene_editor/project_startup.rs`)
  or `rot_scene::input::read_project_actions` in tests and tools. A saved
  scene holds none. The page and the `behavior_action*` tools edit the map in
  `scene_editor/component_input_actions.rs` as one project-file Undo step.
  `ComponentScene.actions` is only the runtime copy that Play, Play Checks
  and Build fill from the project map; the cook cache pins it.
- **Gamepads:** `rot-app/src/gamepad.rs` polls gilrs and routes events
  with `PadRouter` (`rot-scene/src/input/pads.rs`): the first pad feeds
  `GamepadFrame.events` for the existing reads, Canvas navigation and
  rumble, and every pad feeds one of four slots. The accumulator resolves
  each slot's actions into the frame's `$pads` entry, which recordings and
  Play Checks keep; `host.gamepad(n)` is `rot-behavior/src/lua_gamepad.rs`.
- **Touch:** the window toolkit sends every finger as a touch event and makes
  the first one the mouse too. `rot-app/src/native_touch.rs` tells those mouse
  events from a real mouse's; `game_ui_fingers.rs` gives one finger at a time
  to the Canvas and marks it. The accumulator follows each finger
  (`rot-scene/src/input/touch.rs`) and writes the frame's `$touches` entry
  while there is one; `host.touches()` is `rot-behavior/src/lua_touch.rs`.
- **On-Screen Controls:** `rot-app/src/game_ui_on_screen.rs` decides which
  finger or mouse holds each stick and button on the Canvas and notes it for
  the input reader of the same frame. The accumulator
  (`rot-scene/src/input/on_screen.rs`) keeps what is held and adds it to the
  action beside its other controls, so a recording holds the action only.
- **Phone sizes and the safe area:** `rot-editor/src/scene_editor/game_phone.rs`
  holds the phones, paints their corners and cut-out over the Game view and
  turns Ctrl and the mouse into touch events before anything reads them. The
  Game view gives `SafePlacer` (`rot-scene/src/game_ui_safe_area.rs`) the edges,
  which moves the anchors of the top elements of a Canvas with Safe Area on;
  painting, input, Fit and Follow read the moved plan. The player has no phone
  and never calls it.
- **Right-to-left text and mirroring:** `rot-app/src/bidi_text.rs` lays out
  text with Arabic, Hebrew or similar letters and gives other text straight to
  egui. `rot-scene/src/localization/direction.rs` says which way a language
  reads; `UiFrame::show_language` swaps in the mirrored plan
  (`rot-scene/src/game_ui_mirror.rs`) before Fit, Safe Area and input read it.
- **The device in use** (Keyboard and Mouse, Gamepad or Touch) is decided in
  the accumulator (`rot-scene/src/input/device.rs`) from physical events, with
  thresholds, and rides in the frame's `$device` entry while it is not the
  keyboard.
  `rot-app/src/game_ui_device.rs` adds the events Canvas navigation took. A
  paused game gets it through `UiInput::DeviceChange`.
- **One tick** is `Engine::step_with_input` (`rot-behavior/src/lib.rs`), which
  calls `step_component_with_input` (`component_runtime.rs`). The tick is
  fixed, 1/60 s by default. In order: input snapshot, physics events from the
  previous step, script `on_start` and `on_update`, coroutines, animation,
  spawn and destroy, physics step, transforms written back, draw frame.
- A script error discards the whole tick. Code that changes state during a
  tick must stage its change and commit at the end, as the existing systems do.

## 3. Files too big to read whole

The **Assets** grid lives in `rot-editor/src/scene_editor/component_assets.rs`.
Its `asset_thumbnails` module renders visible previews from accepted catalog
data on a worker and owns the bounded editor texture cache.

Search these with `grep -n`; read only the section you need.

| File | Lines | Find things by |
| --- | --- | --- |
| `rot-scene/src/lib.rs` | 7,900 | Mostly the legacy v1 to v22 scene. New work rarely belongs here |
| `rot-render/src/lib.rs` | 7,400 | `grep -n "fn \|struct "` then read one function |
| `rot-editor/src/scene_editor/component_workspace.rs` | 6,400 | `fn show_workspace(` (frame), `fn command(` (commands), `fn viewport(` |
| `rot-behavior/src/component_runtime.rs` | 6,200 | `step_component_with_input`, `reset_component`, `apply_live_patch` |
| `rot-behavior/src/lua_component.rs` | 4,000 | `build_host_table`, then the handle types |
| `rot-editor/src/scene_editor/component_mcp.rs` | 3,500 | the operation name string, for example `"scene_components_edit"` |
| `rot-editor/src/scene_editor/component_inspector.rs` | 3,100 | `enum AddComponent`, then the component's name |

Do not grow these files with a new feature. Put a new system in its own
module, the way `physics.rs` and `animator.rs` were added.

## 4. Recipes

Each recipe lists every place a change must touch. Missing one is the usual
way a feature ends up working in the engine and missing in the editor.

### 4.1 Add a component

Model commits to copy: `1c02b15` (Rigid Body) and `2fa2bbb` (Joint, Character
Controller). Run `git show --stat <hash>` to see the full file list.

1. **Data.** `rot-scene/src/component_scene.rs`: add a variant to
   `enum Component`. Every field has `#[serde(default, skip_serializing_if)]`
   so existing scenes still load and unchanged values are not written. Add a
   `validate_<name>_fields` function and call it from scene validation. Fix
   the matches the compiler reports in `component_prefab.rs`, `draw_frame.rs`
   and `rot-render/src/component_preview.rs`.
2. **Runtime.** A new module in `rot-behavior/src/` for the system. Hook it
   into `reset_component`, `step_component_with_input` and `apply_live_patch`
   in `component_runtime.rs`. Stage changes; commit at the end of the tick.
3. **Lua.** For components exposed to Lua, add a handle in
   `rot-behavior/src/lua_component.rs` reachable as `host.self:component("<Name>")`
   with tests in `lua_component_tests.rs`. Document interactions with
   existing Lua handles when a component uses them.
4. **Inspector.** `rot-editor/src/scene_editor/component_inspector.rs`: add it
   to `enum AddComponent` and the list near the end of the file, and draw its
   section with the `ui_kit` property rows. Add its labels to `strings.rs`.
5. **Play Values and multi-edit.** `component_live.rs` and `component_multi.rs`.
6. **AI apps.** `component_mcp.rs` handles `scene_components_edit` by parsing
   a `ComponentInstance`, so a new variant is accepted once step 1 is done.
   Add the wire type, field kinds, defaults and ranges to
   `rot-scene/src/component_catalog.rs` and extend its serialization test.
   Clients can read these through `rot_tools` by describing `topic:components`.
   Check the component edit schema and the size of the tool list.
7. **Player.** `rot-player/src/player.rs`: add a test that a scene using the
   component runs in the player.
8. **Tests.** One round-trip and validation test in `rot-scene`, one runtime
   test in `rot-behavior`, one editor command test through
   `editor.ai_command("session", "scene_components_edit", &request)`.
9. **Guide.** A section in the [creator guide](guide/README.md) and, for Lua,
   `docs/LUA-API.md`.

### 4.2 Add a Lua function or handle method

`build_host_table` in `rot-behavior/src/lua_component.rs` registers `host.*`
functions. Handle methods are registered next to each handle type. Read state
from the tick-start snapshot and write through the staged buffers. Add a test
in `lua_component_tests.rs` and a signature row in `docs/LUA-API.md`. Add a
new handle type to the registration drift test in `lua_api_docs_tests.rs`.

### 4.3 Add an editor command

1. `rot-editor/src/workspace.rs`: add the variant to `enum Action`, to
   `Action::ALL`, and give it a label and a default shortcut.
2. Handle it in `ComponentWorkspace::command()` in `component_workspace.rs`
   with an explicit arm; the match has no `_ =>`, so the compiler lists what
   is missing. It returns `Handled::Done`. Put anything longer than a few
   lines in `scene_editor/component_commands.rs`. The tests there fail for a
   command with no handler and for one with no menu item.
3. Add the menu item in `component_chrome.rs` (or `create_menu`,
   `window_panel_items`) with `menu_action`, which shows the shortcut, and
   allow it in `scene_editor/palette.rs`. Retiring a command: delete it and
   add its stored name to `RETIRED_ACTIONS` in `workspace.rs` so an old
   preferences file still loads.
4. If AI apps need it, route the MCP operation to the same function.

Rename, Duplicate and Delete act on the pane in use.
`scene_editor/component_edit_target.rs` notes that pane and sends them to
the objects or the asset. Code that selects objects calls `leave_assets()`,
which ends the asset selection and gives the objects the keys.

### 4.3a Editor scripts

`<project>/Editor/*.lua` files become Tools menu and palette commands.
`rot-behavior/src/editor_script.rs` runs one in the gameplay sandbox with an
`editor` table and the closed `EDITOR_SCRIPT_OPERATIONS` list.
`rot-editor/src/scene_editor/editor_scripts.rs` lists the files, routes each
call through `route_ai_command` in `component_mcp.rs` (the MCP routing,
without `note_ai_edit`), then joins the run into one Undo step with
`ComponentSession::squash_history_since`
(`rot-scene/src/component_session_history.rs`) or undoes it on error.
`inspect_editor_script` reads a file's `arguments` and `inspector` tables
once per file text; `editor_script_dialog.rs` and `editor_script_buttons.rs`
draw from that data, and a chosen run starts at the next frame. To
let scripts use another operation, add it to the list only if it changes
nothing outside the open scene. The exceptions are `scene_prefab` (save
and apply, checked in `Host::check_prefab_call`; its file edits travel in
the joined history entry) and `editor.write_asset`/`read_asset`, which go
through `editor_script_files.rs`: path checks on the real folder, writes
staged as hidden temporary files and renamed into place only when the run
succeeds, and rolled back otherwise. Undo does not touch those text files.
`editor_script_reload.rs` reloads scripts after the Assets watcher
(`platform/watcher.rs`, which also watches `Editor/`) counts a save. A file's `gizmos.draw` runs through
`rot-behavior/src/editor_gizmos.rs` (draw only, no `editor` table) from
`editor_script_gizmos.rs`, which caches the shapes and handles per scene,
asset, selection and script change; `script_gizmos_paint.rs`, a child of
`component_collider.rs`, paints them. `script_handles.rs`, also a child of
`component_collider.rs` so it shares the collider tool's `Projector`, hit
tests and drags the handles; its `scene_pointer_tools` asks it before the
collider tool, vertex snap and the transform gizmo, and a release queues
`gizmos.on_handle` through `run_editor_handle` as an ordinary run.
`editor.copy_asset`, `move_asset`, `delete_asset` and `create_material`
stage in `editor_script_file_moves.rs`, a child of `editor_script_files.rs`,
and commit after the text files with no-replace renames. See
[the decision](decisions/2026-12-02-editor-scripts.md).

A file's `import(asset)` chooses settings for new files.
`rot-behavior/src/editor_script_import.rs` calls it,
`scene_editor/import_scripts.rs` runs the project's scripts in order, and
`rot-assets/src/project_first_import.rs` (the `ImportRules` trait) checks
what they chose before a sidecar is written and remembers refused files.
They run on the asset worker (`project_assets.rs`), which gets the scripts
only once a person allowed them (`editor_script_permission.rs`).
**Apply Import Scripts** (`component_asset_scripts.rs`) asks the same scripts
about imported textures and sounds: `rot-assets/src/project_import_plan.rs`
turns the answers into edits, and `component_asset_batch.rs` makes them one
Undo step. An app's `asset_import` asks them in `finish_asset_write`, before
the import is prepared (`rot-assets/src/project_import_request.rs`).

A file's `build.before` and `build.after` run once for each build.
`rot-behavior/src/editor_script_build.rs` calls them and
`component_build/scripts.rs` holds the rules for the files `after` adds.
`publish_output` runs `before` ahead of staging and `after` when every file
of the build is staged. Play's players use `cook` alone, so they run neither. A command-line build
(`build_observed`) runs these and `import` only with `--scripts run`.
See [the decision](decisions/2026-12-31-import-and-build-scripts.md).

### 4.3b Run a hosted agent turn

On Linux, `scene_editor/agent_panel.rs` owns the docked conversation and
`agent_panel/process.rs` supervises one provider CLI process group per turn.
`scene_editor/connection/panel.rs` registers an ephemeral named peer with
the resident bridge and passes the current locator and frozen binding to
`rot-mcp --panel`. This mode has no discovery path. The adapter waits for
the standard editor approval before sending any operation. Closing the
panel, Stop or changing documents revokes this peer before new dispatch.
See [the decision](decisions/2026-12-04-in-editor-agent.md).

### Game frame capture through MCP

`scene_editor/component_capture.rs` owns capture tickets and the visible
viewport readback. `component_offscreen_capture.rs` pins the document,
assets and paused Play frame for an inactive Game capture or a Canvas-only
Game capture. It uses the same frame selection as Game. Camera captures
register their world packets with the visible view packets in `rot-render`.
Canvas-only captures lay out the overlay at the pane's content size and
scale before fitting it onto black. An inactive Canvas uses the project
window and Game aspect. Both paths use a private, bounded readback target.

### 4.4 Add user-facing text

Every string is a key in `enum Text` in `rot-editor/src/strings.rs` with Plain
wording and optional Rot wording. No inline string literals in panel code.
The one exception is a tutorial: its titles and sentences are in its file in
`rot-editor/assets/tutorials/`, read by `scene_editor/tutorial.rs`. A label in
a sentence is its key, as in `Choose {ComponentAdd}.`, so it follows a rename.
A control that a step points at calls `mark_for_tutorial` where it is drawn;
`every_target_is_drawn` fails without it.

### 4.5 Add a scene-wide setting

Add an optional field to `ComponentScene` (as `gravity` and fog were added),
validate it, show it in Scene Display or Project Settings, and accept it in
the `scene_display_set` MCP operation.

### 4.6 Change rendering

Shaders are `rot-render/src/*.wgsl`. A change that alters what is drawn needs
a GPU probe: an `#[ignore]` test that renders offscreen and reads pixels back,
like `shadow_gpu.rs::gpu_skinning_probe`. Use `i32` or `u16` arithmetic when
comparing pixel values; `u8` addition overflows. Run every probe with
`python3 scripts/check.py --gpu`.

Some probes draw by hand (`material_probe::render`, `shadow_probe`). When a
shader gains a vertex stream or a binding, bind it in those probes in the
same package. A draw with a missing stream is a validation error that draws
nothing, and the probe then reads black.

### 4.7 Platform code

Sockets, processes, file dialogs, file watching, OS directories and audio
devices go behind `rot-support/src/platform/` or `rot-editor/src/platform/`.
Do not add `#[cfg(target_os = "linux")]` inside feature code. A feature that
exists only on Linux must say so in its brief. Game networking is the
exception: its TCP and UDP code uses only portable `std::net`, so it stays
in `rot-app/src/net.rs` and `net_discovery.rs`.

## 5. Legacy code

These still compile and must not be extended. New work never depends on them.

- **Legacy scenes.** `rot_scene::Scene` in `rot-scene/src/lib.rs` is the v1 to
  v22 format with caps such as 256 objects. It exists so old files upgrade on
  open. The live model is `ComponentScene`.
- **Legacy scripts.** A script whose module defines `update(...)` and returns
  a table uses the old model with numbered host API versions
  (`rot-behavior/src/lib.rs`). The live model is a module that defines
  `on_start`, `on_update` and the event callbacks.
- **Legacy MCP operations.** Names such as `scene_light_set` and `hud_label_set`
  remain callable through `rot_tools`. New surface goes on the general tools.

## 6. Rules that follow from this

- Keep one current format per file type. Update bundled projects and fixtures
  with format changes.
- No `_ =>` arm on a match over `Component` or `Action`. Let the compiler list
  what a new variant must handle.
- Limits are generous safety limits on untrusted input, not design limits.
  A limit a normal project would hit is a defect.
- Measure in a release build with the limits the player ships with
  (`Limits::default()`), not with raised test limits.

## 7. Decisions

Moved from the parity plan on 2026-12-04.
These remove the structural reasons the prototype could not reach parity.
Each is the default unless the user objects. There are no external users
yet, and on 2026-11-17 the user chose a rename with no backward
compatibility, so these favor a clean result over compatibility with old
files. The sections above map them onto the code.

**A1. Objects with components.** A scene is a tree of objects. Every object
has an id, a name, an enabled flag, a parent, a local transform and a list
of components. Use a closed Rust enum of component types with serde tags,
not a general ECS; the runtime keeps its own flat arrays for speed.

**A2. One evolving text format.** Scene, prefab and material files are
readable, diff-friendly text with stable ordering. During current
development, the user allows changes that break compatibility with older
projects (2026-12-10). Choose the simplest current format and update the
bundled projects and fixtures. Undo history stays in the session.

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
