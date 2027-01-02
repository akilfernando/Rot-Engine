# Work with an AI app

Open the scene you want to work on in Rot Engine. Editor actions and AI
edits can be used together in the same scene.

## Find a starting point

Ask your AI app to find a Rot guide for movement, camera framing or lighting.
The app can describe `topic:authoring_guides` with `rot_tools` and pass a
`query` under `arguments`. Each result includes a short Play check and the
topic name for the full details. This lookup works before project approval.
You can search the same guides from **Help → Authoring Guides…** in an open
Rot project.

## Prompt an agent inside Rot

On Windows, put the native `codex.exe` on PATH and sign in through its
terminal. Keep `rot-mcp.exe` beside the editor or on PATH. On Linux,
install and sign in to Codex or Claude Code in a terminal.

Enable **Allow AI Apps to Connect** and start listening under
**AI Connection**. Open **Window → Agent**. The pane names the open
scene or prefab on Linux and Windows. Linux also supports provider choice.
If setup is still needed, use **AI Connection…** or
**Preferences…** beside the draft. The draft stays in the dock while you
enable access or confirm **Start Listening**.
Open **Model…** in the provider menu to use a model supported by that
provider for this conversation. For example, enter `sonnet` for Claude
Code. Apply an empty Model field to use the provider default.

For a new game, try “Make an original poker-inspired card game.” Agent
can offer a **Game brief** before editing. Choose **Polished vertical
slice** for a playable first round, **Wider prototype** to try more
mechanics, or **Full game** for a sequence of milestones. Open **Mechanics**
or **Presentation** for alternatives. Edit the suggested rules, controls,
visual direction and finish line directly. For example, specify how many
cards you can discard and what happens after scoring.

Choose **Start** or press Enter in an answer to send the agreed brief.
Shift+Enter adds a line. Rot asks for access if needed. **Cancel** restores the original request. If you changed the scene
while answering, cancel and send the request again to get a current brief.
You can also ask for a specific edit such as “Move Marker up one unit”
and go directly to that edit.

### Follow an agreed goal

Read the checks under each finish line before you choose **Start**.
For example, a check can require one press of a Button action to change
the Game Variable `presses` from 0 to 1. Agent can read the value with
`behavior_runtime_variables` through `rot_tools`. Rot compares the two
committed values and the acknowledged input from the same Play run.
For appearance, feel or a milestone without runtime checks, try the result
yourself and choose **Accept milestone** when you're satisfied.

Choose the AI status in the toolbar or open **AI Connection** to see the
brief, what passed, outstanding checks and a suggested next step.
**Pause** and **Stop** end the current turn. Review any changes, add a
decision if needed and choose **Resume** to continue. Leave Agent open.
A promise can't complete a goal. Rot retries once without new evidence,
then stops if the next attempt also makes no verified progress.
A provider failure, a decision or an interruption also stops work.

Rot keeps the goal privately on this computer, separately from saved
conversations. Save the scene to keep changes to the goal. Reopening
the scene never starts a provider. Verify earlier results again after
reopening or changing the scene or assets.

### Attach project context

Select one or more objects in Hierarchy and enable **Attach selection**.
Agent can include up to 16 visible, enabled objects from a group and
shows when the selection exceeds that limit.

On Linux and Windows, right-click a ready registered mesh, texture,
sound, script, project material, prefab or Animation Clip in Assets
and choose **Attach to Agent**.
You can also select it and use **Assets → Attach to Agent** or the command
palette. A material instance needs a ready parent.
The draft keeps its text. **Send** includes the asset's name, kind and
ID, and Rot asks for project access as usual. To include a Hierarchy
object as well, select it and enable **Attach selection**. The attachment
stays with its scene conversation while Rot is open. Use **Remove Asset
Attachment** to clear it. On Windows, attach the current asset again if
its source or registration changed.

Linux also supports attaching a Model. To attach one animation from a
Model, right-click its Assets tile or open
**Asset Actions** and choose the clip under **Attach Clip to Agent**.
Hover a Model or clip attachment to see its source path.

On Linux and Windows, select a Lua error in **Console** and choose
**Draft in Agent** beside **Open Source**. Agent shows the fault's source
and line alongside your editable request. **Remove Lua Fault** clears the
reference while keeping your draft. **Send** shares the selected fault
with the provider and the normal project approval still applies. If the
source changes, Agent asks you to remove the attachment or attach a current
fault. To see a diff before applying a fix, enable **Review each Lua edit**
in **AI Connection** before you ask Agent to change the file.

Sending a prompt shares the asset's name, type and ID with the provider
you chose. **Allow Once** gives the provider access to project reads and
edits through Rot MCP.

Type a request and press Enter or choose **Send**. Shift+Enter adds a line.
Choose **Allow Once** for the current connection or **Deny** to refuse.
**Allow for Session** lets the selected provider in Agent reconnect to
this project until you close Rot. Each turn gets a fresh connection.
Open **AI Connection** and choose **Revoke** beside the project and
provider to stop that provider and withdraw its pending reviews.
External apps have separate permissions. Each turn uses the selected provider's existing sign-in and talks to the scene
through Rot MCP. The panel passes recent messages to follow-up turns.
On Linux and Windows, when you return to the same saved revision through
Project Scenes or AI Connection, Agent restores that scene’s recent
conversation and unsent prompt. Rot remembers up to 16 other scenes while
the editor stays open. If you discard unsaved scene changes on leaving,
the scene's current conversation and draft also go away.

