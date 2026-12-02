# Script without code

A Visual Script gives an object behavior without writing Lua. It is a list
of events, such as **start** or **trigger_enter**, and the actions each one
runs, such as **move**, **wait** or **set_enabled**. Unity's Visual
Scripting and Unreal's Blueprints serve the same purpose. The file is
`.vscript` text, so you or an AI app can write it, and the editor reloads it
when it changes.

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

Open the file in your code editor to change it. This is the sample's fan:

```json
{
  "variables": [
    { "name": "speed", "value": 90 }
  ],
  "events": [
    {
      "on": "update",
      "actions": [{ "do": "rotate", "by": [0, { "var": "speed" }, 0] }]
    }
  ]
}
```

`update` runs every tick. `rotate` adds degrees, and by default multiplies
them by the tick length, so `speed` is in degrees per second.

## Variables

Each entry in `variables` appears in the object's **Script** section, like
a Lua property. Set `speed` to `180` on one fan and leave another at `90`:
each attachment keeps its own value. A variable declared with
`"type": "object"`, `"sound"` or `"prefab"` is an empty field you fill by
dragging from **Hierarchy** or **Assets**.

The sample's gate uses an object variable for its lamp:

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

- `wait` pauses only this event. The rest of the game keeps running.
- `"per_second": false` moves by the whole amount at once.
- `"target": "lamp"` acts on the object assigned to the `lamp` field. In
  trigger and collision events, `"target": "other"` is the object that
  touched this one.
- `emit` sends a named event. Any Visual Script with an `event` entry of
  that name, or Lua script using `host.on`, receives it.

## Decisions and counters

`if` runs `then` when its condition holds, otherwise `else`. `set` and `add`
change this object's copy of a variable during Play. This sensor counts
visitors and greets only the first:

```json
{ "do": "add", "var": "count", "value": 1 },
{ "do": "if", "condition": { "left": { "var": "count" }, "op": "==", "right": 1 },
  "then": [{ "do": "log", "message": "First visitor" }] }
```

## When something is wrong

A mistake in the file, such as a misspelled key, shows one line in the
**Console** with the place in the file, for example
`events[0].actions[1].byy: unknown key`. The asset is marked invalid until
you fix it.

## Use it with an AI app

Ask the app to read `rot_tools` `topic:visual_script`, the full list of
events, actions and values. It can then write a `.vscript` file under
**Assets** and attach it with `scene_components_edit`, like a Lua file.

Visual Scripts run in **Play** and in a built game. When you need more than
these actions, [write a Lua script](scripting.md); the
[format reference](../VISUAL-SCRIPT.md) lists everything a Visual Script can
do.
