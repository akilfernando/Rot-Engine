# P5A-WIN-SCENE · Create the intended Windows scene

Lane First desktop release · Size S

**Outcome.** File → New Scene and Save As create a second room in the open project on Windows. A competing save to the chosen name wins without losing the current document, selection or history.

**Why.** In the last step of Save As, Rot can publish the wrong file if another program replaces a temporary name. Under Wine a correctly created file can also fail verification.

**Facts.** At `eab0a5f8`, see `ProjectDirectory::prepare_scene` and `PreparedSibling::publish` in `rot-editor/src/scene_editor/project_startup.rs`. Non-Unix uses `NamedTempFile` and compares both stamps after the rename. Wine 11.23 can report volume serial zero from the old handle after rename. A fresh handle still matches the original full identity. Native Windows already passes the usual Save As case. `component_new_scene.rs::create_sibling` prepares the new file before optionally saving the current one. `ComponentSession::from_open_file` consumes the parsed file. `SceneEditor::prepare_recovered_component` also sends a staged file from a worker and retries on `SCENE_FILENAME_TAKEN`. See `rot-support/src/platform/open_files.rs` and `project_assets/windows_files.rs` for direct parents, exclusive file creation and cleanup.

**Do.**

1. Start with a failing Windows regression alongside `new_scene_staging_cannot_overwrite_a_racing_file_or_retarget_a_project` (currently Unix). Attempt to rename the project and staged entry and write through its temporary name. If a stage move succeeds, put a different file in its place. The test must check the final and foreign bytes even on error. Add a late owner for the destination, including case variants on case-insensitive volumes. Check its bytes, the error and the absence of leftovers. Test cancellation and failure to save the original.
2. On Windows open the direct ancestor chain and compare the held project with its captured identity before creating one private, exclusive sibling. Arm cleanup by held file immediately. Flush, sync and parse that file. Keep the directory chain and the file's share protections until verification finishes. Recheck the project and stamp, then use the same handle to rename into a vacant leaf in the held directory. Reopen the direct target and compare its complete stamp to the one captured before moving. Disarm cleanup only after verification. On failure remove only Rot's own staged or just-published file by handle. Report a cleanup failure honestly. Release movement restrictions after adoption.
3. Exercise the dirty Save As and New Scene paths. Preserve `SCENE_FILENAME_TAKEN` on preflight. Exercise Recovery with the first name taken and ensure a dropped worker result leaves no stage. Verify current edits, Undo and a reopened Unicode sibling. Save As and Discard must preserve the original bytes. Save Current may have already saved the original when a competitor wins. Include the regressions and the existing conflict and refusal cases in the hosted Windows suite. Keep the tests independent of a real desktop.

**Done when.** `python3 scripts/check.py --base main` passes. On native Windows check nonzero test counts for `cargo test --locked -p rot-editor` using the filters `new_scene_staging`, `new_scene_save_conflict`, `save_as_keeps_current_edits`, `save_as_refusal` and `committed_edit_recovers_as_a_sibling`. Check both the occupied-name fallback and successful adoption. Check the handle rename under Wine separately. Save a copy of Button Counter and reopen it. Verify original and competing bytes, cleanup and ability to move the result. Obtain independent review of the diff.

**Sample.** Button Counter and a new sibling room.

**Not now.** Replacing existing scenes or scripts, changing agent permissions, game folder exports, Linux publication or project formats.