On Linux or Windows, save the scene, then choose
**Conversation → Save Conversation** in Agent. Rot stores the recent
messages and unsent prompt on this machine. Reopen the same saved scene
to pick them up. A follow-up turn still asks for project access.
**Forget Saved Conversation** removes the saved copy and keeps the open
conversation available.

Completed replies format comparison tables, code blocks and inline code.
Select reply text directly in the dock.

Try the [Cart Course](../../examples/content/chase-camera/README.md). Select
**Chase Camera** and ask the agent to keep the cart in view through the turn
while keeping the field of view. Play the course, then use **Edit → Undo**
and **Redo** to compare. Change **Arm Distance** in the Inspector and ask
the agent to tune the camera again from the new value.

Any approved AI app can start Play while your current pane stays open.
Ask for a paused Game capture to see the result. Game captures also show
a menu built entirely with Canvas without adding a camera. To take over
a running game, open Game and click inside the view.

On Linux and Windows, Agent shows the latest Game image returned to a
completed docked turn with its reply. The label shows the capture's tick or
Timeline time when recorded. Select the thumbnail to see it larger, then
press Escape to return to the reply. The image stays with the scene's
transcript during the editor session, including when you return to the
same saved revision.

**Stop**, closing the panel or switching documents ends the turn's access.
Completed edits stay in the project's ordinary Undo history. Use
**File → Save** to keep changes. After Stop, you can make a manual edit
and ask a follow-up. Recent stopped requests are included as context
with their stopped status. Incomplete replies stay in the transcript.
Sign in through each provider’s CLI. The provider may include its global
instructions in the turn.

## Connect and approve an external app

1. Click the **AI Connection** indicator or choose **Window → AI
   Connection…**. Check **Allow AI Apps to Connect**.
