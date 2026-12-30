# Find the right view of a Rot project

Choose the view that answers the creator's question. These are independent
entry points for a connected agent working on a component project.

| What do you need to know? | Where to look |
| --- | --- |
| “Which gate do I have selected?” | The first page of `scene_inspect` identifies the active document, selection and object IDs. It also accepts a name or ID search. Use `scene_components_inspect` for the selected object's authored fields. |
| “Do these two coats inherit the same material?” | Pass the object and Mesh Renderer component IDs to `scene_components_inspect`. In `prefab_material`, compare `asset_id`, `source_hash` and a non-null `source_material_id`. The `source_object_id` names the part inside that prefab. For one copy, use the scene object, component and `material_id` with `scene_material_copy` before editing the new material. A local binding has no inherited material ID. |
| “What other levels are saved in this project?” | `project_scene_list` under `rot_tools` lists saved files and marks the open scene, startup scene and start destination. Continue with its next offset and listing token. If the listing changes, start again from the first page. |
| “Where did this known asset move?” | `asset_entry_inspect` under `rot_tools` returns the registered row and asset revision for one exact ID from `asset_inspect`. Pass `kind: "material"` for its source, hashes and instance parent or `kind: "model"` for its path, Import Scale and generated LODs. |
| “Which file supplies this Model's attached animation?” | Call `asset_entry_inspect` with `kind: "model_clip"` and the attached ID as `asset_id`. It returns the accepted clip name, duration, owning model ID and path. |
| “Put that asset where I can edit it.” | On Linux and Windows, read the exact ID and catalog revision with `asset_entry_inspect` and the current scene guards with `scene_inspect`. Submit `asset_reveal_request` through `rot_tools`, then leave **Show in Assets** to the creator in Agent or AI Connection. |
| “Where else in this scene does this texture or script appear?” | `asset_inspect` shows the asset catalog and import issues. Its `usage_asset_id` query finds uses of a texture in materials or attachments of a registered Lua script. Follow the returned page offsets for more matches. |
| “Can we change how this Lua script or shared module works?” | On Linux and Windows, find the Ready Lua asset ID with `asset_inspect` and use `lua_script_source_inspect` for accepted text and guards. Use `lua_script_source_propose` for a guarded change. Wait for `applied` after reimport or `awaiting_review` if **Review each Lua edit** is on. |
| “Did the dodge actually move the player?” | `behavior_runtime_inspect` reports the run, committed tick, transforms and operation receipts. `behavior_runtime_state` can read captured fields from an individual script binding. For a script stopped at a breakpoint, `script_debugger_inspect` can show the stack and locals. |
| “Does the silhouette read from the player's camera?” | Ask `viewport_screenshot` for the Game view. The Scene view can help with placement. Pick a view that reveals the detail the creator cares about. |
| “What made it to disk or into the build?” | On Windows, ask the creator to use **File → Save**. On Linux, `scene_persistence_inspect` shows the open scene's save association, blockers and last save receipt. `creation_export_inspect` reads build status and destination. Asset imports have their own persistence. |
| “Can we package this project?” | On Linux and Windows, `creation_build_request` under `rot_tools` asks the creator to start the normal Build. Keep the numeric ID and call `creation_build_request_inspect` for that build's exact outcome. The creator chooses the destination in the editor. |

Request `viewport_screenshot` with `{"view":"game"}` while Play is paused
or stopped. With Game inactive, Rot renders the Game camera on demand and
returns the scene revision and the Play run and tick when present. The
`offscreen_game` source shows the game world, Canvas and HUD. Editor
controls stay outside the image.

To identify one of two matching coats, pause Play with **Game** visible.
Use `viewport_inspect` for the Game view, then `viewport_capture_start` and
`viewport_capture_inspect`. When `grounding` reports `available` for
`game_geometry`, pass that capture ID and the point to `viewport_capture_pick`.
Measure `u` and `v` from the image's top left as fractions of its width and
height. A hit gives the authored child and Mesh Renderer IDs for that
committed frame. Check their material binding before choosing the edit scope.

This tests geometry. It cannot identify individual blended pixels. Inactive
Game captures, overlays such as HUDs, and ambiguous or runtime-only targets
can prevent a pick. If the frame changes, capture again. Never substitute a
similarly named object.

