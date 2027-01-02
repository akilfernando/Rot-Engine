# Play and build

The **Basic 3D** project includes a **Gameplay Camera**. Open its scene
to try these steps.

## Check the Game view

1. Click the **Game** tab to preview the scene from its active camera.
   If the scene has none, click **Create Camera** in the Game view.
2. Open the **Aspect Ratio or Resolution** dropdown and try **16:9** for a
   fixed frame. **Free** fits the view, while **Project Size** previews
   the player window's proportions.
3. To see the game at an exact size, choose **1920 × 1080** or another
   resolution below the ratios, or **Custom…** to type a width and height
   from 16 to 4096 (Enter applies, Escape cancels). The game draws at that
   many pixels and the image is scaled to fit the view. Scripts read that
   size as the screen and the pointer in its pixels, and Render Scale still
   applies. A size the graphics device cannot hold draws at the largest
   size that fits, with a line in the Console. With split-screen cameras
   the views draw at about that resolution. When the project sets a
   **Pixel Size**, the menu also offers it, listed with its size as
   Pixel Size (320 × 180). It shows the game as the built game does: in whole-number
   steps with bars (see [Draw pixel art at a fixed size](#draw-pixel-art-at-a-fixed-size)).
4. To see the game on a phone, choose **Phone, Round Hole**, **Phone, Notch**
   or **Phone, Pill** in the same menu; beside each is the size on its side.
   The view draws the rounded corners and the cut-out over the picture.
   A **Canvas** with **Safe Area** on keeps clear of them, as
   [Build game UI](ui.md#keep-clear-of-a-phones-notch) shows. In Play, hold
   Ctrl and drag for two fingers, the second across the middle of the picture
   from the first, or Ctrl+Shift for one. A press on the cut-out does nothing.
5. In **Edit → Preferences… → General**, turn on **Switch to Game on Play**
   to open the Game view when you start Play from the toolbar or shortcut.
   In **Game**, turn on
   **Maximize on Play** to give it the dock area during Play. Click
   **Stop** to restore the previous editing view and layout. A panel you
   maximized yourself with **Shift+Space** stays maximized through Play and
   Stop.
6. Turn on **Mute Audio** in **Game** (or **Edit → Mute Game Audio**) to
   play without sound. Volumes and what scripts read are unchanged, sounds
   keep playing silently, and the Inspector's sound preview stays audible.
   The setting is kept between sessions.

When an AI app starts a run, Rot keeps the current pane and layout. While
the game is running, open Game and click inside the view to use its controls.

To choose between shots, select a Camera and edit **Priority** in the
Inspector. Game uses the enabled camera with the highest priority. Choose
**Prefer on Tie** to favor a camera when priorities match. Other ties follow
Hierarchy order. **Active Camera** shows the selected shot and why it won.
Priorities are saved with the scene and included in builds.

To change shots during Play, get a Camera with `object:component("Camera")`
and pass it to `host.set_active_camera(camera, { blend = 1 })` for a
one-second blend. Pass `0` for an instant cut. Canopy Crossing uses this
when the player reaches the summit flag. See the [Lua Camera API](../LUA-API.md#camera).

## Test the scene

1. Click **Play** in the toolbar. Use **Pause** to halt the simulation
   and **Step** to advance it one tick while paused.
2. Select an object and switch the **Inspector** to **Play Values** to
   inspect or try changes to its running state. Use **Apply to Scene**
   to keep the available changes in the scene, for one selected object or
   for several at once, or **Scene Values** to
   edit the scene values directly. With **Play Values** shown, the
   Hierarchy also lists the objects the game creates while it runs; see
   [See objects the game creates](scene.md#see-objects-the-game-creates).
   An AI app reads the same list from `behavior_runtime_inspect`
   (`runtime_objects`, with ID, name and parent).
3. Click **Stop** to return to editing. Temporary Play Values are
   discarded.

### Watch the scene run without playing it

Choose **Simulate** beside **Play**, or **Edit → Simulate**, to let physics,
scripts, animation and particles run while you stay in the Scene view. Orbit,
select objects and watch them; **Pause** and **Step** work as in Play.
Choose **Simulate** again, or **Stop**, to end it.

The game runs as in Play, with nobody at the controls:

- Keys, the mouse, touch and gamepads do not reach it, and
  `host.gamepad_connected()` is false. A script that waits for a press waits.
  The Game view still shows the game's camera.
- Sound follows **Mute Audio**, and Save Data goes where Play saves it.
- No network session starts. `host.net.host` and `host.net.join` answer with
  a `net_status` event that says so, and **Players** is 1.
- A script error stops the run as it stops Play. An edit to the scene starts
  the simulation again.

To keep what you see, for example a pile of crates that has come to rest,
select the objects and choose **Apply to Scene** in **Play Values**, or
**Edit → Apply to Scene**. It works in Play too, and is one Undo step. Do it
before **Stop**, which ends the run and its values; what you applied stays.

- An object keeps its place within its parent, as the Inspector shows it. If
  the parent moved too, select both.
- A part of a prefab gets an override of its own. The prefab file does not
  change.
- Other values the game changed on the object, such as a script's
  properties or a light's intensity, are copied with its place.
- An object the game made is not in the scene, and one the game destroyed
  has no place to copy. Both are left out, and the Console says how many.

### Play from the Scene view

To test the far end of a level without walking there, point the Scene view
at the place and choose **Edit → Play From Scene View** (also in the
command palette). Play starts with the player standing where the view is
looking. Which object moves:

- the object the game camera follows;
- otherwise the scene's only enabled Character Controller;
- otherwise nothing moves, and the game camera starts at the Scene view's
  position and direction, in 3D or 2D. With several Character Controllers
  and no follow target, the Console says it cannot tell which one is the
  player and the camera is used.

The player's feet go on the first drawn surface under the centre of the
view, ignoring the player's own meshes; with no surface there, they go at
the view's pivot. In 2D the player takes the pivot's X and Y and keeps its
Z. Rotation stays as saved. A drawn surface without a collider will not
hold the player, and a place inside a wall starts inside the wall.

Only this run starts there. The scene and its file do not change, an edit
during Play restarts at the same place, and **Stop** and plain **Play**
return to the saved start. **Apply to Scene** keeps the saved position of
the moved player or camera. The command is unavailable during Play and while a Play
Check recording is armed.

### Run every Play Check

Each scene can have one saved **Play Check** (**Window → Play Checks…**):
recorded input frames and the values expected at the final tick. To find
out whether a change broke another level, choose **Window → Run All Play
Checks**, or click **Run All** in the Play Checks dialog. The dialog shows
progress as "3 of 12" and a **Cancel Operation** button. When it finishes,
it lists every scene in the project folder: **Passed**, **Failed** with each
failed assertion's expected and actual values, the tick it was checked at
and, for an assertion on an object, the object's world position,
**Script error** with the
file and line, **Out of date** when the scene, the project's input actions,
scripts or assets changed since the check was captured, **Invalid check**, **Timed out**
or **No check**. The Console gets an error row for each failure and one
summary line; double-click a script error to open the script at that line.

An **Out of date** result shows its reason. If Assets is still importing,
wait for it to finish before running the open scene's saved check.

While you tune a scene, you can try the saved check before you capture the
scene again. Save the scene and choose **Run Saved Check**. When the scene is
all that changed, the **Out of date** result has **Run on Current Scene**. It
runs the same input and assertions on the scene as saved now, and the result
says that it ran on the current scene. Edit, save and run again as often as
you need. The saved check does not change and stays **Out of date** in **Run
All**, the terminal and builds until you capture the scene and save the check.
Changed input actions, scripts, assets or project settings, and a check that
loads another scene, still need a new capture.

For an assertion on **Object Enabled** or **Object Local Translation**, choose
the object by name under **Object**. The list has the objects of the scene as
last saved. Objects that share a name also show their parents, and their ID
if that is not enough. An object that is no longer in the scene shows as
**Missing** with its ID until you choose another. So does an object that a
script spawns, as it is not in the saved scene: the check still finds it by its
ID, which you can set in the saved check's JSON file. A check that loads another
scene takes the object's ID as text, since it reads the destination.

To make a replay from Play, open **Edit Check** on a saved scene and
**Capture Saved Scene** if the draft needs its current identity. Choose
**Record Input**, then start Play. Each committed game input tick becomes
one frame. Pause and resume to continue the same recording. **Stop**
brings the recording back to **Edit Check**. Choose **Use Recording** to
replace the draft's input frames, then **Save Check** to publish it for
the editor, terminal and approved apps. **Discard Recording** keeps the
existing frames.

A recording covers one scene and the game actions and Game-owned key
states that Play Checks can replay. The status bar shows the recorded
frame count and reports the limit. A scene change or an interrupted run
can end the recording. Run the saved check to verify the result.

To check a doorway between saved scenes, open **Edit Check** on its
starting scene. Enter the exact filename from **Scenes in Build** in
**Expected destination**. Both scenes use the project's Input Actions.
Use a single Lua scene load. Choose scenes without additive parts for this
check. Click **Capture Saved Scene**, then **Save Check**. The captured
scene list and both rooms’ saved content identify the route.

Replay the input frames that reach the doorway. The result shows the
expected room, the actual final room and the frame that crossed.
Any other assertions read the final scene. A change to either room
or the scene list can make the check **Out of date**. Reopen the saved
check and capture again to keep the same inputs and expectations.

The checks run on the saved files, one scene after another, each in its own
isolated preview. Unsaved changes in the open scene are not tested, and the
dialog says so. A run changes no file in the project: it works on a private
snapshot. Run All and terminal runs use a private copy in the system's
temporary folder, which they remove afterwards.

To run the same checks from a terminal or a CI job, use `--test`. It opens
no window and needs no display or graphics device:

```sh
rot-editor --test ~/Games/Canopy
rot-editor --test ~/Games/Canopy --scene level-1.scene.json
rot-editor --test ~/Games/Canopy --json
```

It prints one line per scene and per play test, and a summary. `--json` prints one object with
each scene's `status` (`passed`, `failed`, `script_error`, `stale`,
`invalid`, `timed_out`, `cancelled` or `no_check`), its failures, the script
file and line of a script error and the check's full report. Its `tests` list
has one entry for each [play test](#write-a-play-test), with the same kinds of
`status`. `--scene` runs only the check and the tests that start in that
scene. Progress and
asset warnings go to standard error. Ctrl+C stops the run.

| Exit code | Meaning |
| --- | --- |
| 0 | No check or play test failed; scenes without a check do not count |
| 1 | A check or play test failed, hit a script error or timed out, or a check is invalid or out of date |
| 2 | Bad arguments; the usage is printed |
| 3 | The project, the named scene or its assets can't be read |
| 130 | Stopped with Ctrl+C |

### Write a play test

A Play Check compares the end of one recording. A **play test** is a Lua
file that plays the game: it presses actions, waits, reads the game and says
what must be true at any moment. It does not go out of date when a scene
changes.

1. Open the scene the test starts in and choose **Assets → Create → Play
   Test**. It writes `Tests/play-test.lua` in the project folder. Rename the
   file as you like; every `.lua` file directly in `Tests` is read.
2. Double-click the new row in the **Console** to open the file, or open it
   in your code editor.
3. Write what happens and what must be true:

```lua
return {
    scene = "level-1.scene.json",

    tests = {
        ["The door opens"] = function(t)
            local door = t:object("Door")
            t:press("move", 1)
            t:wait_until(function() return door.position[2] > 2 end, 3)
            t:release("move")
            t:expect_equal(t:variable("doors_open"), 1)
        end,
    },
}
```

4. Choose **Window → Run All Play Checks**. The tests follow the Play Checks
   in the list, one row each. A failure shows the file and line, the tick and
   both values.

Click the place under a failure, or double-click its Console row, to open the
file at that line in your code editor. A script error in the game names the
game's script and line and opens that. The code editor is the one set under
**Preferences → External Tools**.

Each test starts its scene afresh, and the tests of a file run in name order. A
test follows the game when it loads another of the Default configuration's
**Scenes in Build**, with its Game Variables and kept objects, and when it
presses the **Start Button** of Project Settings. An object read before the
change must be read again. Saves stay in memory, so a test never sees or
changes a player's. The language is the project's default and local time is
UTC, on every computer. When `strings.csv` or `localized-assets.csv` cannot be
read, the tests go on without it, as Play does, and the run warns once.

A test takes at most 36,000 ticks (ten minutes of play) and 60 seconds of real
time. After that it is **Timed out**, and the row names the wait it was in. A
test that is done only after its time does not pass either. A game faster than
real time plays most tests in well under a second.

`Tests` is not part of the game: a build leaves it out. A test plays with
Input Actions only. It cannot click a Canvas, move an object or change a
value. A game that pauses itself with `host.ui.pause(true)` can therefore not
go on, and the next wait fails and says so. The calls are listed in [Play tests](../LUA-API.md#play-tests), and
[`Tests/counter.lua`](../../examples/content/button-counter/Tests/counter.lua)
in the Button Counter sample is a complete file.

## Profile editor frames

Open **Window → Profiler** and click **Record**. In Canopy Crossing, record
from the title scene, start Play, finish a course and continue to the next.
**Stop** returns to Edit with the capture available. Try moving the Scene
camera once, let the editor sit idle, then move it again. Click **Pause** in
the Profiler to freeze the capture, including any GPU samples still pending.
Click or drag on the graph to select a frame. With the graph focused, use
**Left** and **Right** to step, or **End** to follow the newest frame.
**Record** resumes capture in the same 300-frame history.

To discuss a recorded frame with an AI app, select it in the chart and
ask the approved app to read the current Profiler frame. It can read the
same six editor tracks and their units. Record and Pause stay in the
editor. Readings come from the capture and can describe an earlier frame
of the workspace. Use the Development Build profiler for the game's own
frame costs.

- **CPU Work (ms)** measures eframe's CPU-side elapsed time for the editor
  frame, including UI and rendering preparation. It excludes time spent
  in acquire, submit and present calls, and separates the editor frame
  from CPU work on the simulation worker.
- **Renderer Prepare (ms)** measures CPU scene assembly and preparation
  for the Scene or Game viewport. It is part of CPU Work.
- **Present Interval (ms)** is the time between successful Vulkan queue
  present calls on the editor surface. It includes gaps while the editor
  is idle. A new recording interval starts with its first successful
  present, so that frame has no prior interval.
- **GPU Scene (ms)** uses GPU timestamps from the start of the shadow pass
  through the end of the last color pass, or the color passes by themselves.
  With Screen Reflections the span includes them, as they lie between the
  opaque and the transparent draws. UI, post effects, composite and
  presentation are outside it. Some frames
  wait for results, skip timing while three earlier readbacks are still
  busy, or draw without a scene callback. A frame the Frame Debugger
  captures is not timed and shows **Frame Debugger Capture**. A device
  without timestamp queries shows **Unavailable** where a scene callback
  ran.
- **Process Resident (MiB)** is the editor process's RSS on Linux or working
  set on Windows. It is sampled at most every 250 ms during actual editor
  frames. Hover to see the sample age.
- **Tracked Assets (MiB)** is the logical payload of live and retiring
  imported GPU meshes and textures. Built-in and fallback assets, render
  targets, pipeline memory and driver overhead are outside this count.
  It is a renderer inventory separate from the operating system's process
  memory measure.

The Profiler follows frames the editor is already drawing and adds each
frame when eframe reports its CPU time on the next frame. It covers both
Edit and Play and keeps the capture in memory for the open document. Vulkan queuing gives the present cadence, while physical display
timing depends on the compositor and monitor.

### GPU passes

Open **GPU Passes** to see the selected frame's GPU time for each render
pass, in the order the frame ran them: **Particles** (moving those that
Simulate on GPU), **Shadows** (every cascade and the
local shadow atlas together), **Light Clusters**, **Scene Color** (opaque
and transparent draws together), **Screen Reflections** (between those two,
so Scene Color then has two rows), **Selection Mask**, **Velocity**,
**Underwater**, **Light Shafts**, **Temporal AA**, **Ambient Occlusion** (with its blur, and
before Underwater when both run), **Depth of Field**, **Motion Blur**, **Auto
Exposure**, **Lens Flares** and **Bloom**. A pass the frame did not
run is not listed. The names match the Frame Debugger's. Each time runs
from the pass's first GPU timestamp to its last, so the list adds up to
about the frame's GPU span, not to GPU Scene, which stops at the last Scene
Color.

**Composite and UI** is always **Not Measured**: the final composite and
the editor or game UI are drawn in the UI's own pass, which has no
timestamps. Environment and BRDF bakes, render-texture cameras and
per-draw costs are not timed either. On an adapter without timestamp
queries the tab says GPU timing is not supported on this adapter.

### Engine systems

Open **Systems** while Play runs to see where the selected frame's Play
tick spent its CPU time. The tick heading, such as **Tick 1**, holds each
engine system in the order it runs: **Input**, **Timeline**, **Animators**
(with root motion), **Events**, **Scripts** (the `on_update` calls), **Coroutines**,
**Late Update** (the `on_late_update` calls), **AI**,
**Navigation**, **Net Sync**, **Two Bone IK**, **Transforms** (committing
the tick's poses), **Physics**, **Particles** and **Audio**. Expand
**Scripts** for each callback's self time and calls; these rows cover
every Lua callback in the tick, including events and coroutines.
**Other Tick Work** is tick time outside those systems. The bar under the
tree lays the systems out by start time; hover a span for its time.

**Render Prepare** is the renderer's CPU preparation, and **Other CPU
Work** is the rest of the frame's CPU Work. In the editor the Play tick
runs on its own thread, so it is not part of CPU Work. Systems are timed
only while the Profiler records; otherwise the tick checks one flag per
system and runs unchanged.

### Profile a built game

A game's cost in the editor is not its cost once built. In a Development
Build, click **Profiler** beside **Stats** in the toolbar. A Profiler panel
opens over the game with the same chart for the built game's own frames,
over the last 300 frames: **CPU Work (ms)**, **Renderer Prepare (ms)**,
**GPU Scene (ms)**, **Process Resident (MiB)** and **Tracked Assets (MiB)** as
above, plus:

- **Frame Interval (ms)** is the time from the start of one frame to the
  start of the next, read from the clock. It takes the place of Present
  Interval, which only the editor measures.
- **Lua (ms)** is the total time in Lua callbacks during the frame's ticks.
  A frame without a tick shows 0.

Click or drag on the chart to select a frame; **Left**, **Right** and **End**
work as in the editor. Under the chart, expand **GPU Passes** and **Systems**
for the selected frame, as described above. In a built game the ticks run
inside the frame, so **Other CPU Work** leaves them out. Each callback row
is under **Scripts** in **Systems**. Click **Profiler** again, or close the
panel, to stop: the history is cleared and the game records nothing, times
nothing and asks for no extra frames. The panel is not in a normal build.

Click **Save Capture** to write the recorded frames to a JSON file in the
game's logs folder, beside its log; the panel shows the file's path. A run
without a logs folder cannot save. Process Resident is the resident set on
Linux and the working set on Windows.

Click **Save Memory Snapshot** to list what the game is using memory for
and write it beside the captures, as `memory-<time>.json`. Open it in the
editor's **Memory** tab, described below.

### Watch a running build from the editor

While a Development Build's Profiler is on, the editor's Profiler can
attach to it and show its frames as they arrive:

1. Start the Development Build and click **Profiler** in its toolbar.
2. In the editor's Profiler, click **Attach to Running Game**. The menu
   lists each running Development Build with its Profiler on, newest
   first, by game name and process. Click **Refresh** to list them again.
3. Click the game. Its frames replace the editor's in the pane, read-only,
   with the built game's tracks, **GPU Passes** and **Systems**, and its
   name and graphics adapter above the chart.

**Detach** stops receiving and keeps the frames received. When the game
exits, or its Profiler is turned off, the pane keeps its frames and says
**The game ended**. **Save Capture** writes the frames received to the
game's logs folder as an ordinary capture, which **Open Capture…** reads.
**Close Capture** returns to the editor's own frames.

The game offers the link only while its Profiler is on, and only in a run
with a logs folder; a normal build never offers one. It is local: a Unix
socket on Linux and a named pipe on Windows, which only the same user can
open, with a small file in `profiler/` in the game's logs folder that names
the game, its process and the endpoint. The file is removed when the
Profiler is turned off or the game exits, and the editor removes one left
by a game that stopped without removing it. A frame is sent once its GPU
time is read back. If the editor falls behind by more than 300 frames, the
game drops the oldest rather than wait, and the pane shows how many were
dropped. A game on another machine cannot be attached.

A Development Build also takes typed commands from the pane: under the
status, type a command a script added with `host.commands.add` and press
Enter. The line runs at the start of the game's next tick, and what that
tick logged appears below the line. `help` lists the game's commands. An
older build without commands shows no command line. The link carries only
the line's text, and the game splits it into words for the script; nothing
is run as Lua. A normal build has no link, so it takes no commands, unless
it is started with `--development`: then it has the Profiler, its link and
typed commands, as a Development Build has. A line that reaches a normal
build some other way, such as in a replayed input file, is refused with a
warning and runs nothing. A packaged Play Check whose recording has typed
commands fails in such a build with a message that it needs a Development
Build.

### Debug the scripts of a running build

The editor's Script Debugger can stop a running Development Build at a
breakpoint, for a fault that shows only in the built game:

1. In Rot Yard's Lift scene, open **Window → Script Debugger** and add a
   breakpoint at line 16 of `Assets/Sliding Gate Motion.lua`.
2. Make a Development Build and start it. Click **Profiler** in its toolbar,
   as the link is open only while the Profiler is on.
3. In the Script Debugger, click **Attach to Running Game** and choose the
   game. It stops at line 16, and the pane opens with its **Call Stack**,
   **Watches** and **Locals**, where `held` is the state of the button.
4. Use **Step**, **Step Into**, **Step Out** and **Continue** as in Play.
   After a step past the end of a callback the pane says **Paused**: the
   game waits between two ticks until **Continue**. At a stop in a Visual
   Script the pane names the action; the Visual Script window does not open.
5. Click **Detach** (**Shift+F5**). The game goes on without the debugger.
   It also goes on when the editor closes.

While a script is stopped, the game's window is frozen. It does not draw and
cannot be closed, and the system may say that it is not responding: use
**Detach** or **Continue** first. Sound that is playing goes on. A network
game loses its connection after 5 seconds.

Breakpoints stay through Reset and scene loads, and can be added and removed
while attached. **Changed since this build** beside a breakpoint means that
the file is not the one the game was built with, so it never stops there:
build again. `on_start` never stops.

One editor at a time can debug a game. Attach is off during Play, and
starting Play detaches. A normal build never offers its scripts to the
debugger, even when it is started with `--development`. Like the Profiler's
link, this works only on the same computer and for the same user.

### See what is using memory

Open the Profiler's **Memory** tab and click **Take Snapshot**. The table
lists, largest first:

- **Texture** and **Mesh**: each imported texture and mesh on the GPU,
  named as in Assets, with **Retiring textures** and **Retiring meshes**
  while a replaced set waits for the GPU. These rows add up to the
  chart's **Tracked Assets**, shown beside the totals.
- **Built-in**: the engine's own meshes and fallback textures.
- **Render Target**: each view's color and depth targets and shadow maps,
  and the reflection probes.
- **Sound**: each decoded sound. Streamed sounds hold no decoded samples
  and are not listed.
- **Animation Clip** and **Lua Heap**: the clips Play decoded and the Lua
  heap, while Play runs.
- **Other**: Process Resident less the Lua heap, sounds and clips. GPU
  rows are not subtracted, because GPU memory may sit outside the process.
  It is shown only where Process Resident is known.

Type in **Filter Rows** to narrow the table by name, asset ID or kind.
Click an asset's row to select it in Assets. Take another snapshot later,
click **Compare** and choose the earlier one in **Against** to see each
row's change, largest growth first, with **New** and **Gone** rows. The
editor keeps the last eight snapshots until it closes. Click **Open
Snapshot…** to add one a Development Build saved. A snapshot is read only
when you ask; it costs nothing otherwise. Driver and pipeline memory are
not listed. An approved AI app can read the latest snapshot's totals, and
its largest rows when it asks for them.

### Open a saved capture

In the editor's Profiler, click **Open Capture…** and pick a capture a
Development Build saved. The capture replaces the editor's frames in the
pane, read-only, with the built game's tracks, **GPU Passes** and
**Systems**. Its file, game and graphics adapter are shown above the
chart. Click **Close Capture** to return to the editor's own frames, which
keep recording underneath. To watch a running Development Build instead,
see [Watch a running build from the editor](#watch-a-running-build-from-the-editor).
The editor cannot compare two ranges of frames.

### Find a slow Lua callback

Choose **Record** before starting Play, reproduce the slowdown, then pause
the Profiler capture. Open **Scripts** and scrub to a frame showing the
slowdown. The panel labels the Play tick drawn in the selected editor
frame. When several Play ticks pass between captured editor frames, the
panel shows the gap. A replayed frame can show the same report more than
once. The reports describe individual operations.

**Self Time (ms)** is elapsed time inside each callback, with time in
profiled nested callbacks removed. Calls counts executions, including
failed calls and each scheduled coroutine resume. The list starts with
the most expensive callback. Sort by **Script**, **Callback**, **Self Time
(ms)** or **Calls**. Pick a row to see its most expensive owners. Choose
**Open Source** to open the captured source revision, or **Select Object**
to reveal an object from the open scene in the Hierarchy. The source
action checks its revision before opening it. An unavailable or changed
source can require a new capture.

An **Aborted Tick** shows the attempted tick alongside the last accepted
one. Its timings describe the attempted work, while the scene continues
to show the last successful state. UI dispatch and application commands
can run without advancing the Play tick. Callback timing includes the
dispatch overhead, host calls and any time spent stopped in the debugger.
A raw Lua coroutine called inside a callback contributes to that callback.
The Profiler caps detailed callback and owner rows, and accounts for their
remaining time and calls in **Other Callbacks** and **Other Objects**.

### Name a stretch of script time

When a callback is slow, wrap the part you suspect in a marker:

```lua
host.profile.scope("Outline box contents", function()
    for _, found in ipairs(inside) do
        -- ...
    end
end)
```

Each marker shows in **Scripts** as an indented row under the callback that
ran it, with its whole time inside, the number of calls and the longest
single call. A marker inside another shows under it. Hover a row for the
figures. The callback's **Self Time (ms)** is unchanged: a marker only
names part of it. A Development Build's capture keeps the marker rows of
each frame, and **Attach to Running Game** shows them as they arrive.

Markers measure and never change the game: a Play Check, a replay and a
networked game reach the same state with and without them. With the
Profiler closed, `scope` checks one flag and calls the function: 10,000
calls in one tick took 5.3 ms against 1.4 ms for the same loop calling the
function directly, about 0.4 µs a call. With the Profiler open they took
42.9 ms, about 4 µs a call. Those are figures from a debug build of the
engine at a load average of 8; a built game is faster. A built game
without its Profiler on pays the same flag check.

### Type a command into the game

A script can add commands for the scene's life with `host.commands.add`.
During Play, the editor's **Console** shows a command line under its
messages. Type a command and press Enter: it runs at the start of the next
tick, and the script's replies show in the Console. **Up** and **Down**
recall earlier lines. `help` lists every command and its help text. The
command line takes typing only while it has focus, so the game and the
editor's shortcuts do not see the keys. A Development Build takes the same
commands from the editor's Profiler; see
[Watch a running build from the editor](#watch-a-running-build-from-the-editor).

A command is input for its tick: a recorded Play session keeps each line at
its tick, and a Play Check made from it runs the command again at the same
tick. An unknown command, or a command for a script that is not active,
shows a warning. In a networked game a command runs only in the game where
it was typed; the others see what Net Sync sends of its result.

## Inspect render events

Open **Window → Frame Debugger** and choose **Capture Frame** while the
**Scene** or **Game** view is visible. The debugger starts at **Final
Composite**. Click an event or use **Previous Event** and **Next Event**.
With the event list focused, use the arrow keys to step and **Home** or
**End** to jump to the first or last event. In Canopy Crossing, try
capturing the Game view with a runner and particles visible.

A draw shows its mesh or billboard, per-draw indices or vertices and
instance count. Hover a group of materials to see the captured identities.
Events show the attachment after work up to that point in the pass. Sun
and local shadow events show grayscale depth. Raw scene color, selection
mask and post-process images show their respective attachments. A compute
dispatch can have workgroup counts and no image. The final composite shows
the native-resolution engine viewport with its color conversion, post
effects and selection outline. The editor controls and game UI are
separate overlays.

A capture keeps one immutable frame. Use **Recapture** after changing the
view or **Release** when finished. Changing the authored scene or accepted
assets, starting or leaving Play, changing the active Play scene, or
closing the debugger releases the capture. Large frames can exceed the
capture budget. Shrink the viewport to try again. The event list and
attachment previews are bounded, and a row can have no preview when its
pass reaches the image budget.

The debugger's Vulkan regression compares the final RGB with an
independently read viewport, with a tolerance of one 8-bit value per
channel. Smaller attachment previews preserve the aspect ratio and sample
the attachment without later passes applied.

## Add keyboard and mouse controls

Actions, bindings, control sets, Hold and Tap, rebinding and gamepads are
set up once for the project in **Edit → Input Actions…**; every scene uses
them, and Play and Build give each scene the project's map. The [Set up input](input.md) page
covers them, and the [Lua input API](../LUA-API.md#input-objects-and-audio)
lists the functions that read them.

Mouse axes sum movement between fixed ticks. **Play Checks** can save and
replay those fractional values in their input frames. A check can replay up
to 3,600 fixed ticks (one minute at 60 Hz) in an isolated scene with the
project's collision layers and matrix. Capture the scene identity again
before saving the check after changing those settings. Add an **Object
Enabled** assertion to check an object's final enabled flag, including
changes made by Lua.

In Play, click the **Game** image or use **Window → Focus Game Controls**.
A script can grab and hide the cursor while Game has input. Press **Esc**
to release it. In a built game, choose **Control runtime** to take control.
See the [Lua input API](../LUA-API.md#input-objects-and-audio) for cursor and
pointer functions.

## Save progress and settings

Use `host.save.set("best_time", seconds)` when a run finishes and
`host.save.get("best_time")` when you open the results screen. Store a
whole profile as a table or use a named slot for each player. Runtime
binding overrides and mixer gains save automatically.

Play in the editor uses `.rot-cache/play-saves/` inside the project. Extra
players in multiplayer Play keep their saves in memory. They never open
the exported game's saves. Stop Play and use **Edit → Clear Play Save Data…**
to test a fresh start in the editor. A built game
stores saves and settings in the player's application data folder. See
the [Lua save API](../LUA-API.md#save-data).

### Keep saves across updates

Open **Edit → Project Settings… → Project** to check the **Game ID**.
New projects and bundled examples already have one. The editor, a build
requested by an app and a command-line build all require a saved Game ID.

- **Updating the same game.** Keep `.rot-project.json` with the project,
  including in version control and backups. Moving the source, changing the
  display name or moving the exported folder keeps the same player data.
- **Updating a game built before Game IDs.** Choose **Set Game ID…** and
  enter the exact project folder name used for the previous build. For
  example, if you moved `Forest/Demo` to `Games/Island`, enter `Demo`.
  Choose **Keep Previous Saves**. Games using that name share player data.
- **Making a different game.** A copy of a project or sample keeps the
  original ID. Before distributing the new game, choose **Change Game ID…**
  (or **Set Game ID…**) and **Create Separate Game ID**. New builds start
  with their own progress and settings. Previous saves stay on disk.
  Restore the original project settings from your backup to build another
  update of the original game.

Build never assigns an ID for you. These choices also determine which
copies find each other in [local network searches](networking.md).

Saves are written on a thread of their own, so a large save does not hold
up the game. Quitting, stopping Play and loading another scene wait until
everything is written. If the disk does not answer, the Console says so
after 5 seconds and the game or editor stops waiting after 30.

### Update saves from an older release

When an update to your game stores progress differently, raise **Save
Version** in **Edit → Project Settings… → Player** and register a function
with `host.save.on_upgrade`. The game calls it with a slot's name and the
version that wrote it, once, the first time an older slot is read, and
writes the slot again at the new version. Saves made before you set a
Save Version count as version 1. If the function fails, the player's file
stays as it was and the Console says so. See
[Upgrading old saves](../LUA-API.md#upgrading-old-saves) for an example.

To try it, play and save at version 1, press **Stop**, raise **Save
Version**, add the function and press **Play**.

### Notice a save changed by hand

**Notice Edited Saves** in **Edit → Project Settings… → Player** adds a
check value to each save. A save whose data no longer matches still loads,
`host.save.edited(slot)` returns true and scripts that define
`on_save_edited(slot, host)` are called, so the game can, for example, keep
that profile off its high score table. **Save Key** is optional text mixed
into the check.

This notices casual edits, such as a number changed in a text editor. It
is not security: the key ships inside the game, and a player who wants to
can make a file that passes. Do not rely on it for anything that matters
to other players. Turning it on, or raising Save Version above 1, writes
saves in a newer file format that builds made before these settings do not
read. See [Noticing edited saves](../LUA-API.md#noticing-edited-saves).

### Save the objects in a level

`host.save.objects("level", "crate")` saves every object with the
`crate` tag under the key `level`; pass a list of objects instead of a
tag to choose them one by one. `host.save.restore("level")` puts them
back. For each object a save holds where it is (its local position,
rotation and scale), whether it is on, a Dynamic Rigid Body's velocity
and spin, and the table each of its scripts returns from `on_save()`;
that script gets the table back in `on_load`. An object that was
destroyed when it was saved is destroyed again on restore. An object the
game spawned from a prefab is saved by its prefab and pose, so a restore
spawns it again if it has gone, and a tag save removes spawns with the
tag made since the save.

A save does not hold Tilemap cells, Animator or Timeline state, sounds
or particles in flight, or objects in another loaded scene. An object
removed from the level in the editor since the save is skipped with a
warning in the Console; an object added since is left as it is.
`examples/content/save-objects` knocks over a stack of crates and keeps
it across a restart.

## Run a saved check in a Development Build

Save a single-scene Play Check on the startup scene, then select
**Development Build** in **Build**. The command-line equivalent is
`rot-editor --build PROJECT --out DESTINATION --development`.

Move the build folder if needed. From the new location, run
`./application --play-check` on Linux or `.\application.exe --play-check`
on Windows. The player prints one JSON result with the completed tick
and assertion values. A pass exits with code 0. A failure, missing case
or changed package exits with code 2. The check uses the cooked startup
scene and its assets with an isolated game session.

Build reports when it leaves out a stale or unsupported saved check.
Refresh the saved case in **Play Checks** and build again if the saved
scene or resources changed. This route supports single-scene checks in
Development Builds. Room-load checks still run through Play Checks in
the editor.

## Package the game on Linux or Windows

If you copied an example or opened an older project, [check its Game ID](#keep-saves-across-updates)
before building.

1. Save each scene. Open **Edit → Project Settings… → Build** and add
   scenes to **Scenes in Build**. Put the opening scene first to set the
   **Startup Scene**. To set it without a scene list, open the saved scene
   and choose **Use Current Saved Scene** under
   **Edit → Project Settings… → Project**. Without a scene list, a build
   holds only the opening scene and its **Start Transition** target. The
   finished build names the scenes it left out. A scene loaded with
   `host.load_additive` ships inside the scene that loads it and is omitted
   from that list.

   On the **Build** page, set the **Display Name**, **Product Version**,
   **Icon**, initial window size and mode, **Pixel Size** and **Quality**.
   These settings are also available under **Player** and share **Edit → Undo**.

   New projects start with the project name as the **Display Name** (up to
   128 UTF-8 bytes). Renaming the folder or changing the startup scene keeps
   that name. Edit it here to change the exported game and window title.
   Clear it to use the startup scene ID again. As in older projects without
   a display name, the window then shows `Rot Engine | main` for a scene
   named `main`. Changing the display name leaves the Game ID and saves intact.
2. Choose **File → Build…**. If the open scene has unsaved changes, choose
   **Save and Continue** or **Cancel**. **Build and Run** uses the same prompt.
3. In **Build Application**, check **Startup Scene** before building.
   A named configuration starts with its first listed scene. With
   **Default**, the editor uses the open scene if the project has no
   startup scene set.

   Choose **Folder** if the **Output Format** control is shown. The
   **Build Folder** starts as a new folder beside the project, named after
   it with `-build`. Rot creates the folder when you build. Choose a new
   path you can write to outside the project's `Assets` folder. Rot refuses
   paths inside it because the editor would import the build as assets.
   Tick **Development Build** to look into a problem that only shows in the
   built game (see below).
4. Click **Build**. The status bar shows the current step, elapsed time
   and **Cancel Build**. You can keep editing while Rot builds.
   When the build finishes, choose **Build Details** in the status bar.
   The report includes the destination, file count, total size and five
   largest files. A line for each asset that came in only for its
   [address](assets.md#give-an-asset-an-address) gives its size.
   A **Development Build** is marked in the report.
   Warnings name omitted scenes and missing prefabs inside placed prefabs.
   The game still uses the prefab’s saved objects.
   A project's own scripts can
   [check a build and add files to it](editor-scripts.md#check-a-build-and-add-files).
   Use **Page Down** and **Page Up** to read a long report.
   Choose **Open Build Folder** or **Show Archive** to find the output.
   **Escape** or **Close** returns to the editor. Reopen the report from
   the status bar until you choose **Dismiss Build Result** (×) or start
   another build. The Console keeps the result and path.
   If building or starting the game fails in the background, choose
   **Error Details** in the status bar to see what went wrong.
   Keep the whole game folder together. Run `application.exe` on Windows
   or `application` on Linux.
5. To package and immediately launch it, use **File → Build and Run** and
   a new output folder. It has no default shortcut; assign one under
   **Help → Keyboard Shortcuts…**. Windows builds use the Windows editor
   and the matching `rot-player.exe` beside it.

Leave the destination alone until the build finishes. If something else
creates that folder first, choose a different name and build again. On
Windows, Build and Run also checks the game files before launch. If Rot
reports a change or a folder left behind, inspect that location before
removing anything. You can move the complete folder after a successful
build, even with the editor open.

**Several builds of one project**

A project can keep up to 16 named configurations, such as a Demo with two
scenes and the Full game. They are at the top of **Edit → Project Settings…
→ Build**. **Default** is the project's own settings and is always there.

1. Click **Add Configuration**. It starts with Default's **Scenes in
   Build** and is chosen at once. **Duplicate** copies the chosen one
   without its output folder.
2. **Rename** it, then change its **Scenes in Build**, **Output Format**,
   **Development Build** and **Output Folder**. The first scene in the list
   is the one the build opens. Player settings stay shared by all.
3. Click a configuration to choose it. **File → Build…** starts from the
   chosen one and shows its name. Play in the editor follows its scenes
   too. Saved Play Checks and `rot-editor --test` always use Default.

Adding, duplicating, renaming, deleting, choosing and each option are one
**Edit → Undo** step each. Deleting a configuration keeps its scene files
and its builds. Deleting the chosen one goes back to **Default**.

A scene file that is gone is marked in the list, and a build that needs it
stops and names it. Remove it from the list or put the file back.

The **Output Folder** is saved relative to the project when they share a
folder, such as `../Releases/demo`, so it works on another computer. A
folder on another drive is saved whole and works only on that system.
It can't be the project folder, or inside `Assets`, `Editor` or a hidden
folder of the project. Build never replaces what is there: when the
folder exists, move it away or choose another. The page says when two
configurations use the same folder.

The configurations are saved in `.rot-project.json` under
`configurations`. A project that never adds one keeps the file it had. An
editor older than this feature refuses a project file that has it, and
says the field is unknown; update that editor, or delete the added
configurations and Default's **Output Folder**.

**Credits for a game you share**

Keep `LICENSE-MIT`, `LICENSE-APACHE` and `THIRD_PARTY_NOTICES.txt` at
the top of the game folder. Build includes the same texts in a Linux
archive. They describe Rot and its player dependencies. Add the credits
and license texts for your own game, including any artwork, music,
fonts, scripts or libraries you added. Rot cannot determine those terms
from an imported file.

The icon is a project-relative PNG under `Assets/`, up to 512 × 512
pixels. Build copies it into the game folder. Windows and X11 use it for
the native window. On Wayland, the desktop shell chooses the window icon
from its application launcher. The game's display name and product version
can change without affecting its save folder.

Build remembers the **Output Format** and **Development Build** for the
project in `.rot-project.json` when you click **Build**; **Cancel** keeps
the previous choice. The destination is not remembered.

The exported game opens with its authored view across the window.

A **Development Build** opens with the development toolbar instead: **Run**
or **Pause** (Space), **Step**, **Reset**, the tick count, **Stats** for
frame time, FPS, draw calls and triangles over the game view (on at start),
**Profiler** for a frame chart of the built game (off at start; see
[Profile a built game](#profile-a-built-game)), input diagnostics, and
" (Development)" after the window title. Start it
from a terminal to read its script messages: `host.log` lines go to
standard output and `host.warn` lines to standard error. The files are the same as
a normal build's except `app.json`, so you can switch an existing normal
build into development mode with `./application --development` on Linux
or `application.exe --development` on Windows. A player from an older Rot
release refuses a development build's `app.json` with "unknown field
`development`"; build it again with the current editor. **F11** toggles
borderless fullscreen in either mode. If
Escape releases gameplay controls, click the game to resume input.
Your game's authored Escape menu can also manage focus and cursor capture.
**Quality** is the level a game starts at. Low, Medium and High each set
six values, shown under **Low Quality**, **Medium Quality** and **High
Quality** on the **Player** page:

| Level | **Anti-Aliasing** | **Render Scale** | **Shadow Resolution** | **LOD Bias** | **Light Shafts** | **Screen Reflections** |
| --- | --- | --- | --- | --- | --- | --- |
| Low | Off | 0.7 | 512 | 0.5 | Low | Low |
| Medium | MSAA 2× | 0.85 | 1024 | 0.75 | Medium | Medium |
| High | MSAA 4× | 1.0 | 2048 | 1.0 | High | High |

Anti-aliasing is the most samples a scene may use; a scene's own
**Anti-Aliasing** setting can ask for fewer. **Shadow Resolution** is the
largest Sun shadow map. Below 1, **LOD Bias** changes meshes with LOD levels
to simpler ones sooner, and draws far terrain with fewer triangles; above 1
it keeps detail further away. **Light Shafts** is the most a scene's
[**Shaft Quality**](look.md#light-shafts-in-fog) may be, and **Off** draws
none; it never turns them on or raises them. **Screen Reflections** does the
same for a scene's [**Mirror Quality**](look.md#screen-reflections). Each value
can be edited; a changed value is saved in the project and the rest keep
the defaults. Default leaves anti-aliasing, shadows and LODs to the scene
and its lights and uses the **Render Scale** under **Quality**, which can
be edited only while **Quality** is Default.

**Render Scale** draws the 3D scene and its post-processing at a fraction
of the window, from 0.5 to 1, and scales the image up. Game UI, the HUD
and **Stats** stay at full resolution, and clicks land where they did. At
0.5 the scene shades a quarter of the pixels. The Game view, a built game,
split-screen views and render textures use it; the Scene view does not.

A game can offer a graphics menu: `host.quality.set("Low")` and
`host.quality.set_render_scale(0.75)` change the level or the scale while
it runs, and the player's choice is saved like rebinding (see
[Graphics quality](../LUA-API.md#graphics-quality) and the
[graphics settings sample](../../examples/content/graphics-settings/README.md)).
A scene with the legacy display profile keeps the anti-aliasing it started
with until the game restarts.

### Draw pixel art at a fixed size

**Pixel Size**, beside the window size on the **Player** page, draws the
game at exactly that many pixels, from 16 × 16 to 3840 × 2160, and shows
the picture at the largest whole-number multiple that fits the window,
centred, with black bars around it. A 320 × 180 game fills a 1280 × 720
window at four times its size and a 1920 × 1080 window at six times; in a
1000 × 700 window it shows at three times, 960 × 540, with bars of 20 and
80 pixels. Each game pixel is a block of equal screen pixels with no
blending, also on a display scaled to 125% or 150%, because the multiple
counts the display's own pixels. Typing one edge sets the other at 16:9;
clearing either edge turns it off. Leave it empty to draw at the window's
size as before.

A window smaller than the Pixel Size shows the whole picture scaled down
to fit, blended, so nothing the game draws or a button is cut off.

Game UI is laid out on the picture and drawn at the screen's resolution,
so its text stays sharp, and clicks land on what is under the pointer.
Clicks on the bars reach nothing. Scripts read the Pixel Size as the
screen size, and `host.input` pointer positions are in its pixels.

With a Pixel Size the scene always draws at full scale: **Render Scale**
and each level's Render Scale are not used, and the page says so when the
level the game starts at has one below 1. MSAA and FXAA work on the game's pixels, so an edge is at
most one blended game pixel; TAA can soften moving pixel art and is best
left off. Bloom, ambient occlusion and grading are read per game pixel.

For a 2D camera that moves in whole pixels, turn on **Snap to Pixels** on
its Camera (see [Follow the player with the camera](2d.md#follow-the-player-with-the-camera)).

### Offer resolution, window mode and vertical sync

A built game's options menu can change its window. `host.window.get()`
returns the window now: its mode, width and height in pixels, the
display's size and whether vertical sync is on. `host.window.resolutions()`
lists the sizes worth offering: common sizes from 800 × 600 to 5120 × 2880
that fit the display, plus the display's own size, smallest first.
`host.window.set({ mode = "Windowed", width = 960, height = 540, vsync =
false })` changes any of them between frames; give only the fields to
change. The modes are Windowed and Borderless. Exclusive fullscreen is not
offered, because the desktop on Linux (Wayland) ignores it.

The player's choice is saved with their other settings and the next
launch opens with it. A saved size larger than the display falls back to
the project's **Initial Window Size**, made to fit. If the desktop does
not switch modes, the mode it kept is saved instead. `host.window.reset()`
returns to the project's **Window Mode** and **Initial Window Size** with
vertical sync on and forgets the choice. **F11** still switches between
Windowed and Borderless, and the mode it switches to is saved too.

With vertical sync on, frames wait for the display. Off, the game draws
as fast as it can, but some desktops always wait and then off changes
nothing. In editor Play the calls succeed and change nothing: the Game
view shows the last request on its toolbar, and `host.window.get()` reads
a fixed 1280 × 720 window on a 1920 × 1080 display, as in Play Checks.
See [Window and resolution](../LUA-API.md#window-and-resolution) and the
[graphics settings sample](../../examples/content/graphics-settings/README.md).

Build cooks the scenes and meshes into the output folder. Later builds can
reuse matching results from the project's `.rot-cache/cook/` folder. You can
delete that folder to free space and Build will recreate it as needed.

For a source-built Windows x64 editor and player, use a native MSVC Rust
toolchain. This recipe links the C runtime into the Windows executables.

```powershell
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked --target x86_64-pc-windows-msvc -p rot-editor -p rot-player
```

Run `rot-editor.exe` from `target/x86_64-pc-windows-msvc/release` with the
matching player beside it. The game machine needs a graphics driver with
Vulkan support.

### Build from the command line

To build from a script, a terminal over SSH or a CI job, run the editor
with `--build`. It opens no window and needs no display or graphics device:

```sh
rot-editor --build ~/Games/Canopy --out ~/Releases/canopy-1.2
rot-editor --build ~/Games/Canopy --out ~/Releases/canopy-1.2 --format archive
rot-editor --build ~/Games/Canopy --out ~/Releases/canopy-1.2 --json
rot-editor --build ~/Games/Canopy --out ~/Releases/canopy-dev --development
rot-editor --build ~/Games/Canopy --config Demo
```

Save your changes in the editor before building. Without `--config`, the
command uses the project's saved **Scenes in Build**, **Startup Scene**
and **Player** settings. If no startup scene is set, it builds
`scene.json`, or the project's only scene when that has another name. With
several scenes and no `scene.json` the command stops, names them and writes
nothing: add the ones to ship under **Scenes in Build**. To match the opening
scene in **File → Build…**, set a **Startup Scene** for **Default** or pass
`--config` with the name selected in the editor.

Without **Scenes in Build**, **Build** and this command also start the scene
once before they publish it, with each
[Game Variable](../LUA-API.md#game-variables) at its default. An error in `on_start`
stops the build and leaves no destination.

- `--config NAME` builds a saved configuration: its scenes, format,
  **Development Build** and **Output Folder**. `--out`, `--format` and
  `--development` win over what it saved. `--out` is needed when it has no
  folder. A wrong name lists the ones the project has. Without `--config`
  the command builds the project's own settings, whichever configuration
  is chosen in the editor, and needs `--out`. With it, the report and
  `--json` also name the `configuration`.
- `--format` is `folder` (the default) or `archive`, a `.tar.gz` on Linux.
  An archive path gets `.tar.gz` added when it lacks it.
- `--development` makes a Development Build. Without it the command builds
  a normal game, whatever the Build dialog remembers for the project,
  unless `--config` names a configuration that has it on.
- `--scripts` is needed when the project has
  [import or build scripts](editor-scripts.md#check-a-build-and-add-files).
  `run` runs them for this build and `skip` builds without them. In a project
  with none it does nothing. What they print goes to standard error.
- The destination must be new and outside the project's `Assets` folder.
- When the build ends, it prints the destination, the format, the number of
  scenes and files, their total size, the five largest files and the time
  taken; a development build says `(development)` after the format. `--json` prints the same as one JSON object and nothing else on
  standard output. Progress and warnings go to standard error. When the
  project has scene files the build leaves out, a warning names them; a
  missing prefab inside a placed prefab gets a warning naming both and the
  scene. `--json` lists each under `warnings`.
- Ctrl+C stops the build. Like **Cancel Build**, it leaves no destination.
- The player is the `rot-player` beside `rot-editor`, as for **Build**.

| Exit code | Meaning |
| --- | --- |
| 0 | Built |
| 1 | The build failed for another reason; the message says why |
| 2 | Bad arguments, or `--scripts` is needed; the message says which |
| 3 | The project or one of its scenes can't be read; the message names the file |
| 4 | The destination exists, is inside `Assets` or can't be written |
| 5 | The player is missing beside the editor |
| 130 | Stopped with Ctrl+C |

A script can load a listed scene by its name or filename with
`host.load_scene("level-2.scene.json")`. Use `host.reload_scene()` to
restart the current scene. Keep session values such as the score in
`host.globals`. Stopping Play returns to the original editing scene.

To carry an object itself into the next scene, add **Keep Across Scenes**
to it, or call `host.keep(object)` from a script. The object and its
children arrive in the next scene as they were at the change: their
component values, a Rigid Body's velocity and the root's position in the
world. Their scripts start again, with `on_start`, and
`host.arrived_kept` is `true` in them. Rot starts each scene's scripts
fresh rather than moving the running script into the new scene. A kept
script returns the values it needs from `on_carry()` and reads them as
`host.carried` in the next scene; values every script shares go in Game
Variables or `host.globals`.

A kept Audio Source keeps playing through the change, as music on
Unity's `DontDestroyOnLoad` object does. Its sound goes on from where it
was, with its volume, pitch, chosen clip and any fade in progress, and
**Play On Start** does not start it again in the next scene. It follows
its object there: its position, its bus and the new scene's listener and
Audio Reverb Zones. Every other sound stops at the change. A loading
screen with `host.load_scene_async` keeps it playing while the next scene
loads. If the next scene has no sound for its clip, it stops and the
Console names the object. Stop, a failed load and a new Play silence
everything. The **Kept Music** sample plays a kept tone through **Next
Scene** and back.

The next scene doesn't create its own object with the same ID as a kept
object, so going back to the first scene leaves one copy. The load is
refused, with a Console warning naming both objects, when a kept object
refers to one left behind or shares an ID with a different object in the
next scene; the current scene goes on. The **Button Counter** sample's
Marker rises with each press, arrives in the Tally scene at that height
and carries its count of rises with `on_carry`. [Lua API](../LUA-API.md#keeping-objects-across-a-scene-change)
lists the rules.

To hide a long load behind a loading screen, call
`host.load_scene_async("level-2")` instead. The current scene keeps running,
drawing and taking Canvas clicks while the next one is prepared. Show
`host.scene_load_progress()`, from 0 to 1, on a Canvas Image with
`set_fill` or on a Text. Pass `{activate = false}` to wait on the ready
scene until a script calls `host.activate_scene()`, for example from a
Continue button. Kept objects and `host.globals` are taken as they are at
the switch.

Progress counts six stages (the scene file, meshes, textures, sounds,
animation clips and preparing the scene), not bytes. In editor Play, Play
Checks and headless runs the scene is ready six ticks after the call, so
the switch tick is the same on every run. A built game prepares it on
another thread and reports each stage as it finishes, so there the switch
tick depends on the machine. A game paused with `host.ui.pause` holds the
load until it resumes. The **Loading Screen** sample fills a bar and waits
for Continue. [Lua API](../LUA-API.md#loading-screens)

You can move the whole build folder to another machine with the same OS
and a Vulkan-capable graphics driver. The built game runs independently
of the editor. Builds contain binary scene and mesh files. The project keeps
its editable scenes and assets, and uses `.rot-cache/cook/` to reuse unchanged
build data. Rot rebuilds missing or damaged entries when you build again.
Eligible textures use GPU-compressed blocks in the build. The player chooses
direct upload or compatible expansion for the current graphics device.

The Windows CI replay checks the moved folder and its saves without a display.
The hosted Windows window check uses software Vulkan. The runner has no
physical controller or audio endpoint. Gamepad routing tests inject input
events. Device input and stereo output require a separate Windows check.
When audio output is unavailable, gameplay continues silently. The player
reports the backend error on stderr.

## Find the log of a built game

A built game keeps a log file of its run beside its saves, so a player can
send it to you when something goes wrong:

| System | Log file |
| --- | --- |
| Linux | `~/.local/share/<game>/logs/player.log`, or under `$XDG_DATA_HOME` when it is set |
| Windows | `%APPDATA%\<game>\logs\player.log` |

After you build, choose **Build Details** in the status bar to see the
exact log path. The game prints it once at startup. Scripts can read it
with `host.log_path()`. Rot derives `<game>` from the [Game ID](#keep-saves-across-updates).
New game folders start with `.rot-game-` and can be hidden in a file manager.
An update that uses **Keep Previous Saves** keeps its old folder.

The log starts with the game's name, its **Product Version**, when it was
built, the engine version, the system, whether debug drawing is on and the
graphics adapter. Then come the `host.log` and `host.warn` lines with the
script and line that wrote them, save and language problems, script errors
with their script and line, and, if the game stops unexpectedly, the
message it stopped with. Each line starts with the seconds since start and
`INFO`, `WARN` or `ERROR`:

```text
0.000s INFO Game: Debug Draw
0.412s WARN [Script][player] Health is low (Assets/Player.lua:18)
```

The file stays under 1 MiB: when a long run reaches that, the start-up
lines stay, one line says how many lines were left out, and the most recent
lines follow. Each start moves the previous run's log to `player.old.log`;
older runs are not kept. Warnings and errors reach the file at once, other
lines within about a second. If the folder can't be written, the game says
so once in the terminal and runs on without a log. Everything also goes to
the terminal as before. The log holds no user name or settings, and the
game never sends it anywhere.

Play in the editor writes no log file; its messages are in **Console**, and
`host.log_path()` returns `nil` there. `--headless` and `--play-check` runs
write none either.

Next, [connect an AI app](ai.md) if you want to edit the same project
alongside it.
