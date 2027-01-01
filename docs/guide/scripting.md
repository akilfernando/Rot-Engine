# Write a script

Start with **Cube** in a **Basic 3D** project. To add behavior without
writing code, use a [Visual Script](visual-scripts.md) instead.

## Make a Lua file and attach it

1. Choose **Assets → Create → Lua Script…**, name the script **Turn**
   and click **Create**. The file appears as `Turn.lua` in **Assets**.
2. Open `Assets/Turn.lua` in your code editor and replace its contents
   with this script. It turns the cube around its local Y axis.

   ```lua
   return {
       properties = { speed = 1 },

       on_start = function(transform, properties, host)
           host.log("Turning at " .. properties.speed)
       end,
       on_update = function(transform, properties, dt)
           local speed = properties.speed
           transform.rotation[2] = transform.rotation[2] + speed * dt
       end,
   }
   ```

3. Select **Cube** in **Hierarchy**. Click **Add Component → Script**
   and choose **Turn.lua**. Check **Source** in the **Script** section.
4. Set `speed` to `2` in the **Script** section and press Enter. Each
   attachment can override the script's default independently.

For a script without a `properties` declaration, choose **Add Property** in
its **Script** section, then select **Number**, **Boolean**, **Vector3** or
**Sound Cue**. The dialog creates the property on that attachment. Edit
existing properties from their rows in the Inspector.

## Make a character walk

Try the [Walk Controller exercise](walk-controller.md) to attach an editable
Lua starter, bind controls and build a short third-person route.

## Wire objects, assets and prefabs

Add a field such as `target = "object"` or `projectile = "prefab"` inside
`properties`. Drag an object from **Hierarchy** or a prefab from **Assets**
onto the field. You can also open the field's picker and search for the
target. Click an assigned field to reveal its target. Undo restores the
previous value. To fill fields on one object from several others, lock the
**Inspector** with the padlock at its top first; then clicking or dragging
other objects does not take the **Inspector** away. Use **File → Save** to keep the assignment through rename,
asset moves, and reopening the scene.

Use `props.target` as an Object handle or pass `props.projectile` to
`host.spawn(props.projectile, transform)` from a callback. Build carries the
prefab and its required resources into the game. If you remove a property
from the script, expand **Unused** to review or remove its saved value.

Add tags in the Inspector header under **Tags**. Find tagged objects from
Lua with `host.find_with_tag("player")` or `host.find_all_with_tag("coin")`.

Sound has its own page: [Add sound](audio.md).

## Call another script

One script can run functions that another script offers, like calling a
method on another component in Unity. Open the
[Script Calls sample](../../examples/content/script-calls/README.md) and
press **Play**: a lever opens a door through the door's script, and the
camera follows the runner.

1. In the script that offers something, add a `functions` table. Each
   function receives that script's own `properties` and `host`, then
   whatever the caller passes:

   ```lua
   functions = {
       open = function(properties, host, by)
           host.log("Opened by " .. by)
       end,
   },
   ```

2. In the calling script, add a `door = "object"` property and drag the
   door from **Hierarchy** onto it. In `on_start`, get its script by file
   name: `door = properties.door:script("Door")` for `Assets/Door.lua`.
3. Call it with `door:call("open", host.self.name)`. The call runs at once
   and returns the function's results. `door.properties.height` reads the
   door's properties; they cannot be changed from the caller.

Values are copied each way, so a table the caller changes afterwards does
not change the door's copy. If the door script is disabled, its object is
inactive, it has not started or it has no such function, the call stops
Play with an error that names the script and the object. Check
`door.enabled` and `door.object.enabled` first when that can happen, or
catch the error with `pcall`:

```lua
local ok, message = pcall(door.call, door, "open", host.self.name)
if not ok then host.warn(message) end
```

