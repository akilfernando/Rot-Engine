# P5A-WIN-IMPORT · Bring a model and texture into the Windows editor

Lane Windows · Size M

**Outcome.** A creator can use Assets → Import or drop external project files in the editor, then place the model and find both assets after reopening. The workflow works without AI.

**Why.** Windows watches files already copied into Assets but the menu and drop event are compiled only for Linux. A creator currently needs a file manager and knowledge of how Rot organizes the project.

**Facts.** Start with `cargo test --locked -p rot-editor dropped_file_event_imports_into_the_open_workspace` (one Linux case now). `component_workspace.rs` owns that test, `asset_import_frame` and `queue_asset_import`. `component_chrome.rs`, `component_assets.rs`, `assets_browser.rs` and `project_assets.rs` have Linux-only entry points. The native file dialog already exists in `platform/dialogs.rs`. The asset worker runs on both OSes. Windows script creation in `project_assets/script_starter.rs` uses pinned directories and held files. Asset source strings use forward slashes. The separate MCP asset import command deals with project paths.

**Do.**

1. Share picker, command, progress, error, cancellation and drop paths without enabling unrelated Linux-only operations. Keep blocked states and the asset write busy check consistent. Use the existing menus, shortcuts and worker. Keep UI work off the copying path.
2. Add the missing Windows copy backend. Pin the project and destination as appropriate, validate names and source type/size, keep publication in the selected Assets folder, guard against replacement and cancellation, and publish a staged file without overwriting. Follow Linux duplicate numbering, skip occupied sidecars and avoid duplicating a file already in Assets. Share small helpers rather than duplicating whole workflows. Keep Linux behavior.
3. Exercise picker delivery and the egui dropped-file event through the real worker on both targets. Use `crates/rot-assets/tests/fixtures/fbx/textured_cube.glb` and Canopy's `Assets/Kenney/Textures/colormap.png`. Verify stable IDs after reopening, import errors, collisions including a sidecar-only name, cancellation and unsafe destinations. Confirm a creator or approved app can place the imported model. Preserve scene Undo and dirty state on file import. Add named Windows CI coverage beside the existing watcher tests.
4. Update [assets](../guide/assets.md) with the manual path, dependencies and honest agent handoff. Run the affected gate and Windows tests, inspect the Linux route via ui_drive.py. Record native Windows interaction separately.

**Done when.** The worker imports both files from outside, an existing file and its metadata cannot be overwritten or redirected, and the resulting model can be used after reopening. Windows compiles the commands and passes the new native automated tests. Linux remains green. Record any physical input or platform limits in follow-ups.

**Sample.** Import into a disposable Basic 3D project and exercise the placement, save and build path.

**Not now.** Changing AI trust or allowing an app to select arbitrary external files. Windows asset package, creation, move and rename commands follow separately.
