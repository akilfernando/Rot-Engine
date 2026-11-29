# Write a script

Start with **Cube** in a **Basic 3D** project.

## Make a Lua file and attach it

1. Choose **Assets → Create → Lua Script…**, name the script **Turn**
   and click **Create**. The file appears as `Turn.lua` in **Assets**.
2. Open `Assets/Turn.lua` in your code editor and replace its contents
   with this script. It turns the cube around its local Y axis.

   ```lua
   return {
       on_start = function(transform, properties, host)
           host.log("Turning at " .. (properties.speed or 1))
       end,
       on_update = function(transform, properties, dt)
           local speed = properties.speed or 1
           transform.rotation[2] = transform.rotation[2] + speed * dt
       end,
   }
   ```

3. Select **Cube** in **Hierarchy**. Click **Add Component → Script**
   and choose **Turn.lua**. Check **Source** in the **Script** section.
4. Click **Add Number Property**. Name it `speed` and set **Value** to
   `2`. Press Enter to add it. Each attachment can use a different
   value with the same script.

## Test and revise

1. Click **Play**. Open **Console** and look for the message from
   `on_start`. Click **Stop** to return to the editing pose.
2. To try a change during Play, change the speed calculation and save
   the Lua file. Rot reloads the script from **Assets** during Play.
   Watch the cube to see the change take effect.
3. If a script fails, check the status bar and **Console** for the
   reported error. Fix the file and save it. Use **Stop** and **Play**
   to try from the beginning.

Use **File → Save** to keep the component and its properties in the
scene. Keep the Lua file in the project with the scene.

Put reusable helpers in files such as `Assets/Scripts/util.lua` and return
the functions you want to share in a table. In attached scripts, use
`local util = require("Scripts/util")`. Save the helper during Play to
reload its callers. Use `on_enable`, `on_disable`, and `on_destroy` for
object lifecycle work, and `host.destroy(object)` to remove an object during
the current run.

See the [Lua API](../LUA-API.md) for callbacks, input, physics, audio
and animation. Next, [add physics](physics.md).