`pcall` returns `false` and the message with its file and line, and Play
goes on. It never catches the instruction or memory limit. The rules are
in [Script](../LUA-API.md#script) and
[Catching an error](../LUA-API.md#catching-an-error).

To move a camera after everything else has moved in a tick, use
`on_late_update` instead of `on_update`. It runs after every script's
`on_update`, and reading another object's pose in it gives where that
object moved this tick, so the camera does not trail one tick behind.

To move a character that a network game plays without delay while the host
decides, write its movement as `on_predict`. It works the same in a game
without a network. See
[Steps that can run again](../LUA-API.md#steps-that-can-run-again).

## Give an object a component while the game runs

A script can add a Light when a torch catches fire, or a Rigid Body when a
crate breaks loose, and take it away again. Attach this script to an object
and press **Play**. The light comes and goes every second.

```lua
-- Assets/Beacon.lua
local light
local seconds = 0
return {
    on_update = function(transform, properties, dt, host)
        seconds = seconds + dt
        if seconds < 1 then return end
        seconds = 0
        if light then
            light:remove()
            light = nil
        else
            light = host.self:add_component("Light", {
                color = { 1, 0.6, 0.2 },
                intensity = 5,
                kind = { type = "point", range = 8 },
            })
        end
    end,
}
```

Select the object in **Hierarchy** during Play. The **Inspector** shows
**Point Light · Runtime** while the light is there. You cannot edit it,
**Apply to Scene** leaves it out, and **Stop** takes it away.

The handle works from the next tick. After `remove` it raises an error, so
set your variable to `nil` as the script does. `Object:remove_component`
also removes a component the object was saved with.

You can add a Light, Mesh Renderer, Sprite Renderer, Trail Renderer, Line
Renderer, Particle System, Audio Source, Collider, Rigid Body, Force Volume,
Decal, Look At or Navigation Obstacle. For a Script, an Animator, UI or
anything else, make a prefab that has it and call `host.spawn`.

A save does not record these changes. Return what matters from `on_save` and
add the component again in `on_load`:

```lua
on_save = function() return { burning = light ~= nil } end,
on_load = function(transform, properties, data, host)
    if data.burning and not light then
        light = host.self:add_component("Light", { intensity = 5 })
    end
end,
```

In a networked game the change is made only in the game whose script ran.
[Add and remove components](../LUA-API.md#add-and-remove-components) lists
the fields, the limits and how to name a mesh, material or sound.

## Move between waypoints with vectors and lists

Open `examples/content/waypoints/patrol.scene.json` and press **Play**. The
walker visits four posts in the order its script's list names them.

1. A list of object references is declared with the word alone in a table:
   `stops = { "object" }`. `{ "asset" }`, `{ "prefab" }` and `{ "scene" }`
   declare the other lists, and `{ "number", 1, 2 }` a list of numbers.
2. Select **Walker**. Its **Script** section has a row for each entry of
   `stops`, with the same picker as a single reference. Drag an object
   from **Hierarchy** onto a row, click **Add Entry** for another row, or use
   **Move Up**, **Move Down** and **Remove Entry**. A list holds up to 64
   entries.
3. In Lua, `properties.stops` is an array of Object handles, with `false`
   for an empty row so the positions stay the same.
4. `speed = { 2, min = 0.5, max = 8 }` gives a number a range, like
   `[Range]` in Unity or `ClampMin` and `ClampMax` in Unreal. The
   Inspector shows a slider with the number beside it; drag it, use the
   arrow keys on it, or type a value inside the range. One drag is one
   Undo step, and **Escape** during a drag puts the value back.
5. `after_last = { "loop", options = { "loop", "stop" } }` makes a text a
   choice, shown as a dropdown. Choose **stop** and the walker stays at
   the last post. If a script later drops an option that a scene saved,
   the field shows the default and the saved text appears under
   **Unused**.
4. The script moves with `vec3.move_towards` and turns with `euler.look`.
   The `vec3` and `euler` functions take and return plain `{x, y, z}`
   tables; see [Vector and rotation maths](../LUA-API.md#vector-and-rotation-maths).

Duplicate the walker and its posts together and the copy's list names the
copied posts. If you change `stops` to another kind in the script, the
saved list stays under **Unused** until you remove it.

## Shape motion with a curve

Open `examples/content/curves/lift.scene.json` and press **Play**. The
platform rises, waits at the ledge and drops, over and over. Its height
comes from a curve, like Unity's `AnimationCurve` field or a float curve in
Unreal.

1. A table with a `curve` key declares one: `fade = { curve = "ease_out" }`
   starts from a preset (`linear`, `ease_in`, `ease_out`, `ease_in_out` or
   `constant`), and `lift = { curve = { { 0, 0, "smooth" }, { 1.5, 2 } } }`
   lists keys of a time, a value and an optional ease.
2. Select **Platform**. The `lift` row shows the curve's shape; click it to
   open the curve editor under the row. Drag a key to move it (each drag is
   one Undo step, and **Escape** during the drag puts it back),
   double-click the box or click **Add Key** to add one, and **Delete Key**
   to remove the chosen key. **Key Time**, **Key Value** and **Ease** edit
   the chosen key, and **Preset** replaces the whole curve.
3. In Lua, `properties.lift:evaluate(t)` gives the value at time `t`, and
   `properties.lift.duration` is the last key's time. Before the first key
   and after the last the curve holds the end values.

An AI app sets the keys with the `set_script_curve` operation of
`scene_components_edit`. The full rules are in
[Curves](../LUA-API.md#curves).

## Group fields that belong together

A table with a `group` key declares a property of named fields, like a
`[Serializable]` class field in Unity:

```lua
wave = { group = { count = { 3, min = 1, max = 10 }, delay = 0.5, enemy = "prefab" } },
```

1. Select the object. The **Script** section shows **wave** as a foldout;
   click it, or Tab to it and press Space, to fold it. Each field inside is
   drawn as it would be on its own, so `count` has a slider.
2. In Lua, `properties.wave.count` reads one field.
3. An AI app sets one field with the name `wave.count` and the operation
   for its type, such as `set_script_number`.

A group holds up to 16 fields and never another group. If the script stops
declaring a field, the next edit of the group drops its saved value and
says so in the **Console**. The rules are in [Groups](../LUA-API.md#groups).

## Arrange the Inspector for a script

Open `examples/content/script-layout/drones.scene.json` and select
**Walker**. Its script declares ten properties, and a `layout` list beside
them arranges the **Script** section, like `[Header]` and `[Tooltip]` in
Unity or categories and `EditCondition` in Unreal.

1. `{ group = "Motion" }` starts a heading that folds; the rows after it
   belong to it until the next heading. `open = false` starts it folded, as
   **Debug** is. Click a heading, or Tab to it and press Space.
2. `{ "speed", tip = "Metres per second." }` gives a property a tip: hover
   its name to read it.
3. `show_if = { mode = "fly" }` on **Flying** shows that group only while
   `mode` is `fly`. Choose **fly** and it appears at once; Undo hides it
   again. A hidden field keeps its value, and the script still reads it.
4. `{ note = "..." }` adds a line of dimmed text under **mode**, and
   `{ label = "..." }` a line of plain text. Either can take `show_if`.
5. `{ row = { "speed", "distance" } }` puts two fields side by side. Each
   is still its own edit: change both, and Undo takes back one at a time.
6. `{ "label", read_only = true }` under **Debug** shows the field greyed
   out. The Inspector does not change it; the scene file and MCP can.
7. Properties the list leaves out follow at the end, in the order
   `properties` declares them.

Under the fields, `Editor/drone_path.lua` draws the drone's path in a box.
Change **distance** or choose **fly** and the drawing follows. See
[Draw in a panel or the Inspector](editor-scripts.md#draw-in-a-panel-or-the-inspector).

If the layout has a mistake, every property still shows, in declaration
order, under one warning line that names the row. The rules are in
[Inspector layout](../LUA-API.md#inspector-layout).

## Complete Lua in your code editor

On Linux, choose **Assets → Create → Lua Completion Files**. Rot writes
`.luarc.json` and `rot-lua-api.lua` in the project folder, and a Lua
language server in your code editor then completes `host`, the handles,
`vec3` and `euler`. If the project already has a `.luarc.json` that Rot did
not write, Rot asks first; choose **Replace** or **Cancel**. Builds and
packages leave both files out.

Game UI has its own page: [Build game UI](ui.md).

## Test and revise

1. Click **Play**. Open **Console** and look for the message from
   `on_start`. Click **Stop** to return to the editing pose.
2. To try a change during Play, change the speed calculation and save
   the Lua file. Rot reloads the script from **Assets** during Play.
   Watch the cube to see the change take effect.
3. If a script fails, select the error in **Console** to read its full
   message. Double-click the row or click **Open Source** to open the
   project file at the reported line. Save the fix and restart **Play**.

Set **Editor Executable** in **Edit → Preferences → External Tools**.
Add one row for each argument, in the order your editor expects them.
Use `{file}` for the script path, `{line}` for the line number and
`{workspace}` for the project folder. If your editor expects a single
file-and-line argument, enter `{file}:{line}` in one row. Keep paths with
spaces in a single row and enter any literal quotes or backslashes directly.
Tab reaches **Move Up**, **Move Down** and **Remove Argument**. Enter or
leaving a field applies a valid edit, Escape cancels the current edit, and
**Ctrl+S** saves the preferences.

**Ctrl+F** focuses the Console search. **Escape** clears the search,
then a second press leaves the search field. **Clear on Play** starts each Play session
with an empty Console. Uncheck it to compare messages across runs.

## Add a command to try things during Play

Add a command in `on_start` to change the game while it runs, for example
to shorten a ray or list what a script is watching:

```lua
on_start = function(transform, properties, host)
    host.commands.add("range", "Set how far the ray reaches in metres", function(words)
        range = tonumber(words[1]) or range
        host.log("Ray reaches " .. tostring(range))
    end)
end,
```

During Play, type `range 4` in the Console's command line and press Enter.
The handler gets the rest of the line as a list of words and runs at the
start of the next tick. `help` lists the commands. To time part of a
callback, wrap it in `host.profile.scope(name, fn)` and read its row in the
Profiler's **Scripts** tab. The [Debug Draw sample](../../examples/content/debug-draw/scanner.scene.json)
does both; see
[Type a command into the game](play-and-build.md#type-a-command-into-the-game).

## Draw lines and shapes from a script

To see what a script sees, draw it. `host.debug.line`, `ray`, `box`,
`sphere` and `text` draw for one tick, or longer with a `duration`:

```lua
local hit = host.raycast(origin, direction, 8)
if hit then
    host.debug.line(origin, hit.point, { color = {0.2, 1, 0.3} })
    host.debug.sphere(hit.point, 0.12, { duration = 1 })
    host.debug.text(hit.point, hit.object.name)
end
```

1. Open the [Debug Draw sample](../../examples/content/debug-draw/scanner.scene.json)
   and click **Play**. A scanner turns and draws its ray, a sphere where
   the ray hits, the object's name and distance, and a short trail. In
   the far corner it draws a blue box, lists what is inside it with
   `host.overlap_all`, and outlines each of those objects in white as two
   balls bounce in and out.
2. Click the **Game** tab. Turn off **Debug Draw** in the Game view to hide
   the shapes there; the Scene view still shows them.
3. Click **Stop**. The shapes clear, as they do on a scene change.

Shapes are drawn on top of everything unless you pass `depth_test = true`,
which hides them behind nearer geometry. A `{x, y}` point draws on the 2D
plane. A shape with a bad value is skipped with one warning naming the
script, and a frame shows at most 2,048 shapes. Drawing never changes the
game: a replay or a Play Check runs the same with or without it.

A built game draws the shapes only when it starts with `--debug-draw` or
with `ROT_DEBUG_DRAW=1` set; otherwise the calls do nothing. To read what a
built game logged, see [Find the log of a built game](play-and-build.md#find-the-log-of-a-built-game).
All the options are in the [Lua API](../LUA-API.md#debug-drawing).

## Set a breakpoint

1. Open **Window → Script Debugger**. Choose a Lua file, enter the line
   number and click **Add Breakpoint**. In Rot Yard’s Lift scene, try
   line 16 of `Assets/Sliding Gate Motion.lua` to inspect the `held` local.
2. Start **Play**. The debugger opens when a script reaches a breakpoint.
   Select a frame in **Call Stack** to inspect its **Locals**. Expand a
   table to inspect its entries.
3. Step through the code:
   - **Step** (**F10**) runs the current line and stops at the next line of
     the same function, stepping over the functions it calls.
   - **Step Into** (**F11**) stops at the next line that runs, including
     the first line of a function the current line calls.
   - **Step Out** (**Shift+F11**) runs until the current function returns
     and stops in its caller, on the line of the call.
   - **Continue** (**F5**) runs to the next breakpoint; **Shift+F5** stops
     Play. Change these keys under **Keyboard Shortcuts**.

Use the check box to temporarily disable a breakpoint and **Remove** to
delete it. Rot saves breakpoints with the project’s editor settings. You can also
choose a shared Lua module and step through its code while a caller runs.
A breakpoint in a function another script runs through `Script:call` stops
in that script, with the caller below it in **Call Stack**.
Restart **Play** after adding the first enabled breakpoint to a running
session. Breakpoints engage after the run finishes initializing, so
`on_start` itself never stops; a coroutine it starts does after its first
`host.wait`. Breakpoints also stop in event listeners, in UI callbacks such as
`on_click` and after a wait.

A Visual Script has breakpoints on its actions:
[Stop on an action](visual-scripts.md#stop-on-an-action).

The same breakpoints stop a running Development Build:
[Debug the scripts of a running build](play-and-build.md#debug-the-scripts-of-a-running-build).

### Watch values

**Watches** shows chosen values at every stop. Type a path such as `held`,
`props.open_x` or `transform.translation.1` and click **Add Watch**, or
right-click a row in **Locals** and choose **Add Watch**. A path starts with
a local of the frame selected in **Call Stack**, then names table entries by
name or by number (`list.1`). Edit a watch in place and press Enter, or click
**Remove**. A project keeps up to 32 watches with its breakpoints.

A watch is not code: nothing runs to read it. It reads the copy of the
values the stop took, so it shows **not found** when the frame has no such
local or the table no such entry, and **past the stop's limits** when the
value lies deeper or further than the stop keeps (two table levels, 16
entries a table, 64 locals). Upvalues and globals are not searched.

### How stepping treats calls

- **Tail calls.** `return f(x)` replaces the current function. Step Into
  stops in `f`. Step and Step Out finish `f` and stop in the original
  caller.
- **Coroutines.** Step Into on a line that resumes a coroutine stops in the
  coroutine. Step over a `coroutine.yield` stops at the next line of the
  code that resumed it. Step Out of a coroutine stops on the line that
  resumed it, whether it yielded or ended.
- **Breakpoints on the way.** A breakpoint reached during a step stops
  there, and the step ends.
- **Caught errors.** An error caught by `pcall` leaves the failed function
  without a return. Step Out from it stops on the line of the `pcall`.
- **The outermost function.** Step Out from the callback itself acts as
  Continue. Step and Step Into past its end pause Play after the tick.

Stepping never charges the instruction budget, and stopping Play at a stop
discards the whole tick, whichever step reached it.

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
