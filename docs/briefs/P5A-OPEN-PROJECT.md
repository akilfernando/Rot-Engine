# P5A-OPEN-PROJECT · Browse to a project folder

Lane UX · Size S

**Outcome.** In both the Projects hub and File → Open Project, Browse selects the project folder and Open respects the startup scene. File → Open Scene still picks a scene. A creator may still type an absolute folder or scene path. Show which scene starts the exported game before the creator commits to Build.

**Why.** The guide asks someone to open Canopy Crossing. The system picker currently accepts JSON files. Choosing a level can skip the title or present a file that is not a scene.

**Facts.** At 3ef4b802, `ProjectForm::show_with_commit_check` in `crates/rot-editor/src/scene_editor/project_picker.rs` passes Directory for New Project and OpenScene for Open Project. `browse` maps those to pick_folder and pick_file. `open_project` already handles a directory through `open_from_folder`, which prefers the observed startup over scene.json. `component_workspace.rs` separately requests OpenScene for File → Open Scene. The guide mentions Browse. Both package READMEs mention typing. In `component_build.rs` the dialog names the current scene as the unconfigured fallback only for app requests. `project_request.rs` uses the open scene for File → Build without a startup and scene.json for a terminal build.

**Do.**

1. Start with `cargo test -p rot-editor project_picker`. Exercise the chooser routing and returned path without opening a native dialog. Demonstrate the old mismatch. Verify a folder selects the configured startup even with a different scene.json, an explicitly supplied scene still opens directly, and Cancel preserves a typed path.
2. Use the folder picker for project location on both forms. Reuse the existing worker and controls. Preserve File → Open Scene, typed paths, focus, Enter, Escape and the save prompt when switching.
3. Update `docs/guide/getting-started.md` and both `packaging/EDITOR-*-README.txt` files where they describe opening a project. Keep the folder, startup and scene paths distinct.
4. Use the existing Startup Scene label for manual and app-reviewed builds when the open scene is the fallback. Preserve both existing defaults. Adjust the packaging and command-line paragraphs of `docs/guide/play-and-build.md` to explain how to pin the same first room in both. Verify project settings still win and test a second room as the active scene.

**Done when.** Focused project picker tests and the full gate pass. Script an app-scoped hub check with a typed folder on hidden workspace 2. Native chooser behavior on a physical desktop remains a separate check.

**Sample.** A copy of Canopy Crossing with its configured title scene.

**Not now.** New native choosers, folder creation policy, startup storage changes, or unrelated project settings.
