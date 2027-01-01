# Make a third-person walk in Basic 3D

Create a [Basic 3D project](getting-started.md#create-a-project) on Linux
or Windows. This exercise uses its Cube, Ground and Gameplay Camera. The
optional Walk Controller is an ordinary Lua file in your project's Assets.
You can change its script or tune each attachment's speed in the Inspector.

To be led through the first part step by step, choose **Help → Tutorials**
and [follow the tutorial](getting-started.md#follow-the-tutorial).

## Set up the walker

1. Choose **Assets → Create → Walk Controller…**, enter **Walk** and click
   **Create**. Select **Cube** and click **Add Component** in the Inspector.
   Scroll to **Script** and choose **Walk.lua**. With the keyboard, type
   `Script`, press Enter, type `Walk` and press Enter again. Check that
   **Source** shows **Walk.lua**. The `speed` property starts at 3 world
   units per second. Enter another nonnegative speed to tune this player.
2. Add a **Character Controller** to Cube. Set Cube's **Position Y** to 0.55
   and **Scale** to (0.4, 1, 0.4). Set **Radius** to 0.30, **Height** to 1.0 and **Step Height**
   to 0.25. Add a box **Collider** with role **Blocker** to **Ground**.
   Use **Fit to Mesh** so the top of the collider meets the visible floor.
3. Open **Edit → Project Settings… → Input Actions**. Create two **Axis**
   actions with the IDs below. The starter reads world X and Z so the route
   keeps the same controls when you reframe the camera. Diagonal input is
   normalized and the controller handles contact with solid surfaces.

   | ID | Negative | Positive |
   | --- | --- | --- |
   | `move_x` | A | D |
   | `move_z` | W | S |

4. Select **Gameplay Camera** and set **Camera Mode → Third Person Follow**.
   Pick **Cube** as **Target**. Try **Pivot Height** 0.5 and **Arm Distance**
   4.5. Compare other starting distances in the
   [framing examples](scene.md#try-a-different-framing) or enter your own.

## Lay out a short route

Add cubes at these world positions and scales. Give each a Box Collider
with role Blocker and choose **Fit to Mesh**. The opening is 1.3 units wide
and the step rises 0.16 units. Use the Game camera to check that the visible
cube and its path both have room.

| Object | Position X, Y, Z | Scale X, Y, Z |
| --- | --- | --- |
| Left post | −0.9, 0.9, −1.5 | 0.5, 1.8, 0.5 |
| Right post | 0.9, 0.9, −1.5 | 0.5, 1.8, 0.5 |
| Low step | 0, 0.08, −3 | 2, 0.16, 1 |
| Wall | 0, 1, −5 | 4, 2, 0.5 |

Open **Game** and press **Play**. Hold W to pass the doorway and step,
then stop at the wall. Release the key to stop walking. Try W+D on clear
ground to compare diagonal and straight movement. Use **Stop** before
tuning the authored speed or framing. Save the scene to keep them.

## Assemble or tune through MCP

Open the project and **Game**, then approve the client. Call the advertised scene and runtime tools directly. Discover additional
commands with `rot_tools` and inspect `topic:components` for component shapes.

1. Find Cube, Ground and Gameplay Camera with `scene_inspect`. Call
   `asset_inspect` for the current asset revision. Use `lua_script_create`
   with `template: "walk_controller"`, a `name` such as `Walk`, and the
   inspected session, scene and asset guards. Its Ready receipt gives
   `asset_id`, relative `source`, the accepted asset revision and
   `source_digest`. A duplicate name returns `asset_exists`. On
   `create_unconfirmed`, inspect Assets for the source before retrying.
2. Use `behavior_action_set` for the two `axis1d` actions above. Use
   `scene_create` and transforms for the route cubes. With
   `scene_components_edit`, add the Box Colliders, Character Controller,
   and a Script with `source_kind: "asset"`. For the stock cube meshes,
   a Box Collider with zero offset and local half extents `[0.5,0.5,0.5]`
   follows the object's Scale. For other meshes, add the collider first,
   then use `fit_box_to_mesh` in a separate call. The Script binding uses Cube's
   `object_id`, the receipt's `asset_id` as `source_id`, `enabled: true`
   and `properties: {}`. Carry the current asset revision when attaching.
   Undo of the scene attachment keeps the Lua file in Assets.
3. Inspect the existing Gameplay Camera component before replacing its
   `view` with `third_person_follow` targeting Cube. Use the component
   schema and `topic:camera_framing` for the view fields. Preserve the
   camera's identity, priority and output.
4. Reset and Play the assembled scene with the runtime tools. For a
   repeatable check, Pause and read `behavior_runtime_inspect`. For
   `behavior_runtime_step`, pass `run_id` and `tick` as `expected_run_id`
   and `expected_tick`. Pass `input.map_identity` and `input.epoch` as
   `expected_map_identity` and `expected_input_epoch`. Use
   `{"move_z":{"type":"axis1d","value":-1}}` as `input_frame` to walk forward.
   Inspect the completed step for the next guards and committed Cube
   transform. At 60 Hz and speed 3, each clear straight tick travels about
   0.05 units once the player has settled. Capture Game once the view updates.
5. Change only `speed` through `scene_components_edit` using
   `set_script_number`. After a stale-revision refusal, reread and keep
   any new camera framing. Reset and repeat the same input to compare
   displacement. On Windows, use **File → Save** in the editor. On Linux,
   an app can read `scene_persistence_inspect` before `scene_save`.

## Play it with others

In a network session the starter moves the player in the game that controls
it, and every other game believes it. To let the host decide instead, and
still move at the key press, replace the script's text with this one and
turn on **Host Decides** on the player's **Net Sync**. It walks the same way.
[Let the host decide where a player is](networking.md#let-the-host-decide-where-a-player-is)
says what else changes; the main difference is that this step goes through
Dynamic Rigid Bodies.

```lua
return {
    properties = { speed = 3.0 },

    on_predict = function(state, input, dt, host)
        -- Clamp the planar input length so diagonals keep the same top speed.
        local x, z = input.move_x, input.move_z
        local length = math.max(1, math.sqrt(x * x + z * z))
        local travel = math.max(0, host.properties.speed) * dt / length

        -- Use the controller's ground snap, and descend while airborne.
        local down = state.grounded and 0 or -4 * dt
        local moved = host.move(state, {x * travel, down, z * travel})
        state.grounded = moved and moved.grounded
    end,
}
```
