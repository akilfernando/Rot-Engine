# P5A-APP-TOOLS · Show commands the desktop can run

Lane Repair · Size S

**Outcome.** An approved app on Windows can find the next useful command after the creator imports art by hand. It knows when to hand saving back to the creator. A cached command from a different desktop explains what to do and leaves the project alone.

**Why.** The Windows trial advertises scene saves, asset writes and terrain authoring which its editor never receives as supported operations. A creator can get stuck in repeated attempts or believe a change reached disk.

**Facts.** At e0420f62, the shipped Windows adapter lists 34 tools including `scene_save`, `scene_persistence_inspect`, `asset_import` and `asset_refresh`. Its extra commands include `asset_texture_settings`, `asset_import_scale`, `terrain_create` and `terrain_sculpt`. In `crates/rot-editor/src/scene_editor/nonvisual.rs`, persistence dispatch is Unix-only. The other six handlers require Linux. Terrain painting and the file commands in `project_assets.rs` also require Linux. The Windows editor can import and refresh from Assets, edit settings in the Inspector, and save through File. The app can inspect, place and edit an imported model. `crates/rot-mcp/src/tool_catalog.rs` uses `available` for the two listings and search. A describe by name can bypass that filter. `Server::call_tool` in `main.rs` handles direct calls and routed calls, and sends saves down a special path. The initialization instructions also recommend those saves on both desktops. This is an adapter repair. It changes no permission or document format.

**Do.**

1. Run `cargo test -p rot-mcp tool_list_is_small_and_every_tool_is_described`. It currently assumes 34 tools and a Save schema everywhere. Cover both external and editor-bound adapters, using the real target in the tests. Require Linux to retain all eight routes. On Windows prove all eight are absent from tools/list, the additional list and exact-name searches. Before the fix the Windows listing and calls must fail these assertions.
2. Give these routes a single platform check, matching editor dispatch. Keep definitions for schema validation and diagnostics. For an unavailable known name, a describe, direct call or additional call must return a local `unsupported_platform` response with an accurate handoff. Do this before any bridge call, guard fetch or cache change. Keep unknown tools, project binding restrictions, local topics, save guards and normal asset, scene and build commands intact. Do not treat the platform check as authorization.
3. Test with a bridge that fails if touched. Verify the next supported operation still works. Keep the working platform's positive tests. Update the native Windows CI filters and package smoke for the actual adapter. Run the Linux suite, Windows tests under Wine and the native checks. Check one adapter over standard input with no editor. Check manual import and app inspection or placement using existing editor fixtures.
4. Correct initialization instructions, examples in the creator guide and the topics apps can read, including the save, texture, scale, LOD, sound and terrain instructions. Explain the Windows handoff. Keep other desktop guides and examples useful.

**Done when.** The package adapter, both catalogs and calls agree on Linux and Windows. No unavailable command invokes the editor. Import by hand, inspection, placement, Undo and manual Save remain available on Windows. A Linux client still sees the original commands and guard requirements.

**Sample.** Basic 3D with an imported model and the material editing guide.

**Not now.** New file writes, new grants, Linux behavior changes, automatic retries or a claim of hardware acceptance.