2. In an MCP-capable AI app, register the `rot-mcp` executable as a
   stdio MCP server. A Linux install puts it in `~/.local/bin`. On
   Windows, build both executables with
   `cargo build --release --locked -p rot-editor -p rot-mcp` and register
   the absolute path to `target/release/rot-mcp.exe`. See
   [Connecting](../../crates/rot-mcp/README.md#connecting) for app setup
   details. The editor also offers **Connect an AI App…**.
3. Open your AI app in the project folder and ask it to inspect the open
   scene. When Rot asks whether to let the app edit this project, choose
   **Allow Once** to approve the connection for now. **Allow Always**
   remembers the app, and **Deny** refuses access.
4. Check the app's name in **AI Connection**. When working with multiple
   open projects, ask the app to confirm which one it is editing. After
   changing the active scene or restarting the editor, ask the existing
   app session to select the project again.

**AI Connection** opens above the workspace in narrow editor windows and
along the right edge in wider windows. Press Tab to reach its controls and
Enter on **Close** to dismiss the panel.

While an app's request runs, the viewport names the app using the editor.
A successful request or edit leaves a brief completion message. The
**AI Connection** control shows connected apps and approval requests.

## Start a project with an external app

On Linux or Windows, ask a local app connected to `rot-mcp` to open
**New Project**. Windows opens a fresh Project Hub. Linux uses an idle Hub
on the same desktop when available and opens a fresh one otherwise.
Choose the template, name and folder in Rot, then select **Create Project**
or **Cancel**. If Rot asks
you to choose a style on first launch, finish that step to reach the form.
On Linux, if an existing Codex connection can inspect a scene but cannot
open New Project, reconnect through **Connect an AI App…** to pass the
desktop session to Rot.

If another AI app already requested New Project, finish or cancel that
form in Rot before asking again. The app that opened the form receives
the result.

After the scene opens, ask the same app to connect to the new project.
Choose **Allow Once** when Rot asks for access. The app can check for the
new scene before reconnecting.

## Open a saved scene requested by an app

On Linux and Windows, an approved app can list the project's saved scenes
and ask you to open one. Choose the **Open Requested Scene** action with
the filename in **Agent**, or find an external request in **AI Connection**.
**AI Connection** also offers **Dismiss Scene Request**. Rot asks what to
do with unsaved changes in the open scene before switching.

The request opens current-format scenes from this project. An app that
had **Allow Once** asks for approval again when it connects to the new
scene. You can continue by hand while it reconnects.

## Review a proposed new scene

On Linux and Windows, an approved app can suggest a name for a new scene
in the open project. Choose **Review New Scene Request** in **Agent**, or
find an external request in **AI Connection**. Edit the name in New Scene
and choose **Create** to save and open the scene. **Cancel** returns you to
your current scene.

## Take over an asset edit

On Linux and Windows, ask the approved app to show you the asset it
worked on. Review the project path in **Agent** for a docked request.
Open **AI Connection** for an external app. Choose **Show in Assets** to select the
exact asset in its folder, or **Dismiss** to keep your current selection.
For a Visual Script, choose **Edit Visual Script…** in the Inspector to
continue by hand.

On Windows, choose **Assets → Import…** to bring in a file.
Use **Assets → Refresh** to pick up changes. Select the asset in **Assets**.
Use the Inspector to edit texture and sound settings, **Import Scale**
or **LOD Count**. Ask the app to read `asset_inspect` again, then place
the model with `scene_model_place`
or assign a mesh with `scene_mesh`. Check the result in the scene. You can
undo the placement with Ctrl+Z. Choose **File → Save** to keep the scene.

On Linux, an app can import a project file with `asset_import` or refresh
it with `asset_refresh`. For an in-place scene save, the app needs the
guards from `scene_persistence_inspect` and permission to use `scene_save`.
After switching desktops, list the commands again. An unavailable command
returns `unsupported_platform` and tells the app how to continue.

## Take over a scene object edit

On Linux and Windows, ask the approved app to show you the object it
edited. Review the object's path in **Agent** for a docked request.
Open **AI Connection** for an external app. Choose **Show in Hierarchy**
to select the exact object and inspect it, or **Dismiss** to keep your
current selection. Use **Edit → Undo** to reverse the scene edit.

## Review recent AI edits

Choose **Recent Activity** in **AI Connection** to see which approved app
made each recent edit and at which revision. Select an object in an entry
to open it in the editor. Deleted objects are marked **Unavailable**.
**Undone** means the edit was reversed, including edits omitted from
history after a new change.

The open scene keeps its recent activity while you save or disconnect.
It clears when you open another scene or close the editor.

When an app takes over mid-edit, it can ask Rot for `topic:editor_context`
through `rot_tools`. The topic maps questions about the current selection,
Play, assets and saves to the tools that can answer them.
[Find the right view of a Rot project](agent-context.md)

## Find objects by type or tag

An app searches the Hierarchy with `scene_inspect` and `search`, using the
same text as the Hierarchy search box. `{"search":"t:light"}` lists every
object with a light, `{"search":"tag:enemy"}` every object tagged `enemy`,
and `{"search":"t:collider door"}` objects with a collider whose name or
ID contains `door`. [Find objects by type or tag](scene.md#find-objects-by-type-or-tag)

A search also finds the Hierarchy's folders by name and gives the folder of
each object. An app can make, rename, move and delete folders and sort objects
into them, each as one Undo step.
[Put objects in folders](scene.md#put-objects-in-folders)

## Work with several scenes open

An app works with the active scene only. While other scenes are open beside
it, the first `scene_inspect` page lists them as `open_scenes`, each with its
file name and whether it has unsaved changes. Ask the creator to make another
one active; the app then has to inspect the scene again.
[Open several scenes together](scene.md#open-several-scenes-together)

## Try and undo a change

1. Ask the app to inspect the scene and add an object named **Guide Cube**.
   Look for it in **Hierarchy**. The app can also work with transforms,
   components, assets and materials. Ask it to look up the available
   operations if you want a particular edit.
2. Choose **Edit → Undo** to reverse the most recent change in either
   the editor or AI app. You can inspect the result yourself between
   requests.
3. Use **File → Save** when you want to keep the current scene.

The app can search Rot's command catalog with
`rot_tools` and `{"action":"list","arguments":{"query":"prefab uses"}}`.
It gets a short list and the call route for each match. Describe a command
by name to see its detailed inputs, for example
`{"action":"describe","name":"scene_group_create"}`. This lookup is
available before project approval. Call commands marked
`"advertised": true` directly.

To try a gameplay iteration, open Level 1 of a disposable copy of Canopy
Crossing. Ask your app to find the Player's Script, read its current jump
height and raise it a little. Try the jump yourself, then tune the same
property in the Inspector. The next request should use that latest value.
For the fields of one component, describe `topic:components` with
`arguments.type` set to its wire type, such as `collider` or `light`.
An unknown type returns the accepted wire names. For Lua, describe
`topic:lua_api` with `arguments.section` set to an exact heading such as
**Scenes and time scale**. The first page lists the headings when you
omit the section. Continue by passing `next_offset` as `arguments.offset`.
[Canopy's player](../../examples/rot-platformer/Assets/player.lua)

For new behavior, an MCP-only client can create a Visual Script, edit its
graph and attach it, as in [Make a first mechanic](#make-a-first-mechanic).
The [Walk Controller](walk-controller.md) is a Lua starter available in
Assets and through MCP. On Linux and Windows, you can review an app's
[Lua change](#review-a-lua-change) or
[Visual Script change](visual-scripts.md#use-it-with-an-ai-app) in **AI Connection**.
The editor or `rot-editor --build` starts a component-project
build, and `creation_export_inspect` reads its status. These distinctions
matter for chat clients that have no shell. [Build guide](play-and-build.md#package-the-game-on-linux-or-windows)

For Mesh Renderer LODs, inspect the component and use
`scene_components_edit` to replace its ordered `lod_levels` array. Each
entry contains `geometry` and a descending `screen_height` fraction in
`(0, 1]`. Include the inspected asset revision when adding a new
imported mesh reference. On Linux, an app can call `asset_import_scale`
with `lods` set to `[0.5, 0.25]` to generate two levels or `[]` to remove
them. On either desktop, `asset_inspect` lists each mesh's `lod_mesh_ids`
under `mesh_lods`, ready for `lod_levels`.

On Linux, discover `asset_texture_settings` through `rot_tools`. Send
the asset ID with any of `max_size`, `compression` (`automatic` or `none`),
`filter` and `edges`. Omitted keys keep their values. You can undo the
change in one step with **Edit → Undo**. Each
texture row of `asset_inspect` reports `build_format` (`bc1`, `bc3`,
`bc4`, `bc5` or `uncompressed`) and `build_gpu_bytes`, the GPU memory a
built game uses for it. [Texture settings](assets.md#set-a-textures-size-filter-and-edges)

The same command takes `sound_load_type`, `sound_compression`,
`sound_quality`, `sound_tempo`, `sound_beats_in_bar` and
`sound_first_beat` for sounds, and `labels`, `add_labels` or `remove_labels`
for any asset. Send `asset_ids` instead of `asset_id` to change up to 200
assets in one Undo step: either every file is written or none is. Assets
with labels list them in `asset_inspect`. [Labels](assets.md#label-assets-and-find-them)
`address` gives one asset its [address](assets.md#give-an-asset-an-address),
and an empty one removes it.

To edit shipping settings, read `project_player` from the first
`scene_inspect` page. Discover `project_player_edit` through `rot_tools`.
Send the inspected session token, revision and Player fingerprint with
the complete `profile` you want to keep. Omitted fields use defaults.
The edit writes to the project settings file and shares **Edit → Undo**.

## Review a Lua change

On Linux and Windows, ask your approved app to propose a change to a Ready
Lua asset in the project's Assets folder. For example, ask it to make the Walk
Controller sprint while a bound sprint button is held, or change a
movement setting in the module shared by two rooms.

For a new behavior, ask the app to create a plain Lua asset in Assets or
an existing subfolder, attach it to the object that should run it, and
write the behavior.

Approved connections can change runtime Lua files directly by default.
Rot checks syntax, the source and the project before writing. Stop Play
first. The current file must still match what the app read. A successful
reply means Assets imported the expected change.

To check every diff first, enable **Review each Lua edit** in
**Preferences → AI** or **AI Connection**. This setting applies to Agent
and all approved external apps in every project. Visual Script proposals
still require review.

For a docked turn, choose **Review Lua Change** in Agent. For an external
app, open **AI Connection → Review Lua Change**. Compare the removed and
added lines and check the asset path. Choose **Discard**, or stop Play and
choose **Apply Lua Change**. A proposal stays available when the app
finishes its turn. If the source has changed, inspect it again before
asking for a new proposal. Assets confirms the import before the editor
reports success.

Connected apps can find the module’s asset ID with `asset_inspect` and
read its accepted source with `lua_script_source_inspect` through `rot_tools`.
For the next source page, Windows apps send `asset_revision` from the first
page as `expected_asset_revision` alongside the offset and source digest.
`lua_script_source_propose` uses those same checks. The reply says
`applied` with the imported source digest or `awaiting_review` with the
proposal ID. If the outcome is unknown, inspect the source before retrying.
Use `lua_script_create` with `plain` for a new behavior and
`walk_controller` for the movement starter.

## Review a Visual Script change

On Linux and Windows, ask an approved app to propose a change to a
registered Visual Script. Choose **Review Visual Script Change** in Agent
for a docked turn or in **AI Connection** for an external app. Check
the asset path and the removed and added lines. Choose **Discard**, or
stop Play and choose **Apply Visual Script Change**.
Wait for the import confirmation before testing the change. If the graph
changed while you were reviewing it, ask the app to read it again and
make a fresh proposal.

Use `visual_script_source_inspect` and `visual_script_source_propose`
through `rot_tools` to stage a change using the exact asset ID, scene
guards, asset revision and source digest.

## Continue with the same player in another scene

Save the player as a prefab and place an instance in each room. Set each
room's follow camera to its local Player. An app can list the saved rooms
with `project_scene_list` through `rot_tools`. Choose the next room in
**File → Open Scene…**, approve the app in that room when prompted, and ask
it to read the current Player and camera before changing either.
[Place a prefab](scene.md#reuse-the-assembly-as-a-prefab)

Before asking the app to link two rooms in Play, ask it to check the
destination's position in **Scenes in Build**. Add an unlisted
destination in **Edit → Project Settings… → Build**, then ask it to read
the updated order. [Scenes in Build](play-and-build.md#package-the-game-on-linux-or-windows)

A reviewed change to their shared Walk Controller asset applies in both
rooms. A camera adjustment in one room belongs to that room's scene and
shares its ordinary Undo. Reopen each scene to check shared changes, or
run saved Play Checks for both through **Window → Run All Play Checks**.
[Play Checks](play-and-build.md#run-every-play-check)

## Diagnose a saved Play Check

Save the scene and let Assets finish importing. Ask your approved app to
run the named check and report the completed tick plus the expected and
actual values for any failed assertion. It can call `play_check_start`
with the current scene and asset guards, then use `play_check_inspect`
with the returned operation ID and details enabled.

While you tune a scene, the saved check goes out of date with each saved
edit. Ask the app to try it on the current scene. When the scene is all that
changed, `play_check_start` with `current_scene: true` runs the same input and
assertions on the scene as saved now. The answer and the result have
`current_scene: true`, and **Play Checks** shows the same result. The saved
check does not change, so it stays out of date until you refresh it.

On Linux and Windows, ask an approved app to refresh an out-of-date
single-scene check with `play_check_refresh_request`. Choose **Review Play
Check Refresh** in **Agent**, or find an external request in **AI Connection**.
Check the name and what will change, then choose **Confirm Play Check Refresh**.
Rot records the current saved identity and keeps the recorded inputs
and expectations. The app can inspect the request by operation ID,
then run the refreshed check. The request stays available when the app
finishes its turn. Disconnecting the app withdraws the pending review.

To refresh a check by hand after applying a repair, open
**Window → Play Checks… → Edit Check**. If the saved check is out of date, choose **Reopen Check**,
**Capture Saved Scene** and **Save Check**. This records the repaired
scene or source identity. Keep the input frames and assertions when the
same behavior is still required. Run the saved check again in the editor
or ask the app to rerun it. [Rot Yard example](../../examples/rot-yard/README.md)

## Request a standalone build

On Linux and Windows, ask an approved app to check whether Rot can
accept a Build request. `creation_export_inspect` gives the current request prerequisite.
For example, it can ask you to save the open scene or wait for Assets.
Once the request is available, ask the app to request a build and keep
its request ID. The request stays available when the app finishes its turn.

Choose **Review Build Request** in **Agent**, or find an external request
in **AI Connection**. Check the startup scene and build options, choose the
destination, and press **Build**. Rot's ordinary
Build controls show progress and let you cancel. Ask an approved app to
read the exact request ID to see its outcome, the published folder or
archive, and any warnings. [Build options](play-and-build.md#package-the-game-on-linux-or-windows)

## Create a light or trigger

For a point light, camera or box trigger, create an empty object with
`scene_group_create` and omit `member_ids`. Add its component with
`scene_components_edit`. Describe `topic:components` with
`rot_tools` and set `arguments.type` to the wire type, such as
`collider`. The reply gives the fields and a direct Add template.
Fill it using the scene guards and target object ID, then verify the
object with `scene_components_inspect`. To create a visible primitive,
use `scene_create`. Its default mesh is a cube.

In the editor, choose **Object → Create Empty**, then **Add Component**
in the Inspector. Choose **Light** to add a Point Light.
[Component reference](components.md)

## Make a first mechanic

On Linux and Windows, ask the app to make the Basic 3D cube turn while
you hold a button. The app can make the change through its Rot connection.

1. **Create.** Discover `visual_script_create` through `rot_tools`. It
   takes the session and revision from `scene_inspect`, the
   `asset_revision` from `asset_inspect` and a `name`, such as `Turn`.
   An optional `folder` is `Assets` or a folder inside it. It writes the
   built-in Visual Script starter and answers with `asset_id`, `source`,
   `asset_revision` and the authored graph's `source_digest` once
   the file has imported. It never replaces a file: a taken name returns
   `asset_exists`. After `create_unconfirmed`, call `asset_inspect` to
   find the file before choosing a new name.
2. **Bind.** `behavior_action_set` adds a button action, such as `turn`
   on the T key.
3. **Write the graph.** `visual_script_source_replace` sends the whole
   graph with the `asset_revision` and `source_digest` from step 1 and
   the latest scene revision. For a 15-degree step each tick while the
   button is held, an `update` event runs
   `{"do":"if","condition":{"get":"button","name":"turn"},"then":[{"do":"rotate","by":[0,15,0],"per_second":false}]}`.
4. **Attach.** `scene_components_edit` adds a Script component with
   `source_kind: "asset"`, the new `asset_id` as the binding's
   `source_id` and the replacement's `asset_revision`. **Edit → Undo**
   removes the component and leaves the file in Assets.
5. **Play.** `behavior_runtime_reset`, `behavior_runtime_play`,
   `behavior_runtime_pause` and `behavior_runtime_step` with an
   `input_frame` that holds `turn`. `behavior_runtime_inspect` reads the
   cube's committed rotation.

The file is an ordinary Visual Script. Select it in Assets and choose
**Edit Visual Script…** to change the angle by hand. If you save while
the app holds an older read, its next replacement is refused with
`source_changed` and your value stays. The app reads the graph again
with `visual_script_source_inspect` before changing it.

## Build a third-person walk

The [Walk Controller exercise](walk-controller.md) covers the native editor
and the guarded MCP route from fresh Basic 3D to a playable controller.

## Apply a shared prefab value

Open the shared asset from **Assets** and use **Agent** in Prefab Mode.
The pane and approval prompt name the prefab. Entering Prefab Mode
ends the scene turn. Send a new request, such as “Warm up the tint on
Coin Mesh,” and choose **Allow Once**. Review the draft. **File → Save** updates the linked instances while
keeping the prefab open. **Back to Scene** returns to your scene
conversation and offers **Save Prefab** if the draft is dirty. Each
visit to a prefab starts a fresh conversation.

You can also ask an app to edit a linked object in the scene and apply
the relevant prefab override. Applying a tint to Coin this way updates
the shared Coin and its linked instances. When the object comes through
several prefabs, say which one takes the change: "apply the flame's size
to the Lantern, not just this stall".

Ask for another prefab in place of one you placed: "turn these three
crates into barrels". The app can list what would be lost before it
changes them.

Ask for a change to one placed copy: "hang a lantern on the red house
only" or "take the door off this house". The house stays linked, and
"apply the lantern to the House prefab" gives it to every house. See
[Add and remove objects on one instance](scene.md#add-and-remove-objects-on-one-instance).

## Put a prefab inside a prefab

Ask an approved external app to open a prefab and place another one inside it, for example
"open the House prefab and put the Door prefab by its front wall". The app
calls `scene_prefab` with `action: open`, then `action: place` with the
inner prefab's `asset_id` and the open prefab's session token and
revision. A `parent_id` is optional: the door goes under the house's root.
`save_stage` saves the house, and every house in the scene gets the door
in one Undo step. Inside the open prefab, `revert` and `unpack` work on
the inner door; `apply` is refused with a message to open the door prefab
instead. The `hash` that `scene_inspect` lists for a prefab asset is the
one its linked instances record, so a house changes hash when its door
changes.

## Change a Lua list setting

Ask the app to change the existing setting. For example, ask it to reorder
the Walker’s stops in [Waypoints](../../examples/content/waypoints/README.md).
The same rows are available in the Script section of the Inspector.

With MCP, pass the object and Script component IDs to
`scene_components_inspect`. Each declared list’s `edit` gives the
matching operation and, for a reference list, its reference kind. To get
the fields for that one change, use `rot_tools` to describe
`scene_components_edit` with the operation in `arguments.operation`.

## Point a Script at another scene

To let a Script load a room with `host.load_additive`, the app calls
`scene_components_edit` with `set_script_reference`, `reference_kind:
scene` and the room's file name, such as `room.scene.json`, as `value`.
The file must be a saved scene in the project folder. `scene_components_inspect`
shows the value as a `scene_ref`. No asset revision is needed.

## Sculpt a terrain

Discover `terrain_create`, `terrain_sculpt` and `terrain_settings` through
`rot_tools`.

`terrain_create` without an `image` writes a flat `Assets/Terrain.terrain`
(then `Terrain 2`, and so on); with one, the heights come from the image.
It places no object: give the mesh to an object with `scene_mesh`.
`terrain_sculpt` takes the inspected session, revision and asset revision,
the terrain's `asset_id`, a `mode`, `radius` and `strength`. Give either
`center`, one `[x, z]` in the terrain's own space, or `stamps`, 1 to 256
centres stamped in order with the same brush, for example a path. A
`stamps` call is one file write and one step in the shared **Edit →
Undo** history, like a drag by hand, so `scene_undo` and `scene_redo`
take it back and put it back. The reply's `revision` is the scene
revision after that step. Sending both is refused.

Three modes shape the ground, each with its settings in an object of the
same call:

- `noise` lays hills up to `strength` units high. `noise` takes `seed`,
  `size`, `detail`, `roughness`, `ridges` and `terraces`.
- `erode` wears the ground at `strength` 0 to 1. `erosion` takes `seed`,
  `water`, `slides` and `rest_angle`.
- `stamp` presses a grey picture into the ground, `strength` units high.
  `stamp` needs `image` (`mountain`, `crater`, `ridge` or an image under
  `Assets/`) and takes `turn`, `join` and `falloff`.

Leave `center`, `stamps` and `radius` out to use `noise` or `erode` on the
whole terrain. Erosion then takes `passes`, 1 to 50. Add `paint_rules` to
paint the shaped ground by slope and height, or send it with mode `paint`
alone to change only the paint:

```json
{"mode": "erode", "strength": 0.5, "passes": 20,
 "paint_rules": {"ground": 0, "steep": 1, "steep_from": 35,
                 "high": 2, "high_from": 6}}
```

The step is named **Shape Terrain** in the Undo history. The same settings
and seed give the same ground.

`terrain_settings` does what the
[Terrain Settings window](terrain.md#change-the-size-or-the-number-of-samples)
does. It takes the inspected session, revision and asset revision and the
`object_id` that shows the terrain, and one of these in each call:

- any of `size`, `height`, `columns` and `rows`. What is left out stays.
  `columns - 1` and `rows - 1` can only grow, both by the same whole factor;
  for other counts the error names those that work.
- `add_neighbor` with a side, `-X`, `+X`, `-Z` or `+Z`. The reply's
  `object_id` is the new terrain's object.
- `match_edges: true`, to make this terrain's edges meet its neighbors, or a
  side such as `"-X"` to meet only the terrain there.

Each is one Undo step credited to the app. A neighbor that cannot be joined
is refused with the reason, and nothing changes. When the terrain is already
as asked, such as edges that meet, the call succeeds with `changed` false,
and there is no file change and no Undo step.

The textures a terrain paints are the material's `terrain_layers`, set
with `scene_material_set`. `terrain_layer_tiling` gives each one its own
repeat: the first entry is layer 1, from 0.05 to 64, multiplying
`uv_tiling`.
Below 1 the texture reads larger, for coarse rock beside fine grass.
Missing entries are 1, null resets them all, and more entries than
layers is refused. `material_inspect` returns one value per layer.
`terrain_layer_normals` gives each layer a normal map (a `normal_linear`
texture, or null for none) and `terrain_layer_normal_strength` its
strength from 0 to 2, 1 when missing. Both follow the layers' order and
are refused with more entries than layers. `material_inspect` lists them
per layer once any layer has a map. Layers and their normal maps show in
Surface HDR only.

## Edit a Screen Color Shader

Call `scene_inspect` with `{"screen_color":true}` to read the exact
source or null and get the active scene token and revision. Discover
`scene_display_set` through `rot_tools`. Pass the inspected token and
revision, and set `screen_color` to the WGSL text or null to clear.
Leaving the field out preserves the shader.

If the reply is `shader_preparing` with `changed:false`, retry the
identical request with its original guards. The editor validates
permissions and scene state again on each call. If the result of a call
is unknown, inspect before acting. A compiler diagnostic includes a line
and column when available. A successful edit shares **Edit → Undo**
and **File → Save** with the creator.

## Add a decal

Add a component of type `decal` to an object with `scene_components_edit`.
Set `texture` to a Base Color texture asset ID, `size` to the box
`[x, y, z]`, `color` to an RGBA tint, `fade` from 0 to 1 and
`sorting_order` for overlaps. `normal_texture` (a `data_linear` texture)
with `normal_strength` dents the surface under it, and `roughness` (low is
wet and glossy) and `metallic` set how it is lit. It paints its own colour;
it cannot read the surface's. It projects down the object's local −Y onto
whatever opaque surfaces lie inside the box; rotate the object with
`scene_transform` to aim it. An object with a decal cannot also have a
mesh renderer, sprite renderer or water. `scene_components_inspect`
returns the fields; `viewport_screenshot` shows the result in the Surface
HDR display.

## Light a room with a Light Probe

Add a component of type `light_probe` with `scene_components_edit` and set
its `radius`, `blend_distance` and `intensity`. Then call
`scene_light_probe_bake` with `expected_session_token` and
`expected_revision` from `scene_inspect`, plus `object_id` and
`component_id` to bake one probe; leave both out to bake every enabled
Light Probe. The editor renders the room from each probe and stores the
result in the probe's `sh` field in one Undo step; it fails as stale if
the scene changes during the bake. Unbaked probes have no `sh` and change
nothing. `viewport_screenshot` shows the room's light on objects inside.

A `light_probe_volume` component fills a box with a grid of probes: set
`size`, `probes` ([x,y,z], 2 to 8 each, at most 256 in all), `intensity`
and `blend_distance`. The same `scene_light_probe_bake` call bakes it,
publishes an HDR under `Assets/BakedLighting` and sets its `baked`. The
result's `volumes` list names each file and counts the probes left out
because they sit inside solid Static scenery.

## Bake lighting into static scenery

Set `static` to true on the Mesh Renderers of scenery that never moves
with `scene_components_edit`. Then call `scene_lighting_bake` with
`expected_session_token` and `expected_revision` from `scene_inspect`. The
editor traces sky light and one bounce at every vertex of those meshes,
publishes the result as a content-addressed HDR under
`Assets/BakedLighting` and stores it in the scene's `baked_lighting` in one
Undo step. The result names the texture and counts the renderers and
vertices. It fails as stale if the scene or project assets change during
the bake. Bake Light Probes afterwards so they capture the baked room.

## Make an object break

There is no MCP command for **Component → Create Pieces**; ask the creator
to choose it on the object, or build a prefab with a `rigid_body` and a
`collider` on each piece and name it as `pieces` on a `breakable`.

## Make a ragdoll

There is no MCP command for **Component → Create Ragdoll**; ask the
creator to choose it on the character's Animator object, or build the same
parts with `scene_components_edit`. Give each main bone a `rigid_body` with
`body_type` `kinematic`, a `collider` from the bone to its child, and a
`joint` whose `connected_body` is the nearest ragdoll bone above it: `hinge`
with `limits` for elbows and knees, `ball` with `limits` elsewhere. A Ball
joint's limits are measured from the pose the scene places both bones in.
A script makes the character go limp with `animator.enabled = false` and
`body.body_type = "dynamic"` on each bone, in one tick; see
[Make a ragdoll](physics.md#make-a-ragdoll). `behavior_runtime_step` and
`behavior_runtime_inspect` show where the bones come to rest. To get it up
again, the script places the character with `animator:body_pose()`, sets the
bodies back to `kinematic` and calls `animator:play_from_pose(state, 0.5)`,
in one tick; see [Get up again](physics.md#get-up-again).

## Make a car

Add a `vehicle` component with `scene_components_edit` to an object that
has a Dynamic `rigid_body` and a box `collider`. Leave out `wheels` fields
you do not need: each wheel takes `position` (the top of its spring in the
object's space; the car faces `-Z`), and optionally `object` (a child
object that shows the wheel), `radius`, `rest_length`, `stiffness` (N/m),
`damping` (N·s/m), `grip`, `steers` and `drives`. The component takes
`max_engine_force`, `max_brake_force` and `max_steer_degrees`, and an
optional `engine` (`{}` is the default engine and gearbox; the catalog
lists its revs, `torque_curve`, `gears` and shift fields), which replaces
`max_engine_force`. A wheel object cannot hold a `rigid_body` or a
blocking `collider`. `scene_components_inspect` returns the fields. A
script drives the car with `throttle`, `brake`, `steer` and `handbrake`
on `host.self:component("Vehicle")` and reads `rpm` and `gear`;
see [Drive a car with a Vehicle](physics.md#drive-a-car-with-a-vehicle).
`behavior_runtime_step` and `behavior_runtime_inspect` show where it goes.

## Give a material a surface shader

Discover `material_inspect` and `scene_material_set` through `rot_tools`.
Each material's `surface_shader` is its WGSL source or null. In
`scene_material_set`, set `surface_shader` to the source text, or null to
clear it; leaving the field out keeps it. The function must be
`fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32>`
with only `let` statements and one `return`. It may take a fourth
argument, `time: f32`, the seconds of Play, to animate. The same source
may also, or instead, declare `fn emission` with the same arguments: it
returns the light the surface gives off, and values above 1 glow.
`fn roughness` and `fn metallic` take `base: f32` in place of the colour
and return an `f32`. `fn normal` has the arguments of `fn surface`; its
`base` is the world-space shading normal and it returns the normal to
light with. Any function may call `base_texture(uv)`, which returns the
material's Base Color texture at that UV as a `vec4<f32>`, and the
matching `roughness_texture`, `metallic_texture`, `emissive_texture`,
`occlusion_texture` and `normal_texture` (a decoded `vec3<f32>`), and the
shader's own `texture_a(uv)` and `texture_b(uv)`; no other call is allowed. A source that fails is
refused with `invalid_shader` and the compiler's message, and nothing
changes.

Arguments after `world` and `time` are named parameters (`f32` to
`vec4<f32>`, up to four). `material_inspect` lists them per material in
`shader_parameters_declared` with their types. Set values with
`shader_parameters` in `scene_material_set`, for example
`{"stripe": [0.8, 0.05, 0.03], "bands": 4}`; omitted keeps them, null
clears them. Changing a value never recompiles the shader.

`texture_a` and `texture_b` read the material's `shader_textures`, for
example `[{"texture": "asset-…", "linear": true}]`: the first entry is
`texture_a`, the second `texture_b`, and a null texture reads white. Use
`"linear": true` for data such as noise and masks. Pick a texture with
the `data_linear` role. On Linux an app can set this `texture_role` with
`asset_import`. Leave `linear` false for a `base_color_srgb` image. `material_inspect` lists the
ones the shader calls in `shader_textures_used`. A material cannot have
both `shader_textures` and `terrain_layers`.

`height_texture` with `height` in metres gives a surface depth, and `coat`
with `coat_roughness`, `coat_texture` and `coat_roughness_texture` a clear
coat; see [Set the look](look.md#give-a-surface-depth-with-a-height-map).
All three textures need the `data_linear` role. Omitted fields keep their
values and null clears a texture. A material with `terrain_layers` takes
neither, and one with `shader_textures` takes no coat textures: the call
is refused and says which slots they share. `fn clear_coat(base: f32, uv:
vec2<f32>, world: vec3<f32>) -> f32` in the shader returns the coat's
strength.

To build the same effect without WGSL, send a `material_graph` instead of
`surface_shader`; `rot_tools` **describe** of `scene_material_set` lists
every node kind. A `sample_texture` node reads `shader_textures` slot
`"a"` or `"b"`. Its `channel` `"color"` outputs a Color and `"r"`, `"g"`,
`"b"` or `"a"` a Float. Connect Float nodes to its optional `u` and `v`
inputs, for example `uv_v` or a scrolled `uv_u`; an unconnected one uses
the mesh UV. Set the slot's texture with `shader_textures` in the same
call. `material_inspect` returns the graph with each node's slot and
channel, and `shader_textures_used` lists the slots the connected graph
samples. The `output` node requires `color` and takes optional
`emission` (a Color) and `roughness`, `metallic`, `opacity` and `coat` (Floats);
an omitted one keeps the material's own value, and `opacity` applies to
`alpha_mode` `"blend"` only.

The maths nodes `add`, `subtract`, `multiply`, `divide`, `one_minus` and
`clamp` take two Floats or two Colors and output the same type; `divide`
by 0 gives 0. `sine` counts in turns, so `{"type":"sine","value":"time"}`
makes one full pulse per second from −1 to 1. `power` needs an
`exponent` above 0, `clamp` needs `min` and `max`, and `smoothstep`
needs `edge0` and `edge1`, which must differ; reversed edges fade out.
`world_x`, `world_y` and `world_z` output the surface's world position in
metres. A refused graph names the node and input to fix.

## Make material instances

A material instance file names a `parent` material file and holds only
the fields it overrides. To create one, call `scene_material_set` with a
new `material_id`, `parent` set to the parent's asset ID and
`overrides`, for example `{"name":"Red Paint","tint":[0.8,0.1,0.1]}`. The
file is written beside the parent; assign it with
`scene_material_assign`. To change an instance, send `overrides` again: a
field sets that override, `null` reverts it to the parent's value, and an
omitted field stays as it is. Shader parameters are overridden one by one
under `shader_parameters`. Sending a whole `material` to an instance is
refused; the shader, graph, alpha mode, `shader_textures` and
`terrain_layers` always come from the parent.

`material_inspect` adds `instance.parent` and `instance.overridden` to an
instance's row, and `asset_inspect` lists each material file with its
`parent` and its effective `hash`, which changes when its parent does.
Editing the parent refreshes its instances in the open scene in the same
Undo step.

## Debug a script with an AI app

Ask the connected app to set a breakpoint in a project Lua asset, start
Play and inspect the stopped script. The app uses the same breakpoints
and stopped run as the **Script Debugger** panel. You can step or
continue from either interface.

The app can discover `script_debugger_inspect`,
`script_debugger_breakpoint` and `script_debugger_resume` through
`rot_tools`. Setting a breakpoint uses the asset ID and accepted hash
from `asset_inspect`. Inspecting a stopped stack and resuming both use
the run and stop IDs from `script_debugger_inspect`.

In a Visual Script the breakpoint names an `action` by its place in the file,
such as `events[0].actions[2]`, in place of the `line`. The tools report the
same place for breakpoints and stops, and a step goes to the next action.

## Run every Play Check

The app can run the open scene's saved Play Check with `play_check_start`
and read the result with `play_check_inspect`. To check every scene in the
project, an app that can run commands uses the command line instead:
`rot-editor --test <project> --json` prints each scene's status, failed
expectations and script error location, and exits 1 when a check failed.
See [Run every Play Check](play-and-build.md#run-every-play-check). It
reads the saved files, so ask the app to save the scene first. There is no
MCP tool for a project-wide run.

## See what changed in Git

When the project is in a Git repository, each `asset_inspect` asset and
model row that differs from the last commit has `vcs`: `modified`, `new`,
`deleted`, `renamed` or `conflict`. Rows without changes have no `vcs`.
The app cannot commit or discard through Rot; only you can, in
**Window → Version Control**. See
[Working with Git](assets.md#working-with-git).

## Pause AI edits

1. Open **AI Connection** and click **Pause AI Edits** when you want
   some time to edit. The connected app can still read the scene.
2. Clear **Pause AI Edits** in the same panel when the app can continue editing.
3. To disconnect an app, select **Disconnect** for its session in **AI
   Connection**, or ask the app to call `project_disconnect`. Reconnecting
   to the current editor requires fresh approval. Other approved sessions
   keep working.

See the [MCP guide](../../crates/rot-mcp/README.md#working-with-the-scene)
for examples of what you can ask your AI app to do.