When preparing a scene edit, pass the session and revision from your read
as edit guards. Include any asset or source guards the operation requires.
If the creator edits in the meantime, a stale result lets you reread the
affected object or asset, preserve the creator's change and apply the
remaining intent if it still makes sense. For example, after the creator
moves a gate, you can tune its Script property while keeping its new
position. If both of you changed the same value and the desired result
is unclear, ask which value to keep. Check the receipt before retrying a Play
operation or a Linux app save with an uncertain outcome.

On Windows, ask the creator to use **Assets → Import…** and change import
settings in the Inspector. Read `asset_inspect` again before placing a
model.

The client's tools list contains the common operations. For additional
ones, use `rot_tools` with `{"action":"list"}`, then `describe` for a
schema or `call` to use the operation. Availability depends on the desktop, open
document and project access. A discovery topic itself reads no project data.

## Verify a game action in Play

1. Use `scene_inspect` for the object ID, `session_token` and `revision`.
   Call `rot_tools` with
   `{"action":"call","name":"behavior_inspect","arguments":{"kind":"actions"}}`
   to find the action `id` and kind in `page.items`. Pass `page.next_offset`
   as a decimal string to read more. Key names such as `space` are
   bindings. Use the action ID as the key in `input_frame`.
2. To start a fresh paused run, call `behavior_runtime_reset` with
   `expected_session_token` and `expected_revision` from the scene read.
   Poll `behavior_runtime_inspect` with the returned `operation_id`. Wait
   for `operation.state` to be `completed`. Inspect a ready, paused run
   with `busy` false, `input.status` equal to `available` and `input.claimed`
   false.
3. Send one `behavior_runtime_step` per input frame. Include the scene
   guards and copy `run_id` to `expected_run_id`, `tick` to `expected_tick`,
   `input.map_identity` to `expected_map_identity`, and `input.epoch` to
   `expected_input_epoch`. Keep the inspected strings. In each example
   below, replace `jump` with the action ID you found.

   | Tick | `input_frame` |
   | --- | --- |
   | Press | `{"jump":{"type":"button","held":true,"pressed":true,"released":false}}` |
   | Hold | `{"jump":{"type":"button","held":true,"pressed":false,"released":false}}` |
   | Release | `{"jump":{"type":"button","held":false,"pressed":false,"released":true}}` |

   Each Button supplies all three booleans. A neutral Step needs only the
   run and scene guards. For `axis1d`, use `value` with `-1`, `0` or `1`
   for a keyboard-only axis. Mouse axes take finite deltas and gamepad
   axes without a mouse source accept fractions from `-1` to `1`. For
   `axis2d`, use `x` and `y` with a combined length of at most `1` for a
   keyboard or gamepad pair. Use
   `{"$keys":{"type":"keys","held":["space"],"pressed":["space"]}}`
   for raw-key consumers such as `host.key_pressed`. The key lists
   `held`, `pressed` and `released` are optional. A named action needs
   its own entry even when the same key is bound to it. For
   `host.gamepad(n)`, use
   `{"$pads":{"type":"pads","2":{"connected":true,"actions":{"move":{"type":"axis2d","x":1,"y":0}}}}}`:
   slots `"1"` to `"4"`, each with the same action values.
   For a player on the gamepad, add
   `{"$device":{"type":"device","device":"gamepad"}}` to every frame;
   without it `host.input_device()` is `"keyboard"`. For `host.touches()`,
   use
   `{"$touches":{"type":"touches","touches":[{"id":1,"phase":"began","x":40,"y":60,"nx":0.1,"ny":0.2}]}}`,
   then `"moved"` frames, then one `"ended"`. A finger left out of a frame
   reads as cancelled.
4. Inspect each returned `operation_id` before sending the next frame.
   On completion, match `last_committed_input.tick` to the receipt's
   `operation.committed_input.tick` and the inspected tick. Read the
   action in `last_committed_input.frame` and the matching object's
   `transform` in `objects`. Copy fresh input guards for the next Step.
   If the receipt is missing or unverified, report the uncertainty and
   stop the sequence. When finished, call `behavior_runtime_stop` with
   the current run ID.
