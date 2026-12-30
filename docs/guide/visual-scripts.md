# Script without code

A Visual Script gives an object behavior without writing Lua. It is a list
of events, such as **On Start** or **On Trigger Enter**, and the actions each
one runs, such as **Move**, **Wait** or **Set Enabled**. Unity's Visual
Scripting and Unreal's Blueprints serve the same purpose. You build it from
lists in the editor; underneath it is a `.vscript` text file, so an AI app
can write it too, and the editor reloads it when it changes.

The sample in
[`examples/content/visual-script`](../../examples/content/visual-script)
opens a gate after one second, turns off its lamp and spins a fan. Its
`Lantern.vscript` fills a slider, switches a light and calls a function in
`Lantern Oil.lua`. This page walks through it.

## Make a Visual Script and attach it

1. Choose **Assets → Create → Visual Script…**, name it **Spinner** and
   click **Create**. `Spinner.vscript` appears in **Assets** with the kind
   **Visual Script**.
2. Select an object, click **Add Component → Script** and choose
   **Spinner.vscript**. Attach it the same way you attach a Lua file.
3. Press **Play**. The new file logs `Started` and turns the object
   45 degrees a second.

## Edit it

Double-click the file in **Assets**, or select it and click **Edit Visual
Script…** in the **Inspector** (it is also on the file's right-click menu).
The editor opens with two lists:

- **Variables**: one row each with a **Name**, a **Type** (Number, Boolean,
  Text, Vector, Object, Sound or Prefab) and a **Default**. **Add Variable**
  adds a row; **×** removes it.
- **Events**: each event, such as **On Start**, is a section you can fold.
  Its **⋮** menu moves it up or down or removes it. Below it are its
  actions, each a box with its fields and its own **⋮** menu. **Add Event**
  and **Add Action** list everything available; hover an item to read what
  it does.

To make the fan from the sample: **Add Variable**, name it `speed`, leave it
a Number and set it to `90`. **Add Event → On Update**, then **Add Action →
Rotate**. In **By**, open the **⌄** menu beside **Y** and choose
**Variable → speed**. Click **Save**.

Every value works this way: type a number or text, tick a box, or use the
**⌄** menu to take it from a variable, **Time**, **Tick Length**, an input
**Axis** or a **Button**. **Target** chooses **Self**, an Object variable,
or, in trigger and collision events, **Other**, the object that touched
this one. **If** asks for a condition (a value, an operator such as `=` or
`<`, and another value, or **Is True**) and has **Then** and **Else** lists.

Use **Tab** and **Shift+Tab** to move through the script. The view scrolls
to the next control, even in a wide action. You can also drag the scrollbars
to see a different part of the script. **Enter** confirms a field or presses
the focused button. With no control focused, **Enter** saves the script.

Press **Escape** to leave a field or close a menu. When you close a changed
script, choose **Save** to keep the changes, **Discard** to drop them or
**Cancel** to return to editing.

If **Save** is greyed out, look below the file name for the reason, such as
`On Start › Wait › Seconds: expected a number, found text`. The editor
reimports the file as soon as you save.

## Variables on each object

Each variable appears in the object's **Script** section, like a Lua
property. Set `speed` to `180` on one fan and leave another at `90`: each
attachment keeps its own value. An Object, Sound or Prefab variable is an
empty field there that you fill by dragging from **Hierarchy** or
**Assets**.

The sample's gate, `Gate.vscript`, uses one for its lamp. On Start it logs a
message, **Wait**s `delay` seconds, **Move**s by `lift` with **Per Second**
off (the whole amount at once), turns the `lamp` off with **Set Enabled**,
and **Emit Event**s `gate_open`. A second event, **On Event: gate_open**,
logs `Gate open`.

- **Wait** pauses only this event. The rest of the game keeps running.
- **Emit Event** sends a named event. Any Visual Script with an **On
  Event** of that name, or Lua script using `host.on`, receives it.
- **Set Variable** and **Add to Variable** change this object's copy of a
  variable during Play; with **If** they count and decide, for example
  greeting only the first visitor.

## Game Variables shared by every script

A Game Variable belongs to the project, not to one object. Every Visual
Script and Lua script reads and sets the same value, and it keeps its value
when a scene loads another. Each Play, Play Check and built game starts it
at its default.

Add them in **Edit › Project Settings… › Game Variables**: choose **Add
Game Variable**, then set its **Name**, **Type** (Number, Boolean or Text)
and **Default**. Each change is one step in **Undo**. The list is saved in
the project's `.rot-project.json`, up to 64 variables.

In a Visual Script, a value's **⌄** menu has a **Game Variable** submenu
listing the project's variables of the type the field needs. **Set Game
Variable** and **Add to Game Variable** change one, and **On Game Variable
Changed** runs during the tick after a change, once however many scripts
set it. When two scripts set one variable in the same tick, the later one
wins. If a script names a variable the project does not have, or uses it as
another type, its row shows a warning, and during Play the script stops
with an error naming the variable.

In Lua, use `host.vars.get("presses")`, `host.vars.set("presses", 4)` and
`host.vars.changed("presses")`; see `docs/LUA-API.md`.

## Act on every object with a tag

Open the [Shutter Puzzle](../../examples/content/shutter-puzzle). A test
ball lands on a pressure plate, which raises the blue shutters in scene
order. The orange panel has no matching tag and stays put.

To build this behavior, give the shutters the `gate` tag on their
objects. On the plate's **On Trigger Enter** event, choose **Add Action →
For Each Tagged Object**. Set **Tag** to `gate` or bind it to a Text
variable. In **Actions**, add **Wait** for 0.25 seconds and **Move** with
**Target → Current Object**, **By** set to `[0, 2.5, 0]` and **Per Second**
off. Use your editor's Undo and Redo shortcuts to undo and redo changes
in the open draft.

The loop gathers exact tag matches in scene order when it starts. Each
object completes its actions, including any waits, before the next one
begins. An object added or tagged during the wait joins on the next
activation. If an object is removed, actions targeting it are skipped.
**Current Object** points to the item of the innermost loop, then returns
to the outer loop's item after the inner loop finishes.

## Count button presses, repeat and calculate

Open the [Button Counter](../../examples/content/button-counter). Press
Space, click, or press the gamepad's bottom face button: the blue counter
grows with each press, and on the third the door rises. A second later the
Tally scene loads, and its `Tally.vscript` logs the count it reads from the
`presses` Game Variable and sizes its cube by it.

The counter's `Counter.vscript` uses an **On Button Pressed** event. Its
**Input Action** is `press`, the scene's button action; type the name or
choose it from the **⌄** menu beside the field, which lists the open
scene's button actions. **On Button Released** fires when the button goes
up. Both fire once, on the tick the button changes, for every key, mouse
button and gamepad button bound to the action. They read the same recorded
input as Lua's `host.button`, so a replay or Play Check runs them the same
way, and a button in a control set that is off does not fire.

The event adds 1 to the `presses` Game Variable with **Add to Game
Variable** and runs the `show_presses` function, which sets the counter's
scale to `count × 0.25 + 0.5` (see
[Run the same actions from several events](#run-the-same-actions-from-several-events)).
To build a value like that, open the value's **⌄** menu and choose
**Calculate**, then an operation such as **Add**. The value becomes the
operation's first operand, and the calculation reads in place, in brackets,
as `presses × 0.25 + 0.5` does: each operand is a field with its own **⌄** menu,
so an operand can be a variable or another calculation, and the operation
itself is a menu you can change without losing the operands. Numbers have
Add, Subtract, Multiply, Divide, Remainder, Minimum, Maximum, Absolute,
Round, Floor, Ceiling, Clamp and Random; vectors have Add, Subtract, Scale,
Length, Distance, Normalize and Dot. **Random** uses the game's seeded random
numbers, so a replay gives the same values. Dividing by zero, a remainder by
zero, an overflow or normalizing a zero vector gives 0 (or `[0, 0, 0]`), and
the **Console** shows one warning naming the event, action and place.

When `presses` reaches 3, a **Repeat** runs ten times: it moves the door up by
`lift ÷ 10` and **Wait**s 0.05 seconds. Inside a Repeat, the **⌄** menu offers
**Index**, the run number counting from 1. **While** runs its actions again
and again while a condition holds.

A loop cannot hang the game. Repeat and While together run their actions at
most 10000 times each time an event runs, in one tick; then the loop stops,
the event goes on after it, and the **Console** shows one warning such as
`On Update › While (events[0].actions[1]): stopped after 10000 loop steps in
one tick`. A **Wait** inside a loop starts the count again. Loops can be
inside one another 8 deep, and calculations 8 deep.

## Read and set component properties

A script can change a component, not only its object's position: switch a
Light or a Navigation Obstacle on and off, make a Button not interactable,
set a Slider's value, a Camera's priority or a Nav Agent's speed.
**Set Component Property** has a **Component** menu and a **Property** menu
with that component's fields, each with its range; a long list has a search
box at the top. Choosing a property gives **Value** its type: a number, a
whole number, a Boolean, or an `[r, g, b]` vector for a colour. A Text takes
any value and shows it as text, as **Log** does. **Target** works as for
**Move**. These are the fields:

<!-- runtime fields: generated by reference_document_matches_the_table -->

| Component | Properties |
| --- | --- |
| Light | Color (0..1), Enabled, Intensity (0..16), Range (0.1..10000), Spot Angle (1..90), Width (0.01..1000), Height (0.01..1000), Radius (0.01..500), Light Shafts |
| Lens Flare | Enabled, Intensity (0..100) |
| Light 2D | Color (0..1), Enabled, Intensity (0..100), Outer Radius (0.01..10000) |
| Mesh Renderer | Enabled, Tint (0..1) |
| Audio Source | Doppler (0..5), Loop, Occlusion (0..1), Pitch (0.1..3), Volume (0..1) |
| Image | Color (0..1), Fill (0..1) |
| Text | Color (0..1), Rich Text, Text |
| Camera | Enabled, Priority (whole number), Field of View (10..120), Near Clip (0.01..1000), Far Clip (0.1..1000000), Orthographic Size (0.01..10000), Path Position (-1000000..1000000) |
| Sprite Renderer | Frame (whole number) |
| Trail Renderer | Emitting |
| Button | Interactable |
| Slider | Interactable, Value |
| Toggle | Interactable, Is On |
| Input Field | Interactable, Text |
| Dropdown | Interactable |
| Rect Transform | Clip Children, Opacity (0..1), Position X (-1000000..1000000), Position Y (-1000000..1000000), Width (-1000000..1000000), Height (-1000000..1000000) |
| Nav Agent | Speed (0..1000) |
| Navigation Area | Blocked, Cost (0.1..100), Enabled |
| Navigation Obstacle | Enabled |
| Timeline | Speed (0..100) |
| Animation Player | Speed (0..100) |
| Animator | Enabled |
| Two Bone IK | Weight (0..1) |
| Look At | Weight (0..1) |

<!-- end runtime fields -->

To read one, open a value's **⌄** menu and choose **Component Property**,
then the component and the property. The value row has a third menu for the
object to read from: **Self**, an Object variable, or **Other** and
**Current Object** where they exist.

- A read gives the value at the start of the tick; a set shows on the next
  tick.
- A number is held to the property's range, so Intensity 20 becomes 16 and
  Pitch 5 becomes 3, and a whole number is rounded. Saving refuses a number
  typed outside the range, naming the property. Setting a colour keeps its
  alpha.
- If the object the script is on lacks the component, the row shows a
  warning such as `Counter has no Light component.` During Play, a set on an
  object without the component does nothing, a read gives 0, false, empty
  text or `[0, 0, 0]`, and the **Console** shows one warning per script and
  component.

In the [Button Counter](../../examples/content/button-counter), each press
also makes the counter greener and the Sun brighter. In the file:

```json
{ "do": "set_component_property", "component": "light", "field": "intensity", "value": 2, "target": "sun" }
{ "do": "log", "message": { "component": "light", "field": "intensity", "target": "sun" } }
```

In the [Visual Script sample](../../examples/content/visual-script),
**Lantern.vscript** waits 1.5 seconds, fills the Level slider and switches
the Lantern's Light off, then logs both back.

The file names of components and fields, and the Lua each uses, are in the
generated [Visual Script reference](../VISUAL-SCRIPT.md#component-properties).

## Run the same actions from several events

A function is a named list of actions inside the script, like a Unity
subgraph or an Unreal Blueprint function. Write the actions once and run
them from any event, or from another function.

In the [Button Counter](../../examples/content/button-counter), the
`show_presses` function sets the counter's scale and tint and the Sun's
intensity from its `count` input. **On Start** runs it with `presses`, which
is 0 when Play starts, and **On Button Pressed** runs it again after each
press.

1. Under **Functions**, choose **Add Function** and type its **Name**.
2. **Add Input** adds a row with a name and a **Type**: Number, Boolean,
   Text or Vector. **×** removes it.
3. Add its actions with **Add Action**, as in an event. Inside a function,
   a value's **⌄** menu has **Function Input**, which reads one of its
   inputs.
4. In an event, choose **Add Action → Run Function**, pick the function and
   set a value for each input. Each value row is named by its input.

- The event goes on when the function ends. If the function waits, the
  event waits with it.
- Each run has its own inputs, so two events can run the same function at
  the same time with different values.
- A function has no return value. To pass a result back, set a variable.
- Renaming a function or an input updates every **Run Function** and
  **Function Input** that uses it; one **Undo** step undoes both. Adding an
  input gives each **Run Function** a value for it.
- Removing a function that is still run greys out **Save**, with a reason
  such as `On Start › Run Function › Function: no function named "bump"`.
- A function cannot run itself, directly or through another function.
- A script has at most 32 functions, each with at most 8 inputs. Names
  follow the variable name rule.
- Loop steps inside a function count towards the 10000-step limit of the
  event that runs it. Only the first loop to reach the limit warns, and a
  warning inside a function names it, such as `Function spin › While
  (functions[0].actions[0]): stopped after 10000 loop steps in one tick`.
- A function that waits and runs every tick starts a new wait each tick,
  as a waiting event does; a script can have at most 64 waits running.

Functions belong to one script; another script cannot run them.

## Call a function in a Lua script

**Call Script Function** runs a function that a Lua script on an object
offers, and can keep what it returns. A Lua script offers functions in its
`functions` table:

```lua
return {
    functions = {
        take_damage = function(properties, host, amount)
            properties.health = properties.health - amount
            return properties.health
        end,
    },
}
```

1. Choose **Add Action → Call Script Function** and set **Target** to the
   object: **Self**, an Object variable, or **Other** in trigger and
   collision events.
2. Type the **Function**, `take_damage`, or choose it from the **⌄** menu.
   The menu is there when the object is known: **Self**, or a variable you
   filled in the scene. A function the script adds while it runs is not in
   the menu, but its name can be typed.
3. **Add Argument** passes a value: a number, Boolean, text, vector or
   Object variable, at most 8. The function gets them after `properties`
   and `host`.
4. Choose a variable for **Result** to keep what the function returns, or
   leave it at **None**.

- On an object with several scripts, the first enabled one that offers the
  function runs, in the order they have in the **Inspector**.
- The function runs at once, as its own script. The event goes on when it
  returns.
- A call that cannot be made never stops the event. The **Console** shows one
  warning for that action, such as `On Click › Call Script Function
  (events[0].actions[0]): no script on "Door" offers a function "open"`, and
  the next action runs. The same goes for an empty or destroyed target, a
  disabled script and an error inside the function.
- A result the variable cannot hold exactly, such as text for a Number,
  shows a warning and leaves the variable as it was. A vector is a table of
  three numbers. No result empties an Object variable.
- The function cannot wait. `host.wait` in it is an error like any other;
  start a coroutine there with `host.start_coroutine` and the call returns
  at once.
- An object destroyed by a call can still be called until the tick ends. From
  the next tick the call warns.

In the file:

```json
{ "do": "call_script_function", "target": "door", "function": "take_damage", "args": [10], "result": "health" }
```

## Stop on an action

A breakpoint stops the game just before an action runs, so you can look at the
script's variables.

1. Open the Visual Script and click the round mark at the start of an action.
   The mark fills. Click it again to remove the breakpoint. In the sample, open
   **Lantern.vscript** and mark **Call Script Function**.
2. Click **Cancel** to close the editor; marks are kept without **Save**. Press
   **Play**. When the action is reached the game stops, and the script opens
   with that action outlined.
3. Above the lists, **Variables** shows each variable of this object's script
   and **Event Values** what the event or function was given: **Other**, a
   function's inputs, **Index**, **Delta Time**.
4. Go on:
   - **Step** (**F10**) runs this action and stops at the next one, also in a
     **Then**, a loop or a function. After a **Wait** the game runs until the
     wait ends.
   - **Step Into** (**F11**) also enters a Lua function or another script the
     action runs.
   - **Step Out** (**Shift+F11**) finishes a function and stops at the action
     that ran it.
   - **Continue** (**F5**) runs to the next breakpoint.
5. **Show Lua** shows the Lua the action became, at the line the game is
   stopped on.

- **In Lua.** Step Into on **Call Script Function**, or a breakpoint in the
  Lua function, shows that file at its line in place of the lists. Click
  **Show Lua** to see the action that called it. A step there goes line by
  line; after the function returns it stops at the next action.
- **On Start.** The actions before its first **Wait** run while Play is being
  made, before the game can stop. Breakpoints there never stop; hover the mark
  to see which.
- **Loops** stop before each run and once more when they end. An **If** that
  is always true stops at its first action.
- **Moving actions.** Save keeps each breakpoint on its action when you move
  it, and drops it with an action you remove. When something else changes the
  file, such as a code editor or an AI app, its breakpoints are removed and the
  **Console** says so.
- **Editing while stopped.** You can edit and save; the running script
  changes when the game goes on.
- **Closing.** The editor closes by itself once the game runs on, unless you
  opened it or changed something. Closing it leaves the game stopped: the
  **Script Debugger** shows the same stop, lists every breakpoint with a check
  box to switch it off, and its buttons do the same.
- Add the first breakpoint before you press **Play**. Without any, Play
  runs with no debugger at all.

## The file underneath

You never need to open the file, but an AI app or a code editor can. The
fan above is saved as:

```json
{
  "variables": [
    { "name": "speed", "value": 90 }
  ],
  "events": [
    {
      "on": "update",
      "actions": [
        { "do": "rotate", "by": [0, { "var": "speed" }, 0] }
      ]
    }
  ]
}
```

`update` runs every tick. `rotate` adds degrees, and by default multiplies
them by the tick length, so `speed` is in degrees per second. The gate is:

```json
{
  "variables": [
    { "name": "delay", "value": 1 },
    { "name": "lift", "value": [0, 2.5, 0] },
    { "name": "lamp", "type": "object" }
  ],
  "events": [
    {
      "on": "start",
      "actions": [
        { "do": "log", "message": "The gate opens soon" },
        { "do": "wait", "seconds": { "var": "delay" } },
        { "do": "move", "by": { "var": "lift" }, "per_second": false },
        { "do": "set_enabled", "target": "lamp", "value": false },
        { "do": "emit", "event": "gate_open" }
      ]
    },
    {
      "on": "event",
      "name": "gate_open",
      "actions": [{ "do": "log", "message": "Gate open" }]
    }
  ]
}
```

A counter with a decision:

```json
{ "do": "add", "var": "count", "value": 1 },
{ "do": "if", "condition": { "left": { "var": "count" }, "op": "==", "right": 1 },
  "then": [{ "do": "log", "message": "First visitor" }] }
```

The counter's button event, loop and calculations are written:

```json
{ "on": "button_pressed", "action": "press", "actions": [...] }
{ "do": "repeat", "times": 10, "actions": [...] }
{ "do": "while", "condition": { "left": { "var": "count" }, "op": "<", "right": 3 }, "actions": [...] }
{ "do": "log", "message": { "get": "index" } }
{ "calc": "divide", "args": [{ "var": "lift" }, 10] }
```

Functions go between `variables` and `events`, and an input is read with
`{ "input": name }`:

```json
"functions": [
  {
    "name": "show_presses",
    "inputs": [{ "name": "count", "type": "number" }],
    "actions": [{ "do": "log", "message": { "input": "count" } }]
  }
]
{ "do": "run_function", "function": "show_presses", "inputs": [{ "name": "count", "value": 3 }] }
```

A file that uses these needs this version of the editor. An older editor
refuses it by name and marks the asset invalid rather than guessing: for
example `events[0].on: unknown event "button_pressed"`, `unknown action
"repeat"`, for a calculation `...value: a value object needs "var" or
"get"`, or for functions `file.functions: unknown key`. Files without them
load, run and save exactly as before.

If a file edited by hand has a mistake, such as a misspelled key, the
**Console** shows one line with its place, for example
`events[0].actions[1].byy: unknown key`, and the asset is marked invalid
until you fix it. The editor then shows the reason and offers **Open in Code
Editor** instead of the lists.

## Use it with an AI app

On Linux, ask an approved app to propose a change to the press count in
[Button Counter](../../examples/content/button-counter/README.md). Choose
**Review Visual Script Change** in **AI Connection** to see the source diff
and the app that proposed it. Choose **Apply Visual Script Change** to import
the accepted graph or **Discard** to drop the proposal. **Cancel** closes the
diff so you can return to it later.

Apps can discover the graph format with `topic:visual_script` in `rot_tools`.
They read the file with `visual_script_source_inspect`, submit a reviewed
change with `visual_script_source_propose`, or publish directly with
`visual_script_source_replace`. The app reads the same source you see in the
editor. If the file changes before either of you saves, the older save is
refused and your draft stays open. Use **Discard draft and reload file** when
you want the newer version.

Connect the script to an object or set a declared property with `scene_components_edit`. For example, changing the pressure plate's `gate_tag` controls which shutters it opens. The [adapter guide](../../crates/rot-mcp/README.md) describes source paging and the revision checks.

Visual Scripts run in **Play** and in a built game. When you need more than
these actions, [write a Lua script](scripting.md); the
[format reference](../VISUAL-SCRIPT.md) lists everything a Visual Script can
do.
