# Script without code

A Visual Script gives an object behavior without writing Lua. It is a list
of events, such as **On Start** or **On Trigger Enter**, and the actions each
one runs, such as **Move**, **Wait** or **Set Enabled**. Unity's Visual
Scripting and Unreal's Blueprints serve the same purpose. You build it from
lists in the editor; underneath it is a `.vscript` text file, so an AI app
can write it too, and the editor reloads it when it changes.

The sample in
[`examples/content/visual-script`](../../examples/content/visual-script)
opens a gate after one second, turns off its lamp and spins a fan. This page
walks through it.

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

The keyboard works throughout: **Tab** moves between fields, **Enter**
confirms a field and, when no field is being edited, saves; **Escape**
cancels a field edit, then closes the editor. If you have unsaved changes it
asks whether to save them first.

**Save** is greyed out while something is incomplete, and the reason is
shown beside it in words, for example `On Start › Wait › Seconds: expected a
number, found text`. A saved file is reimported at once.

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

If a file edited by hand has a mistake, such as a misspelled key, the
**Console** shows one line with its place, for example
`events[0].actions[1].byy: unknown key`, and the asset is marked invalid
until you fix it. The editor then shows the reason and offers **Open in Code
Editor** instead of the lists.

## Use it with an AI app

Ask a connected app to edit the pressure plate in [Shutter Puzzle](../../examples/content/shutter-puzzle/README.md). It can discover the action names through `rot_tools` with `topic:visual_script`, inspect the asset with `visual_script_source_inspect`, and publish a valid change with `visual_script_source_replace`. Both tools are available through `rot_tools`. The app reads the same source you see in the editor. If the file changes before either of you saves, the older save is refused and your draft stays open. Use **Discard draft and reload file** when you want the newer version.

Connect the script to an object or set a declared property with `scene_components_edit`. For example, changing the pressure plate's `gate_tag` controls which shutters it opens. The [adapter guide](../../crates/rot-mcp/README.md) describes source paging and the revision checks.

Visual Scripts run in **Play** and in a built game. When you need more than
these actions, [write a Lua script](scripting.md); the
[format reference](../VISUAL-SCRIPT.md) lists everything a Visual Script can
do.
