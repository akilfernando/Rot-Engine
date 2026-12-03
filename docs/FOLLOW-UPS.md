# Follow-ups by area

What finished packages left out and what nobody has verified. Read the entry for an area before planning work in it. Add a leftover here when a package closes; findings that need ordering or action go in the [backlog Inbox](BACKLOG.md#inbox). Remove a line when it is done or checked.

## Left out and unverified, by feature

- Audio effects next: reverb size and decay, echo time and feedback, EQ, effects on Master, a mixer panel, snapshots. Bus effects are measured in rendered audio by tests but nobody has listened to them, and no build with one was captured.
- Material shaders next: graph texture nodes, Animate Materials in the Game view's edit preview and remembering it, emission on Unlit, Legacy SDR, more graph outputs. `normal_texture` was not probed on the GPU; the parameter and texture rows sit below the dialog's first screen; the help line names only `base_texture`. Materials draw plain until a worker compiles the shader; a new mesh kind compiles on first draw. Unchecked: idle repaint. Thumbnails (`asset_thumbnails/render.rs`) show no functions. The shader box: injected keys only.
- Build next: profiles, a development build, a size report in the Build card, an installer. `rot-editor --build`: debug binary, Linux only; the dialog does not refuse a destination inside `Assets`; it adds the `ctrlc` crate (helper's choice).
- Toggle next: dropdowns; `set_on` ignores the group.
- Packages next: an MCP tool, picking single assets, dependencies outside the folder, Windows. Native dialogs not driven.
- Editor scripts next: rebinding script shortcuts (no native key press was sent, P5B-86), one pane per script, a file watcher, MCP access. Script Panels: keyboard reach, scale 1.5 and the palette entry were not checked natively. Tooltips and scale 1.5: egui tests only. `refresh_prefab` in a rollback: untested. R-REDO: a rollback whose own Undo fails and runs in Prefab Mode are untested.
- 2D next: tiles set from Lua, rule and animated tiles, tilemap layers, fill tools, sorting layers, named clips, an edit-mode animation preview, a Character Controller plane lock. `paint_tiles` arguments are in `rot_tools describe` only; strokes: tests only. Play Values shows the authored Frame. P5B-71's Constrain to 2D and Create items were not clicked natively.
- Localization later: a separate default-language setting, edit-mode preview, plurals and non-Latin font coverage. The user considers the existing foundation sufficient for now.
- Input Field next (P5B-36 left out): a movable caret, selection, copy and paste, IME, multi-line, masking. Gamepad buttons reach gameplay during focus. The legacy keyboard guard in `host.rs::route_keyboard` has no test of its own.
- Particles next (P5B-42, 43 left out): a sphere cast, collision in the Scene preview, hit callbacks, sub-emitters, trails.
- Script list properties next (P5B-41 left out): lists of numbers (three numbers are a vector), vectors and references (which need remapping).
- Scrolling next: drag to scroll, a draggable bar, inertia, scroll position from Lua. Under 6 units of trailing padding the bar overlays the children's edge. The wheel was tested with injected events only.
- UI layout next: a fixed row count and fill direction for grids, wrapping, flexible sizes, a group that fits its content, scroll views, per-child alignment.
- Joint motors next (P5B-20 left out): position and spring drives, Ball joints, breakable joints. Scripts that set a motor velocity reversed in P5B-61; only files are converted. The joint's Limits, Collide Connected and Motor checkboxes report an empty name when focused by keyboard.
- Timeline next: curves, multi-select, Animator state previews and clips without states, event parameters and reusable sequence assets.
- Water next: foam, sun glint, vertex waves, buoyancy. Looks quilted from above. Not run as a built game. Water in a second camera or render texture: unprobed (R-CAM-TIME). P5B-88: frame about 3% slower without water (noisy run).
- Terrain next: stamps on Edit → Undo, per-layer tiling and normal maps, layers on Legacy SDR, new empty terrains, level of detail, a height field collider. Unverified: Shift-click and the menu-bar Terrain from Selected Image in a focused window. P5B-66 standalone untested. Drags (P5B-83): injected events only. Preview cost at 257 × 257 is unmeasured. The default `ui_drive.py` copy omits `.rotmeta` assets.
- Navigation next: ground under roofs and bridges, moving obstacles, crowd avoidance, MCP path queries. Height awaits stacked ground.
- Unmet checks that need a focused window: first-frame time of a new shadowed Basic 3D project (`P5B-11`); open time and idle frames of the new-scene look (`P5B-08`); Slider drag and keys (`P5B-13`), Input Field typing (`P5B-36`) and Toggle clicks (`P5B-46`) in the Game view and a built game.
- Build card: Open Build Folder still needs a native file-manager check.
- Visual Script next: general loops, math, a node canvas, drag to reorder, breakpoints on actions. Typing in the editor and the Create menu item were tested in-process only; a combo opened by an injected click swallowed the first Escape.
- Networking next: UDP, encryption, prediction, status UI. Editor Play was not run with a live peer (P5B-63, 72, 82); Controlled By was not seen on screen. R-JOIN: editor Play and a built player were not run; hosting still binds synchronously; accept has no per-poll limit. A pose arriving in its Spawn's tick is dropped. A large join greeting can pass the 1 MiB peer queue. Discovery (P5B-90): loopback tests only; one announcing game per computer. Dynamic sync (P5B-91): sample not run by hand; `bench_1k_active_rigid_bodies` hit a slow band more often than trunk in noisy runs.

## Caveats from repairs

- R-LOCALE: with no save store, Reset returns to the first language; the asynchronous scene load is untested. The mixed 50k scene and the frame observer are not in the repository (R-RECORDS).
- MCP refusals name wrong or missing keys only (P5B-42), not wrong values.
- Shortcuts do nothing while an Inspector control has focus.
- R-DOCK: only the Profiler path is tested; no native run.
- R-RECOVER: unfinished Inspector typing and recovery from a real crash still need verification. Older installed editors cannot read draft records.
- Editor UI sweep: native file choosers, live AI approval, and interactions that require OS focus still need a hands-on review. Compact Inspector rows can truncate longer labels such as Camera Mode, with the full label available on hover.
- R-BULK: timings from a busy machine. R-MESH: optional colour storage was only [sketched](decisions/2026-12-03-optional-mesh-colour-storage.md); the Profiler hover breakdown is unseen.
- AI Play: a real client did not find that `behavior_runtime_reset` must come before play (P5B-60); say so in the tool descriptions.
- R-CLIPS: editor Play still decodes the catalog's clips on every Play start; decoded clips take about 1.8 times their file size; no total clip cap exists (a proposal, not applied); the measurements used synthetic 16-clip packages on a busy machine.
- Material Graph next: a normal output, noise, subgraphs. The Add Node menu is about 700 px tall with no scrolling; port labels are cut short in the graph Inspector; parameters named `sin`, `pow`, `max`, `clamp` or `select` no longer load (P5B-99); P5B-99's helper did not see its graph drawn in the Scene view (probes and Play captures of earlier graphs do draw); no release benchmark for P5B-95; the material editor still offers Terrain Layers on a material with shader textures; no real AI client or built game for 92, 95 or 99.
- Development builds (P5B-94): Stats showed dashes on Canopy's title menu and was not checked on a gameplay scene; Build and Run with the tick and the archive format with `--development` were not tried; a player older than P5B-94 refuses a development build; script messages still reach only a terminal (no log file or in-game console).
- Terrain layer tiling (P5B-93): the editor field was drawn but never typed into or dragged by injected input; a layer's pattern shifts when the material's UV offset is not zero; not seen in a built game; no real AI client.
- Material editor: the per-layer terrain Tiling number has no label of its own (seen in the P5B-93 screenshot).
- Networking (P5B-96, 98): the Network row in Stats was tested as text and never seen on screen; servicing while paused was tested through hooks, not in a real window; a long synchronous scene load in the editor and Play at time scale 0 were not checked against the 5 s timeout; loopback on one machine only.
- Water foam (P5B-100): reads as a thin stylised band with a regular scalloped edge, not lacy foam; its cost per water pixel (two more wave evaluations and depth reads) was not timed in release; not seen in a built game.
- Water buoyancy (P5B-97): lift acts at the centre of mass, so a floating body tumbles and never rights itself; raising Buoyancy from 0 during Play needs a physics rebuild; not seen in a built game. Terrain level of detail was mapped and deferred: the largest grid is 257 × 257 (131,072 triangles, one draw), so chunks and LOD pay off only with a higher grid limit.
