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
previous value. Use **File → Save** to keep the assignment through rename,
asset moves, and reopening the scene.

Use `props.target` as an Object handle or pass `props.projectile` to
`host.spawn(props.projectile, transform)` from a callback. Build carries the
prefab and its required resources into the game. If you remove a property
from the script, expand **Unused** to review or remove its saved value.

Add tags in the Inspector header under **Tags**. Find tagged objects from
Lua with `host.find_with_tag("player")` or `host.find_all_with_tag("coin")`.

## Play audio from an object

Drop a WAV, OGG, MP3 or FLAC file into **Assets**. Select it to see its
duration, sample rate and channel count or to preview it. **Load Type**
defaults to **Automatic**, which decompresses clips shorter than ten seconds
into memory and streams longer clips from disk. Choose **Streaming** to
stream a short clip, or **Decompress On Load** to keep a longer clip ready
in memory. The override follows the asset's `.rotmeta` file into other
projects when you copy both files.

In **Edit → Project Settings → Audio**, set the volume of **Master**,
**Music**, **SFX** and **UI**, or add your own buses. The **Bus** field on
an **Audio Source** chooses where it plays. Renaming a bus preserves its
assignments. Sources assigned to a removed bus route to Master. Tick
**Low Pass** on a bus to muffle it above a cutoff, or do it from a script
with `host.audio.set_bus_low_pass("Music", 600)` when a menu opens and
`host.audio.set_bus_low_pass("Music", nil)` when it closes. **High
Pass** thins a bus out below a cutoff, and with Low Pass makes a radio or
telephone voice; `host.audio.set_bus_high_pass("SFX", 500)` does the same
from a script. **Reverb**
from 0 to 1 makes a bus ring on, as in a cave or a hall;
`host.audio.set_bus_reverb("SFX", 0.4)` does the same from a script.
**Echo** from 0 to 1 repeats a bus a third of a second later, each repeat
quieter, as across a canyon; `host.audio.set_bus_echo("SFX", 0.4)` does
the same from a script.

Choose **Add Component → Audio Source** on the emitting object and select
the imported sound in **Audio Clip**. Use **Preview**
to hear the clip with its current volume and pitch. **Play On Start** starts
the sound when the source becomes active. Enable **Loop** for ambience.

Set **Spatial Blend** to 1 for 3D sound. The **Min Distance** sphere marks
where falloff begins and **Max Distance** marks where fully 3D sound becomes
silent. Intermediate blend values mix 2D and 3D sound. Add **Audio Listener**
to a moving character or leave it off to listen from the active Game camera.

