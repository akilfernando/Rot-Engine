# Find the right view of a Rot project

Choose the view that answers the creator's question. These are independent
entry points for a connected agent working on a component project.

| What do you need to know? | Where to look |
| --- | --- |
| “Which gate do I have selected?” | The first page of `scene_inspect` identifies the active document, selection and object IDs. It also accepts a name or ID search. Use `scene_components_inspect` for the selected object's authored fields. |
| “What other levels are saved in this project?” | `project_scene_list` under `rot_tools` lists saved files and marks the open scene, startup scene and start destination. Continue with its next offset and listing token. If the listing changes, start again from the first page. |
| “Where did this known asset move?” | `asset_entry_inspect` under `rot_tools` returns the current registered row and asset revision for one exact ID from the `assets` list of `asset_inspect`. Check the source path and status. |
| “Where else in this scene does this texture or script appear?” | `asset_inspect` shows the asset catalog and import issues. Its `usage_asset_id` query finds uses of a texture in materials or attachments of a registered Lua script. Follow the returned page offsets for more matches. |
| “Can we change how this Lua script or shared module works?” | In the Linux editor, find the Ready Lua asset ID with `asset_inspect` and use `lua_script_source_inspect` for accepted text and guards. Use `lua_script_source_propose` to send a diff for review in AI Connection. |
| “Did the dodge actually move the player?” | `behavior_runtime_inspect` reports the run, committed tick, transforms and operation receipts. `behavior_runtime_state` can read captured fields from an individual script binding. For a script stopped at a breakpoint, `script_debugger_inspect` can show the stack and locals. |
| “Does the silhouette read from the player's camera?” | Ask `viewport_screenshot` for the Game view. The Scene view can help with placement. Pick a view that reveals the detail the creator cares about. |
| “What made it to disk or into the build?” | `scene_persistence_inspect` shows the open scene's save association, blockers and last save receipt. `creation_export_inspect` reads build status and destination. Asset imports have their own persistence. |
| “Can we package this project?” | On Linux, `creation_build_request` under `rot_tools` asks the creator to start the normal Build. Keep the numeric ID and call `creation_build_request_inspect` for that build's exact outcome. The creator chooses the destination in the editor. |

Request `viewport_screenshot` with `{"view":"game"}` while Play is paused
or stopped. With Game inactive, Rot renders the Game camera on demand and
returns the scene revision and the Play run and tick when present. The
`offscreen_game` source shows the game world, Canvas and HUD. Editor
controls stay outside the image.

When preparing a scene edit, pass the session and revision from your read
as edit guards. Include any asset or source guards the operation requires.
If the creator edits in the meantime, a stale result lets you reread the
affected object or asset, preserve the creator's change and apply the
remaining intent if it still makes sense. For example, after the creator
moves a gate, you can tune its Script property while keeping its new
position. If both of you changed the same value and the desired result
is unclear, ask which value to keep. After an uncertain save or Play
operation, inspect its receipt before deciding whether to retry.

The client's tools list contains the common operations. For additional
ones, use `rot_tools` with `{"action":"list"}`, then `describe` for a
schema or `call` to use the operation. Availability depends on the open
document and project access. A discovery topic itself reads no project data.