In a script on the source object, use
`host.self:component("AudioSource"):play()` to start the assigned sound.
Use `play_one_shot()` for clips that may overlap, such as footsteps.
See the [Lua Audio Source API](../LUA-API.md#audio-source).

## Build a game HUD

Choose **Object → UI → Canvas**, then add **Text** or **Image** under it.
Creating the first Text or Image also creates a Canvas. In **Rect
Transform**, choose an **Anchor Preset**. Fixed axes use position and size.
Stretched axes use edge insets. Positive X goes right, positive Y goes up,
and the Canvas scales offsets and fonts from its **Reference Height**.

Select a Base Color PNG in an Image's **Texture** field, or leave it empty
for a solid rectangle. Use **Fill** and **Fill Direction** for bars and
meters. Canvas objects draw in Hierarchy order. Later siblings appear
above earlier siblings, and the legacy Game HUD appears above the canvases.

Open **Game** and select an aspect to preview the HUD. While stopped, turn on
**Edit Canvas** and click an element to select it in the Hierarchy and
Inspector. Drag inside its outline to move it, or drag an edge or corner
handle to resize it. The anchor settings stay in place, so a stretched
element still follows its parent as you switch aspects. With the canvas
focused, use the arrow keys to move by one reference unit, or hold Shift
to move by ten. A completed drag is one Undo step. Press Escape during a
drag to cancel, or press it again to leave **Edit Canvas**. Play also
leaves the tool and restores the game's normal controls.

Children placed by a **Layout Group** show a read-only outline. Select
the group to change their placement. Locked objects and linked prefab
parts can be inspected from the canvas. Use **Rect Transform** in the
Inspector for exact values, or the existing **UiRect** component edit
through MCP. Try the fixed card, stretched action bar and layout-managed
inventory label in the
[Arrange HUD sample](../../examples/content/canvas-design/README.md).

A Lua script can call `counter:set_text("Coins: 3 / 10")` on a `UiText` handle and
`health:set_fill(2 / 3)` on a `UiImage` handle. See the
[Lua API](../LUA-API.md#ui-text-and-image). Save the scene before Build.

Choose **Object → UI → Button** for a Rect Transform, Image, Button and
Text child. The Button's four tints multiply the colors on the Button and
its children. Turn off **Interactable** to keep the Button visible while
skipping it during focus navigation.

In Play, click a Button or navigate with Tab, the arrow keys, a D-pad or
the left stick. Enter, Space and the bottom gamepad face button activate
the focused Button. Attach a Script to the Button with an `on_click`
callback, or listen for `ui_click` from another object. Canopy Crossing's
title and pause menus show how to use the [menu Lua API](../LUA-API.md#canvas-buttons-and-menus).

Choose **Object → UI → Slider** for a volume, sensitivity or brightness
control. Set **Min Value**, **Max Value** and **Value**; turn on **Whole
Numbers** for steps of 1. **Direction** chooses the way the value grows, and
**Fill Color** and **Handle Color** style it over the track Image. In Play,
drag the Slider, or focus it and use the arrow keys, a D-pad or the left
stick along its direction; the other arrows move focus. Attach a Script
with an `on_value_changed` callback and read
`host.self:component("UiSlider").value`, as the
[Lua API](../LUA-API.md#canvas-sliders) describes. Open the
[Slider sample](../../examples/content/ui-slider/slider.scene.json) as a
project to try one that sets the Music volume.

Choose **Object → UI → Toggle** for a checkbox, such as sound, subtitles
or fullscreen. It makes a box with a label beside it; the box's Image is
what the mark is drawn on. **Is On** sets how it starts and **Check
Color** the mark drawn while it is on. In Play, click it, or focus it and
press Enter, Space or the gamepad's South button. Attach a Script with an
`on_value_changed` callback and read
`host.self:component("UiToggle").is_on`, as the
[Lua API](../LUA-API.md#canvas-toggles) describes. Open the
[Toggle sample](../../examples/content/ui-toggle/options.scene.json) as a
project to try one that mutes all sound.

To offer one choice of several, such as a difficulty, give the Toggles the
same **Group** name. A player turning one on turns the others off, and the
one that is on stays on until another is picked. Start exactly one of
them with **Is On** ticked. Each Toggle that changes runs its own
`on_value_changed`. A script's `set_on` follows the same rule without
running those callbacks.

To ship in several languages, give each Text a **Localization Key** such
as `menu.play`. Open **Edit → Project Settings → Localization**. Use
**Add Language** and **Add Key**, then select the key and enter its translations.
Enter, Tab or clicking away commits an edit. Escape cancels the draft and
Shift+Enter inserts a line break in a translation. Edits write to
`strings.csv` at the project root and can be undone with the project's
shared Undo history. Use **Refresh Table** after editing the CSV elsewhere.

Play and Build use the first language by default. Choose another with
`host.locale.set("fr")`. The game remembers the choice for the next
launch; a built game that cannot save keeps it across Reset only. A Text with an empty or missing translation displays its authored
text, which is also what you see while editing the scene. Use **Clear**
beside a translation to restore that fallback. Read a string in Lua with
`host.locale.text("menu.play")`. The
[Lua API](../LUA-API.md#localization) has the details, and the
[localization sample](../../examples/content/localization/menu.scene.json)
switches a menu between English and French with a Toggle, with its
strings in [strings.csv](../../examples/content/localization/strings.csv).

Choose **Object → UI → Input Field** for a name, a seed or a search box.
Set **Placeholder** for the hint shown while it is empty and **Max
Length** for the most characters a player may type. In Play, click the
field or move focus to it, type, remove the last character with Backspace
and press Enter to submit; Up, Down and Tab move focus on. On a gamepad,
South submits and Up and Down move focus; no other button or stick
reaches the game while the field has focus. Attach a Script
with `on_value_changed` and `on_submit` callbacks and read
`host.self:component("UiInputField").text`, as the
[Lua API](../LUA-API.md#canvas-input-fields) describes. The caret stays at
the end of the text: there is no selection, copy, paste or IME yet. Open
the [Input Field sample](../../examples/content/ui-input/name-entry.scene.json)
as a project for a name box that greets whoever types.

To line items up, select their parent, give it a Rect Transform and choose
**Add Component → Layout Group**. Its children stack from the top down, or
from the left when **Direction** is Horizontal, with **Spacing** between
them and **Padding** around them. Each child keeps its own height in a
column, or width in a row; **Child Alignment** stretches it across the
group or keeps its size at the start, centre or end. The group places
child Rect Transforms through any intervening objects without Rect
Transforms. A disabled child leaves no gap. Set **Direction** to Grid for
an inventory or a keypad. Children fill equal cells of **Cell Width** by
**Cell Height**,
**Columns** across and then down, and each takes the cell's size. Tick
**Scroll** when the children do not fit: the group keeps its size, clips
them to its padded box and scrolls with the mouse wheel, or as focus moves
to a control that is out of view. A player can also drag the list itself:
a press that moves more than a few pixels along the list scrolls it instead
of clicking what was under it. A list of Text alone scrolls the same way.
The bar on the trailing edge appears when there is more to see; drag its
thumb, or press above or below it to move a whole page. Give the group 6 or
more Right Padding, or Bottom Padding for a row, to keep the bar clear of
the children; the Inspector warns when it is less. A script reads and sets the position as
`object:component("UiLayout").scroll`, from 0 at the top to 1 at the end,
and hears `ui_scrolled` when a player moves it, as the
[Lua API](../LUA-API.md#scrolling-layout-groups) describes. Open the
[scroll sample](../../examples/content/ui-scroll/save-list.scene.json) as a
project for a list of twelve saves in a box that shows five, with a **Top**
button that jumps back to the first. Open the
[layout sample](../../examples/content/ui-layout/menu.scene.json) for a
pause menu, a row of icons and a grid of slots built this way.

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

## Set a breakpoint

1. Open **Window → Script Debugger**. Choose a Lua file, enter the line
   number and click **Add Breakpoint**. In Rot Yard’s Lift scene, try
   line 13 of `Assets/Sliding Gate Motion.lua` to inspect the `held` local.
2. Start **Play**. The debugger opens when a script reaches a breakpoint.
   Select a frame in **Call Stack** to inspect its **Locals**. Expand a
   table to inspect its entries.
3. Press **F10** to step over the current line, **F5** to continue or
   **Shift+F5** to stop Play. Change these keys under **Keyboard Shortcuts**.

Use the check box to temporarily disable a breakpoint and **Remove** to
delete it. Rot saves breakpoints with the project’s editor settings. You can also
choose a shared Lua module and step through its code while a caller runs.
Restart **Play** after adding the first enabled breakpoint to a running
session. Breakpoints engage after the run finishes initializing.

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
