# Rot Engine Lua API

Save this as a `.lua` asset, attach it to any object as a Script, and start Play. It logs the first floor hit and logs again whenever the hit object changes. The floor needs an enabled Collider.

```lua
local last_hit

return {
    properties = { distance = 20 },

    on_start = function(transform, properties, host)
        host.log("Ground probe started for " .. host.self.name)
    end,

    on_update = function(transform, properties, dt, host)
        local origin = host.self.world_transform.translation
        local hit = host.raycast(origin, {0, -1, 0}, properties.distance)
        local hit_id = hit and hit.object_id
        if hit_id and hit_id ~= last_hit then
            host.log("Ground hit: " .. hit_id)
        end
        last_hit = hit_id
    end,
}
```

The Script Inspector shows `distance` with a default of 20 world units.

Approved AI apps can apply validated Lua changes while Play is stopped. To inspect a diff first, turn on [Review each Lua edit](guide/ai.md#review-a-lua-change) in AI Connection.

## Organizing a first playable

Give each behavior a clear owner. For a third-person character, keep movement
on the player, reuse the player through a prefab and use the camera's follow
component where it fits. Give the project named input actions so bindings can
change without rewriting the behavior. Declare tuning values such as speed
or jump height in `properties` so the creator can adjust them in the Inspector.
Use a shared module under `Assets/Scripts/` when two behaviors need the same
logic. Resolve stable references once where possible. Reserve per-tick work
for things that actually change. Canopy's player exposes its jump height and
imports a shared enemy module. [Player script](../examples/rot-platformer/Assets/player.lua)

In an existing project inspect the input map, attached components, asset
IDs and current scene revision before editing. Change one playable behavior,
try it with its named input, and leave its source and tuning controls easy to
find. A connected app can attach an imported Lua asset and adjust declared
properties through MCP. Editing Lua source currently needs project file
access. [Scripting guide](guide/scripting.md) · [AI authoring guide](guide/ai.md)

## Lua version and compatibility

The editor and player run bundled Lua 5.5.1. Existing Script assets keep their
saved `lua54` language identifier and host API version.

Lua 5.5 makes `for` control variables read-only. If a script reassigns its
loop index `i`, declare `local i = i` inside the loop before changing it.
An error with a `nil` error object now yields a string message. The bundled
build keeps Lua's default `LUA_COMPAT_GLOBAL` setting, so existing scripts
can still use `global` as a name. Rename it if the same script needs to run
on a Lua build where `global` is reserved. See the
[Lua 5.5 compatibility notes](https://www.lua.org/manual/5.5/manual.html#8.1).

## Script lifecycle

Return a table with at least one callback or a `functions` table of functions other scripts may call; see [Script](#script). The runtime ignores callback return values. Use module locals for state that lasts between callbacks. Each attachment gets its own Lua instance, even when attachments use the same file. Successful source reload starts a fresh instance at the current pose. Failed loading or initialization keeps the working instance. A runtime error during a tick pauses Play at the previous committed frame.

| Callback | When it runs |
| --- | --- |
| `on_enable(transform, properties, host)` | Runs when the script's object becomes active, including during initial Play before `on_start`. |
| `on_disable(transform, properties, host)` | Runs when the object stops being active, including through a parent, destruction, or Stop. |
| `on_destroy(transform, properties, host)` | Runs once when the object is destroyed or Play stops. Writes to the world during Stop are discarded. |
| `on_start(transform, properties, host)` | Runs once when the instance starts or its replacement initializes. |
| `on_click(transform, properties, host)` | Runs on scripts attached to a Canvas Button when a player activates it. |
| `on_value_changed(transform, properties, host)` | Runs on scripts attached to a Canvas Slider when a player changes its value, and to an Input Field when a player changes its text. |
| `on_submit(transform, properties, host)` | Runs on scripts attached to a Canvas Input Field when a player presses Enter in it. |
| `on_animation_event(transform, properties, name, host, value)` | Runs on scripts on an Animator's object when playback crosses a named event marker, and on a Timeline's or Animation Player's object when it reaches one of its Events. `value` is the Timeline event's number or text, or `nil` for an event without one and for Animator events; a function taking four arguments still runs. |
| `on_net_message(transform, properties, message, host)` | Runs on scripts on an object when another game sends it a message with `host.net.send_to`. `message` is `{name, from, data, object}`: the message name, the sender's peer ID, the payload and this object. Runs after `host.on` network events, before `on_update`. |
| `on_beat(transform, properties, bar, beat, host)` | Runs in the tick after each beat of the scene's [beat clock](#beat-clock), before `on_update`, and once for each beat when a tick has several. `bar` and `beat` count from 1. |
| `on_nav_changed(transform, properties, host)` | Runs on each active script in the first tick whose [path queries](#path-queries) and agents use changed walkable ground, before `on_update`, once however much changed: a fixed collider, a Navigation Area, a Navigation Obstacle or a Navigation Link. The first ground of a Play is no change. Not while the time scale is 0. See [Ground that changes](#ground-that-changes). |
| `on_update(transform, properties, dt, host)` | Runs each tick with a positive time scale. `dt` is the fixed step in seconds multiplied by time scale. |
| `on_predict(state, input, dt, host)` | Runs each tick with a positive time scale, after every script's `on_update` and the tick's coroutines and before `on_late_update`. One tick's movement of the object as a step that can run again. See [Steps that can run again](#steps-that-can-run-again). |
| `on_late_update(transform, properties, dt, host)` | Runs each tick with a positive time scale, after every script's `on_update` and the tick's coroutines, in the same script order. Object reads in it see the poses staged earlier in the tick, so a camera can follow what moved this tick. |
| `on_collision_enter(transform, properties, other, host, contact)` | Runs when solid collider contact with `other` begins. |
| `on_collision_exit(transform, properties, other, host)` | Runs when solid collider contact with `other` ends. |
| `on_trigger_enter(transform, properties, other, host)` | Runs when a sensor overlap with `other` begins. |
| `on_trigger_exit(transform, properties, other, host)` | Runs when a sensor overlap with `other` ends. |
| `on_input_device_changed(transform, properties, device, host)` | Runs once on each active script when the player picks up another device; `device` is `"keyboard"`, `"gamepad"` or `"touch"`, as `host.input_device()` returns. Runs after `host.on` input events, before `on_update`, and also while the game is paused by its menu. See [Device in use](#device-in-use). |
| `on_particle_hit(transform, properties, hit, host)` | Runs on scripts on a Particle System's object for each hit of one of its particles on a solid collider. `hit` is `{position, normal, object, object_id}`. See [Particle System](#particle-system). |
| `on_joint_break(transform, properties, info, host)` | Runs once on scripts on both objects a Joint held, in the tick after it breaks. `info` is `{force, torque, joint, object, object_id}`. See [Joint](#joint). |
| `on_break(transform, properties, contact, host)` | Runs once on scripts on an object with a [Breakable](#breakable) in the tick it breaks, before its pieces take its place. `contact` is `{point, normal, impulse, object, object_id}`, or `nil` when a script broke it. |
| `on_save()` | Runs when `host.save.objects` saves this script's object; returns a table to save, or nil. See [Saving the objects in a level](#saving-the-objects-in-a-level). |
| `on_load(transform, properties, data, host)` | Runs at the start of the tick after `host.save.restore` with the table `on_save` returned. |
| `on_save_edited(slot, host)` | Runs once for a save slot whose file was changed outside the game. See [Noticing edited saves](#noticing-edited-saves). |

`on_late_update` is Unity's `LateUpdate`. In it, `Object.transform`,
`Object.world_transform` and `host.self` read the local poses that
`on_update`, coroutines, event listeners and script calls staged earlier in
the tick; later `on_late_update` writes are not seen until the next tick.
Physics queries still read the tick-start world. An error in it fails the
tick as an error in `on_update` does.

### Steps that can run again

`on_predict(state, input, dt, host)` moves one object by one tick. It gets
everything it needs and leaves everything it did in `state`, so the engine
can run it again with an earlier state and the same input. A game that
plays alone runs it once a tick.

```lua
return {
  properties = { speed = 3.0 },
  on_predict = function(state, input, dt, host)
    local down = state.grounded and 0 or -4 * dt
    local step = host.properties.speed * dt
    local moved = host.move(state, {input.move_x * step, down, input.move_z * step})
    state.grounded = moved and moved.grounded
  end,
}
```

- `state` starts as `{translation, rotation}`, the object's local position
  and rotation in radians, and keeps what the script adds. After the run
  the object's transform is `state.translation` and `state.rotation`. What
  else moves the object, such as another script's `set_transform`, is in
  the state before the next run.
- `input` has the tick's actions by ID, as an active control set and the
  processors leave them: a button is `{held, pressed, released}`, an axis a
  number and a 2D axis `{x, y}`. An unknown ID is an error. Axes are
  rounded to four decimals. Hold, Tap and Double Tap are not in it.
- `dt` is the tick's length, as in `on_update`.
- `host` has three things:
  - `host.move(state, {x, y, z})` moves the object's **Character
    Controller** from `state` by a distance in world units and writes
    `state.translation`. It returns `{translation, grounded, sliding}`,
    the distance it went, or `nil` without an enabled Character Controller.
  - `host.raycast(origin, direction, distance)` returns the nearest solid
    collider as `{object_id, distance, point, normal}`, or `nil`.
  - `host.properties` is a copy of the script's properties. An object,
    component or prefab reference in it is an error.

Moves and rays meet what stands still and what is Kinematic, other
characters included, where they are in this tick. They go through Dynamic
bodies, triggers and the object's own colliders. A run changes nothing in
the physics world: the character's body moves once, with the last run of
the tick, and `on_trigger_enter` and `on_collision_enter` run once.

A run starts from nothing but `state`. The script file is loaded anew for
each, so a local, a global or a `require`d module it changes is back to its
first value in the next run, and `on_update` in the same file has its own
locals. Whatever could not be repeated is an error that names it: every
other `host` function, such as `host.log cannot be used in on_predict`,
`host.self`, `math.random`, coroutines and a write to `host` or `input`. Two
things that differ between games are not refused: `tostring` of a table or
function, which gives its address, and the order in which `pairs` goes
through named fields. Let neither decide what goes into `state`. Read the
result in another callback with `host.net.state(object)`, and play its
sounds and effects there.

A `state` holds up to 32 numbers, Booleans and texts of up to 64 bytes, in
tables up to three deep counting itself, and up to 500 bytes of the script's
own fields as JSON. `state.translation` stays within 10,000 units and
`state.rotation` within 10,000 radians, as any transform. A table in it is a
list from 1 without gaps or has named fields. Numbers are rounded to 32 bits
after each run. One run has 50,000 Lua instructions, the loading of its
script included, and 32 moves and rays. An error or a limit fails the tick
as in `on_update`. Only the first enabled script with `on_predict` on an
object runs it; the Console names the object when there are more. At time
scale 0 and in a paused game it does not run.

With **Host Decides** on the object's Net Sync, a network session runs the
step in two games: at once in the one that controls the object, and on the
host with the same input. `dt` is then the fixed step whatever the time
scale. The controlling game runs up to its last 120 ticks again when the
host's answer differs, within about 1,000,000 instructions in all; past
that it waits for the next answer. From the moment another game controls
the object, an error or a limit in its step no longer fails the tick, on
the host or in the controlling game: it is written to the Console once and
the step is left out. The same holds for a step that would take the object,
or something below it, out of the world. See
[Let the host decide where a player is](guide/networking.md#let-the-host-decide-where-a-player-is).

### Catching an error

`pcall(f, ...)` calls `f` with the arguments after it, like Unity's `try`
and `catch`. It returns `true` and `f`'s results, or `false` and the
message as text, led by the file and line: `Assets/Spawner.lua:12: no
prefab`. It catches what a script raises: `error`, `assert`, a bad
argument to a host function and a failed `Script:call`. The tick goes on.

```lua
local ok, message = pcall(door.call, door, "open", host.self.name)
if not ok then host.warn(message) end
```

It never catches a limit. An instruction, time, memory or cancel breach
still fails the tick however the call is wrapped, also inside a coroutine
and through `coroutine.resume`. `pcall` undoes nothing: what the call
changed before it failed, such as a pose, a spawn or a Game Variable,
stays and commits with the tick. A `host.wait` or `coroutine.yield`
inside `pcall` fails the tick. `pcall` nests up to 32 deep. The debugger
does not stop at a caught error. There is no `xpcall`.

Contact callbacks receive an Object handle and deliver the previous physics step's contact changes before `on_update`. The physics step records up to 4,096 contact events. `host` is read-only and its functions are available during callbacks, including event listeners and scheduled coroutines. Files returning a legacy `update` member use the older script lifecycle.

Animation markers use normalized state time from `0` to `1`. They run before
`on_update` during fixed simulation. A held motion fires each marker once.
A looping motion fires markers every cycle, including the end before the next
start. Only the incoming state fires during a crossfade. In a blend tree, an
event with a clip selector fires when that clip has the greatest weight. An
exact tie selects the lower threshold. A start marker fires on the first
advance into a state. The runtime rejects a tick that crosses more than
4,096 markers.

In `on_collision_enter`, `contact.point` is a world-space point near the deepest
contact. `contact.normal` points from the other collider toward this one.
Both are 1-based three-number sequences. `contact.impulse` is the total
normal collision impulse for the collider pair during the step. Lua
callbacks that declare four parameters can continue to use the same signature.

Edit `transform` in place to stage a local pose. It has `translation`, `rotation`, and `scale`, each a 1-based sequence of three finite numbers. Translation and rotation axes must be in `[-10000, 10000]`, and scale axes in `[0.001, 1000]`. Rotations are fixed-axis X, then Y, then Z in radians. The runtime can reuse the callback's Transform table, so copy the values you need after the callback. Physics and animation may own parts of an object's pose. Stop restores the authored scene.

## Script properties

Return a `properties` table alongside your callbacks.

```lua
return {
    properties = {
        speed = 5.0,
        sprint = false,
        label = "Player",
        offset = {0, 1, 0},
        volume = { 0.8, min = 0, max = 1 },
        mode = { "walk", options = { "walk", "run", "fly" } },
        lines = { "Hello", "Mind the gap" },
        delays = { "number", 0.5, 1, 2 },
        stops = { "object" },
        target = "object",
        model = "asset",
        projectile = "prefab",
        room = "scene",
        hit = "sound",
    },
    on_start = function(transform, props, host)
        host.log(props.label)
        if props.target then host.log(props.target.name) end
        if props.projectile then host.spawn(props.projectile, transform) end
    end,
}
```

A number, Boolean, string, or three-number table declares the corresponding
type and default. A number followed by `min` and `max`, such as
`{ 0.8, min = 0, max = 1 }`, is a number with a range: the Inspector shows
a slider with the number field beside it, and neither goes outside the
range. `min` must be less than `max` and the default must lie between
them. A string followed by `options`, such as
`{ "walk", options = { "walk", "run" } }`, is a text choice shown as a
dropdown: 1 to 64 different, non-empty options, the default among them.
Lua receives a plain number or string. A saved number outside the range
reaches Lua clamped to it, and a saved text that is no longer an option
is ignored: Lua gets the default and the Inspector lists the text under
**Unused**. The scene file keeps the saved value until you edit the field.
Ranges and options are not allowed inside lists.
A table of one or more strings declares a list of text:
the Inspector shows a row per entry with Add Entry, Remove Entry, Move Up
and Move Down, and Lua receives an array of strings, up to 64 entries.
A table whose first entry is the word `"number"` declares a list of the
numbers after it: `{ "number", 0.5, 1, 2 }` has three entries and
`{ "number" }` is empty. Three bare numbers stay a vector, which is why a
list of numbers starts with the word. Lua receives an array of numbers,
with the same rows and the same 64-entry limit. The strings `"object"`, `"asset"`, `"prefab"`,
`"scene"` and `"sound"` declare empty references. A table holding one
of the words `"object"`, `"asset"`, `"prefab"` or `"scene"` alone, such
as `{ "object" }`, declares an empty list of that kind of reference, up
to 64 entries: each row has the same picker as a single reference. Lua
receives an array with one value per entry, as a single reference of
that kind gives, and `false` for an empty entry so the array keeps its
length. There are no lists of sounds: `{ "sound" }` stays a list of text. The Inspector shows literal fields in
declaration order and sorts keys constructed at runtime by name. Values
you change in the Inspector override the defaults for that attachment.
Removed or retyped declarations leave their saved values under **Unused**.
Lua receives the matching declared defaults and overrides on each callback.
Treat the properties table as input and use module locals for mutable state.

An assigned object becomes an Object handle. An assigned asset becomes
its stable ID string. An assigned prefab becomes a handle for `host.spawn`. An assigned scene
becomes a handle for `host.load_additive`.
An assigned sound becomes a table with `asset_id` and `gain`. To play it, call
`host.play_sound("hit")` with the property name. Empty references return
`nil`. Duplicate, paste and placing a prefab point object references and
the entries of object lists inside the copy at the copy's own objects.
A reference to an object that is later deleted keeps its ID: in Lua it
is a handle whose `id` and `name` are `nil`. Kinematic Sphere Sensor References remain available to
`host.sensor_crossing`.

### Curves

A table with a `curve` key declares a curve, like Unity's
`AnimationCurve`. Name a preset, or list 1 to 64 keys as
`{ time, value, ease }`:

```lua
properties = {
    fade = { curve = "ease_out" },
    jump = { curve = { { 0, 0, "ease_out" }, { 0.4, 2, "ease_in" }, { 1, 0 } } },
},
```

The presets `linear`, `ease_in`, `ease_out` and `ease_in_out` rise from
0 at time 0 to 1 at time 1; `constant` is 1 throughout. Key times must
rise from key to key and every number must be finite. A key's ease shapes
the stretch to the next key: `linear` (the default when left out),
`ease_in` (t²), `ease_out`, `smooth` (3t² − 2t³) or `step`, which holds the
value until the next key. Before the first key and after the last the
curve holds the end values. Any other key in the table, an unknown
preset or ease, or a bad key refuses the declaration with the property's
name. In the Inspector the row shows the curve's shape; clicking it opens
an editor for its keys. A saved value of another kind is ignored and the
declared curve applies.

| Member | Description |
| --- | --- |
| `Curve:evaluate(t)` | The value at time `t`, a number. |
| `Curve.duration` | The last key's time. Read only. |

A curve holds its own copy of the keys, so a script may keep it in a
module local. Editor script arguments cannot be curves; an editor script's
gizmos read a Script's curve as Play does.

### Groups

A table with a `group` key declares named fields that belong together,
like a `[Serializable]` class field in Unity or a struct property in
Unreal:

```lua
properties = {
    wave = { group = {
        count = { 3, min = 1, max = 10 },
        delay = 0.5,
        enemy = "prefab",
    } },
},
```

A group has 1 to 16 fields. Each is declared as a property is, with its
range, options, list or curve, but not another group. Lua reads
`properties.wave.count`; each field reads as it would on its own, so
`wave.enemy` is a prefab handle. The Inspector shows a foldout named after
the group with its fields in the order the file writes them, each drawn
as it would be on its own; each change is one Undo step.

The scene file stores the group as one property of type `group`, whose
value holds the saved fields. A field missing from the file takes its
declared default. A saved field the script no longer declares is not
read, and the next edit of the group drops it with a Console note. Until
then the file keeps it. MCP lists the fields in the group's row under
`fields` and sets one with the operation for its type and the name
`wave.count`; `null` resets that field. There are no lists of groups.
Editor script arguments cannot be groups.

### Inspector layout

A `layout` list beside `properties` sets how the Inspector shows them,
like Unity's `[Header]` and `[Tooltip]` or Unreal's categories and
`EditCondition`. Play does not read it.

```lua
layout = {
    { group = "Motion" },
    "speed",
    { "mode", tip = "How the walker travels." },
    { note = "Speeds are in metres per second." },
    { group = "Flying", open = false, show_if = { mode = "fly" } },
    { row = { "fly_height", "bob_height" } },
    { "label", read_only = true },
},
```

Rows are drawn in list order. A row is a property name, a table with the
name first and a `tip`, or a group heading, which owns the rows after it up
to the next heading. `read_only = true` beside the name shows the field
greyed out: the Inspector does not change it, while Lua, MCP and the scene
file still can. `{ label = "text" }` is a line of plain text and
`{ note = "text" }` a wrapped line of dimmed text, each 1 to 256 bytes
without control characters. `{ row = { "a", "b" } }` puts two or three
properties side by side, each a name or a `{ "name", tip = ..., read_only
= ... }` table; each field is still its own edit and **Undo** step. A
label, a note or a `row` may carry `show_if`, as a property row can. A heading folds; `open = false` starts it folded, and
folding it later is not saved. A tip is the property label's hover text.
`show_if` holds one pair: a declared Boolean, text or number property and
a value of the same kind. The row, or every row of the group, is drawn only
while that property has the value; a hidden field keeps its saved value and
the script still reads it. Properties the list leaves out follow in
declaration order outside any group.

A heading is 1 to 40 characters and a tip 1 to 256 bytes, neither with
control characters, and no property or heading appears twice. A condition
must be able to hold: inside the property's range or among its options.
A row cannot depend on itself, a row in a group with a condition cannot add
its own, and a group cannot hide the property its condition reads. A bad
layout hides nothing: the Inspector shows every property in declaration
order with one warning line naming the row, and MCP returns the same line
as `script_layout_warning`. MCP property rows add `group`, `tooltip`,
`show_if`, `shown` and `read_only` when the layout declares them.

A script is at most 1 MiB of UTF-8. The default Lua limits are a 256 MiB heap, 2 million instructions per binding and 50 million per tick. The environment exposes `math`, `table`, `string` and `coroutine` subsets, the [`vec3` and `euler`](#vector-and-rotation-maths) libraries and the globals `pairs`, `ipairs`, `next`, `select`, `tonumber`, `tostring`, `type`, `assert`, `error` and [`pcall`](#catching-an-error).

## Project modules and random numbers

`require("Scripts/util")` loads `Assets/Scripts/util.lua`. Paths are
case-sensitive, relative to **Assets**, and omit the extension. Each module
runs once per Play session and its return value is shared between callers.
A module with no return value is cached as `true`. Cyclic imports report
the files in the cycle. Saving a module reloads it and the scripts that
depend on it, directly or through other modules. Build includes project
Lua modules in the exported game.

`math.random()` returns a number in `[0, 1)`. `math.random(n)` returns
an integer from 1 through `n`, and `math.random(m, n)` returns an integer
from `m` through `n`, inclusive. `math.randomseed(seed [, second_seed])`
sets the shared Play random sequence explicitly. Play starts with the same
seed on each run. Use `host.randomize()` when you want an operating-system
seed.

## Vector and rotation maths

Every script and module has two read-only libraries, `vec3` and `euler`,
without `require`. They take the plain tables scripts already use, a
1-based table of three finite numbers, and return a new table of the same
shape, so a result can go straight into `transform` or any host call.
They never change their arguments.

```lua
on_update = function(transform, props, dt, host)
    local target = props.target.transform.translation
    transform.translation = vec3.move_towards(transform.translation, target, props.speed * dt)
    transform.rotation = euler.look(vec3.sub(target, transform.translation))
end,
```

A rotation is the transform's own `rotation`: radians about the fixed X
axis, then Y, then Z, the same conversion the engine uses for every
transform. The engine is right-handed with Y up. An object's forward is
`-Z`, its right `+X` and its up `+Y`, as for cameras, lights and vehicles.
Angles are radians; use `math.deg` and `math.rad` to convert. A rotation
result has each angle in `[-pi, pi]`; two different results can describe
the same orientation.

An argument that is not a table of three finite numbers, or a number
that is not finite, raises an error naming the call and the argument,
such as `vec3.add: argument 2 (b) needs a table of three finite numbers`.
Each call is one native function: it costs one instruction of the
instruction budget. If a script assigns its own global `vec3` or `euler`,
its own value wins in that script; other scripts keep the library.

| Signature | Description |
| --- | --- |
| `vec3.add(a, b)` | Returns `a + b`. |
| `vec3.sub(a, b)` | Returns `a - b`. |
| `vec3.scale(v, s)` | Returns `v` multiplied by the number `s`. |
| `vec3.dot(a, b)` | Returns the dot product, a number. |
| `vec3.cross(a, b)` | Returns the cross product. `vec3.cross({1, 0, 0}, {0, 1, 0})` is `{0, 0, 1}`. |
| `vec3.length(v)` | Returns the length of `v`. |
| `vec3.distance(a, b)` | Returns the distance between two points. |
| `vec3.normalize(v)` | Returns `v` scaled to length 1. A zero vector returns `{0, 0, 0}`. |
| `vec3.lerp(a, b, t)` | Returns the point `t` of the way from `a` to `b`. `t` is clamped to `[0, 1]`. |
| `vec3.move_towards(current, target, max_distance)` | Returns `current` moved at most `max_distance` towards `target`, without passing it. |
| `vec3.angle(a, b)` | Returns the angle between two directions in radians, from `0` to `pi`. A zero vector gives `0`. |
| `vec3.project(v, onto)` | Returns the part of `v` along `onto`. A zero `onto` returns `{0, 0, 0}`. |
| `vec3.reflect(v, normal)` | Returns `v` reflected off a surface with this normal. The normal need not have length 1; a zero normal returns `v`. |
| `euler.rotate(rotation, v)` | Returns `v` turned by `rotation`. |
| `euler.forward(rotation)` | Returns the forward direction, `-Z`, of an object with this rotation. |
| `euler.right(rotation)` | Returns the right direction, `+X`, of an object with this rotation. |
| `euler.up(rotation)` | Returns the up direction, `+Y`, of an object with this rotation. |
| `euler.look(direction [, up])` | Returns a rotation whose forward is `direction` and whose up is as close to `up` as it can be. `up` defaults to `{0, 1, 0}`. Looking straight along `up`, the up comes from `+Z`. A zero direction returns `{0, 0, 0}`. |
| `euler.between(from, to)` | Returns the rotation that turns direction `from` onto direction `to` by the shortest arc. A zero vector returns `{0, 0, 0}`. |
| `euler.angle(a, b)` | Returns the angle between two rotations in radians, from `0` to `pi`. |
| `euler.slerp(a, b, t)` | Returns the rotation `t` of the way from `a` to `b` along the shortest arc. `t` is clamped to `[0, 1]`. |

## Completion files for a code editor

**Assets → Create → Lua Completion Files** writes `.luarc.json` and
`rot-lua-api.lua` in the project folder. A Lua language server in your code
editor reads them to complete and check the functions on this page. The
annotations are made from this page's signature rows when the files are
written, so write them again after updating Rot. To have a callback's
arguments typed, put the table in a local first:
`---@type RotScript` on its own line, then `local script = { ... }` and
`return script`.

The editor marks both files as its own. It replaces its own files without
asking and asks before it replaces a file it did not write. Builds and asset
packages never include them. `.luarc.json` sets Lua 5.4, the closest version a
language server knows, and turns off the libraries a Script cannot use, such as
`io` and `os`.

## Host API

### Input, objects and audio

The editor steps for actions, bindings and rebinding are on the
[Set up input](guide/input.md) page.

| Signature | Behavior and limits |
| --- | --- |
| `host.ui` | Read-only namespace for Canvas focus and menus. |
| `host.self` | The current script's owner as an Object handle. |
| `host.button(id)` | Returns `{held, pressed, released, triggered, progress}` from the current input frame. Requires an existing Button action ID. `triggered` is true for one tick: at the press for a plain button; for a Hold once it has been held for its time; for a Tap at a release within its time; for a Double Tap at a second press within its time of the first. `progress` runs from 0 to 1 while a Hold is held and is 0 otherwise. Interaction times count real ticks, so a Hold completes at time scale 0. A button whose hold is dropped without a release (Pause, focus loss, its control set turned off) never triggers. `held`, `pressed` and `released` are the same with or without an interaction. |
| `host.axis(id)` | Returns a number for an existing 1D Axis action. Keys contribute `-1`, `0` or `1`. The gamepad value after its dead zone adds to the keys and the sum is clamped to `[-1, 1]`. A mouse source then adds its accumulated movement or scroll times its sensitivity. Mouse deltas are consumed once per tick. The action's Invert and Scale then apply to the whole value, and its own Dead Zone, when set, replaces the project's. |
| `host.axis2d(id)` | Returns two numbers `x, y` for an existing 2D Axis action, with x to the right and y up. Held direction keys give a direction of length 1, so a diagonal is as long as a straight push. A stick has the project's dead zone applied as a circle. Keys and the stick together are never longer than 1. With Mouse Motion on, the mouse's movement this tick times the sensitivity is then added. Invert X, Invert Y and Scale then apply to the result, and the action's own Dead Zone, when set, replaces the project's. |
| `host.disable_control_set(name)` | Turns off every action whose control set is `name` from the next tick: they read as at rest, with no release. Actions in no set are never affected. An unknown name raises an error that lists the scene's sets. Only during a tick. |
| `host.enable_control_set(name)` | Turns the set back on from the next tick. A button already held stays at rest until it is released, so turning a set on never makes a press. |
| `host.use_only_control_set(name)` | Turns this set on and every other set off, from the next tick. |
| `host.control_set_enabled(name)` | Returns whether the set is on, including changes made earlier in this tick. Every scene starts, and Reset restarts, with all sets on. |
| `host.gamepad_rumble(low, high, seconds)` | Asks the first controller to rumble once the tick commits: `low` and `high` are the strong (low-frequency) and weak (high-frequency) motor strengths from 0 to 1, `seconds` from 0 to 5; 0 seconds stops. Out-of-range values raise an error. Without a controller that rumbles nothing happens. Rumble stops at Pause, Stop, Reset, a scene change, a loss of window focus and when the controller goes away. Scripts cannot read it back, and headless runs and replays never rumble. The editor's Play view does not rumble; built games and `rot-player` windows do. Set `ROT_GAMEPAD_RUMBLE=off` to turn it off. |
| `host.gamepad_rumble_stop()` | Stops the rumble once the tick commits. |
| `host.key_down(name)` | Returns `true` while the key is held, whether or not an action binds it. `name` is a key ID such as `"w"`, `"space"`, `"arrow_up"` or `"left_shift"`; an unknown name raises an error. Keys typed into a focused game Input Field are not seen. Ctrl and Alt are seen only when an action in the scene binds that key; otherwise they stay with shortcuts. |
| `host.key_pressed(name)` | Returns `true` in the tick the key went down. A tap shorter than a tick reports both pressed and released with the key not held. |
| `host.key_released(name)` | Returns `true` in the tick the key went up. A key held across a scene change or a loss of window focus reports no release. |
| `host.gamepad_connected()` | Returns whether a gamepad is connected. Play Checks and other device-free runs return false. |
| `host.input_device([slot])` | Returns the device the player last used: `"keyboard"` for the keyboard and mouse, `"gamepad"` or `"touch"`. With a gamepad slot from 1 to 4 it returns `"gamepad"` while a pad holds that slot and `nil` while none does. See [Device in use](#device-in-use). |
| `host.gamepad_count()` | Returns how many gamepad slots hold a pad, from 0 to 4. A run with no device returns 0; recorded input and Play Checks return what was recorded. |
| `host.gamepad(n)` | Returns the Gamepad for slot `n`, from 1 to 4; any other value raises an error that names the range. A pad takes the lowest free slot when it connects and keeps it until it disconnects, so player 2 stays player 2 when player 1's pad leaves. Use it for a game with several players on one machine: `host.button` and the other existing calls read the keyboard, the mouse and the first pad only. A handle reads the current tick whenever it is used. |
| `host.bindings(action)` | Returns the active source IDs in a 1-based array. Examples include `key:space`, `negative:a`, `mouse:x`, and `gamepad:south`. Authored Button slots start with keys, mouse buttons, then gamepad buttons. Axis slots start with negative keys, then positive keys, the mouse axis, and the gamepad axis. |
| `host.binding_names(action)` | Returns a display name for each slot of `host.bindings(action)`, in the same order, such as `Space`, `Left Mouse`, `Mouse X` or `Gamepad South`. English only. An unknown action raises an error. |
| `host.binding_prompt(action [, slot])` | Returns what to call the action's control on the device in use, such as `Space` or `South`, after rebinding. With a gamepad slot from 1 to 4 it returns the gamepad's. `nil` when nothing is bound; an unknown action raises an error. See [Prompt names](#prompt-names). |
| `host.capture_binding(action, slot)` | Arms capture for a 1-based source slot. Use the next slot after the current array to add a source. Buttons accept a key, mouse button, or gamepad button. Axes accept a key, mouse motion or wheel, or gamepad axis. A new axis key uses the original slot's direction when replacing a key and otherwise contributes in the positive direction. Escape, Tab, and F11 are reserved. |
| `host.reset_bindings()` | Restores the authored map and cancels any ongoing capture for the current Play session. |
| `host.mouse_position()` | Returns four numbers `x, y, u, v` measured from the top left of the Game content. `x, y` are pixels and `u, v` are normalized to `0..1`. Returns `nil` when no in-view position is available, including neutral or supplied input. While locked, the last in-view position is held. |
| `host.screen()` | Returns `{width, height, safe}` in pixels: the size of the Game view and the edges of its safe area, or `nil` when no window shows the game. See [Screen and safe area](#screen-and-safe-area). |
| `host.touches()` | Returns the fingers on a touch screen this tick as a 1-based array ordered by `id`, empty when there are none. At most 10. See [Touch](#touch). |
| `host.set_cursor_locked(locked)` | Requests a cursor grab while the Game view owns input. Mouse X and Y use raw motion while grabbed. Escape releases input and the native grab. |
| `host.set_cursor_visible(visible)` | Shows or hides the cursor while Game owns input. The host restores visibility when you release input. |
| `host.active_camera()` | Returns the current Camera handle from the committed game state, or `nil` when no enabled camera is available. The destination is active during a blend. Compare Camera handles with `==`. |
| `host.set_active_camera(camera [, { blend = seconds }])` | Raises an enabled gameplay Camera in this Play session above the others. Independent viewports and render texture cameras are unavailable to this operation. `blend` is a finite non-negative number of seconds. Omit it or pass `0` for a cut. |
| `host.find(id_or_name)` | Finds an exact object ID first, then the first exact, case-sensitive name in scene order. Returns an Object or `nil`. Input IDs and lookup strings are limited to 128 UTF-8 bytes. |
| `host.find_all(name)` | Returns all exact, case-sensitive object name matches in scene order as a 1-based array. |
| `host.find_with_tag(tag)` | Returns the first exact tag match in scene order or `nil`. |
| `host.find_all_with_tag(tag)` | Returns every exact tag match in scene order as a 1-based array. |
| `host.time()` | Scaled simulation seconds since Play started. This clock continues across scene changes. |
| `host.frame()` | The current simulation tick, starting at zero during Play initialization. |
| `host.log_path()` | The built game's log file as a string, or `nil` in editor Play and in runs without a log. See [Find the log of a built game](guide/play-and-build.md#find-the-log-of-a-built-game). |
| `host.dt()` | The tick length in seconds multiplied by time scale. |
| `host.randomize()` | Seeds the shared Lua random sequence from the operating system. |
| `host.spawn(template_or_prefab, pose [, parent])` | Queues a prefab asset instance or a clone of an authored object at the given local pose. Returns the pending root handle. The optional parent can be a live or pending object. |
| `host.destroy(object)` | Queues removal of a live or pending object and its descendants. Authored objects return on the next Play session. |
| `host.play_sound(cue_name)` | Queues an assigned Sound Cue by its property name. Available to scripts with sound cues. Names are at most 128 UTF-8 bytes and the queue accepts up to 64 requests per step. Positional cues use an enabled Audio Listener or an active Transform Game Camera. |
| `host.play_sound_at(cue_name, position, volume?)` | Stages the cue's clip at a fixed world position `{x, y, z}`. Volume multiplies the Sound Cue gain and defaults to 1. The current listener hears logarithmic falloff between 1 and 50 scene units. |

Spawned objects become readable after the tick commits. Prefab instances
retain their hierarchy, tags, components, and internal references. An active
prefab script runs `on_enable` and `on_start` before its first update.
Build includes prefab assets reached through Script properties, along with
their required meshes, textures, scripts, animation clips and sound cues.
Each included scene also builds from the current source of its placed
prefabs and retains their local overrides.
Authored object templates support Mesh Renderer, Light, Collider, Rigid
Body and Skin. The queue and live spawned population each allow 100,000
combined object and component rows.

An accepted capture emits `binding_changed` with `{action, slot, source}`.
Register for it with `host.on("binding_changed", callback)`. The capture
input itself doesn't activate the newly bound action. Escape cancels
capture and releases Game input. Accepted rebindings persist in save data
and are restored for actions that still match their authored definitions.
`host.reset_bindings()` restores and saves the authored controls.

### Device in use

`host.input_device()` starts as `"keyboard"` and follows the player:

| To select | The player |
| --- | --- |
| `"keyboard"` | Presses any key or mouse button, moves the mouse 24 pixels or more from where it was within 30 ticks, or turns the wheel half a notch or more. |
| `"gamepad"` | Presses any button of the first pad, or pushes a stick or trigger past the project's Gamepad Dead Zone, or past 0.15 when the dead zone is smaller. |
| `"touch"` | Puts a finger on a touch screen, or moves one. |

A key or button counts whether an Input Action uses it or not, and also when
a Canvas menu took it. Connecting a pad, letting go of a control, a drifting
stick inside the dead zone and a bumped mouse change nothing. Sticks are
measured as a circle. The device stays across scene changes, and stays
`"gamepad"` when the pad disconnects until the keyboard or mouse is used.

The device is that of the main player, who has the keyboard, the mouse, the
touch screen and the first pad, as `host.button` does. In a game for several pads,
`host.input_device(slot)` is the device of the player in that slot, which can
only be a gamepad.

```lua
return {
  on_input_device_changed = function(transform, properties, device, host)
    host.log("Now using the " .. device)
  end,
}
```

The device is part of each tick's input. While it is a gamepad the frame
carries `"$device": {"type": "device", "device": "gamepad"}`, and `"touch"`
for a finger, which recordings and Play Checks keep; a frame without the entry
means `"keyboard"`. In a network game each player's own game has its own device.

### Prompt names

`host.binding_prompt(action)` names the action's first source on the device
in use, and changes when the player rebinds it. When the action has no source
on that device, it names the other device's. While the device is `"touch"` it
names the keyboard's and mouse's. An axis on keys names the first
key of each direction, such as `A/D` or `W/A/S/D`; an axis on a gamepad names
its stick or trigger, such as `Left Stick`.

A gamepad's names come from **Gamepad Labels** in **Edit → Project Settings… →
Input Actions**. Rot does not detect the make of a gamepad.

| Position | Neutral | Xbox | PlayStation | Nintendo |
| --- | --- | --- | --- | --- |
| Lower face button | South | A | Cross | B |
| Right face button | East | B | Circle | A |
| Left face button | West | X | Square | Y |
| Upper face button | North | Y | Triangle | X |
| Shoulders | Left Shoulder, Right Shoulder | LB, RB | L1, R1 | L, R |
| Triggers | Left Trigger, Right Trigger | LT, RT | L2, R2 | ZL, ZR |
| Stick clicks | Left Stick Click, Right Stick Click | LS, RS | L3, R3 | Left Stick Click, Right Stick Click |
| Start | Start | Menu | Options | Plus |
| Select | Select | View | Create | Minus |

The D-pad and sticks have the same names in every set. The names are English.
A project's string table can replace any of them: the key is `input.` and the
source's ID with a dot, such as `input.key.space`, `input.mouse.left`,
`input.gamepad.south`, `input.gamepad.left_trigger` or `input.stick.left`.
A string in the table is used for every label set.

A Text shows a prompt with no script: `Press {action:jump} to jump`, in its
own text, a `set_text` or a Localization Key's string. The place is `{action:`,
an Input Action's ID and `}`, with no spaces. It is filled when the Text is
drawn, so it changes in the frame the device changes or a rebinding is
accepted. On a **Rich Text** a name's `<` and `&` are drawn, not read as tags.
A place that names no action, or an action with nothing bound, shows as
written. `\{action:jump\}` shows the place itself. `host.locale.format` and
a value given with `set_values` never fill one: `format` returns the place as
written, for the Text that shows its result to fill.

### Screen and safe area

`host.screen()` returns one table:

| Field | Value |
| --- | --- |
| `width`, `height` | The size of the Game view in pixels. In a built game, the window's. |
| `safe` | `{left, top, right, bottom}`: where the part begins and ends that a phone's notch and system bars leave free, in pixels from the top left. |

```lua
local screen = host.screen()
if screen then
  local room = screen.safe.right - screen.safe.left
end
```

On a desktop the safe area is the whole window: `left` and `top` are 0, `right`
is `width` and `bottom` is `height`. Only a phone size in the editor's Game view
gives other edges today. The pixels are the whole screen's, so with split screen
or a camera with a fixed aspect ratio they are not those of
`host.mouse_position()`, which counts from the main view. It is `nil` in a Play
Check and on a server, so a replay does not depend on it.

A Canvas with **Safe Area** on keeps clear by itself; see
[Build game UI](guide/ui.md#keep-clear-of-a-phones-notch).

### Touch

`host.touches()` returns one table for each finger:

| Field | Value |
| --- | --- |
| `id` | 1 to 10: the lowest number no other finger has when it goes down. It stays the same until the finger is gone, and may then be given to the next one. |
| `phase` | `"began"` on the finger's first tick, `"moved"` on every tick it stays down, moving or not, then `"ended"` when it is lifted or `"cancelled"` when it is taken away. |
| `x`, `y` | Pixels from the top left of the Game content, as `host.mouse_position()` gives them. A finger can slide past the edge, so they can be below 0 or past the size. |
| `nx`, `ny` | The same place from 0 to 1. |
| `dx`, `dy` | Pixels moved since the last tick. `"began"` has 0. |
| `ui` | The finger went down on a Canvas control. It stays `true` while the finger is down. |
| `mouse` | The finger is also the mouse. |

```lua
return {
  on_update = function(transform, properties, dt, host)
    for _, touch in ipairs(host.touches()) do
      if touch.phase == "began" and not touch.ui then
        host.log("Finger " .. touch.id .. " at " .. touch.x .. ", " .. touch.y)
      end
    end
  end,
}
```

A script can rely on these:

- `"moved"` and `"ended"` are only given for a finger that was `"began"`, and
  every finger that was `"began"` is `"ended"` or `"cancelled"` once.
- A tap shorter than a tick is `"began"` on one tick and `"ended"` on the next.
- The `dx` and `dy` of a finger add up to the whole way it went.
- A finger is `"cancelled"` when the window loses the focus, the game pauses,
  or the system takes it over. It says nothing more, even when it is still on
  the screen. After a scene change, scripts may read `"cancelled"` for a finger
  the last scene had.
- A finger that goes down beside the picture, or an eleventh finger, is not
  given at all.

**The first finger and the mouse.** The first finger down is also the mouse:
`host.mouse_position()` follows it, a Mouse axis reads its movement, and it
holds the left button. Its table has `mouse = true`, so a script that reads
both can skip one. A later finger never becomes the mouse, also when the first
is lifted. Turn off **Edit → Project Settings… → Input Actions → Touch as
Mouse** to keep touch and the mouse apart.

**Fingers on a Canvas.** A finger on a Button, Slider or any other control
works it as the mouse does, whichever finger it is, one at a time. It is given
with `ui = true` and is never the mouse, so it does not press an Input Action
as well.

Each tick's frame carries the fingers under `$touches`, which recordings and
Play Checks keep:
`{"$touches":{"type":"touches","touches":[{"id":1,"phase":"began","x":40,"y":60,"nx":0.1,"ny":0.2}]}}`.
A frame without a finger has no such entry. With split screen, places are
measured in the main view, as the mouse is, and a finger in another view is
not given. `host.touches()` is empty in a Canvas event between two ticks.

### Several gamepads

`host.gamepad(n)` returns one of four gamepad slots. Each slot reads every
Input Action from its own pad's buttons, axes and sticks: keys and the
mouse never reach a slot. The project's and the action's dead zone,
Invert and Scale, control sets, and Hold, Tap and Double Tap apply as they
do for `host.button`, and each slot waits on its own Hold and Tap. An empty
slot reads every action at rest. Bindings are shared by every pad.

| Signature | Behavior and limits |
| --- | --- |
| `Gamepad.slot` | The slot number, from 1 to 4. |
| `Gamepad.connected` | Whether a pad holds the slot this tick. |
| `Gamepad.changed` | True on the tick a pad connects to or disconnects from the slot, including the first tick of a scene for a pad already connected. |
| `Gamepad:button(id)` | The same table as `host.button(id)`, from this pad alone. |
| `Gamepad:axis(id)` | The same number as `host.axis(id)`, from this pad's axis alone. |
| `Gamepad:axis2d(id)` | The same `x, y` as `host.axis2d(id)`, from this pad's stick alone. |

```lua
return {
  on_update = function(transform, properties, dt, host)
    local pad = host.gamepad(2)
    if pad.connected then
      local x, y = pad:axis2d("move")
      transform.translation[1] = transform.translation[1] + x * 4 * dt
      transform.translation[3] = transform.translation[3] - y * 4 * dt
    end
  end,
}
```

Recorded input and Play Checks keep each slot under a `$pads` frame entry,
so a run with two players replays the same.

### Scenes and time scale

Set **Scenes in Build** in Project Settings. Its first scene opens on launch.
Use a scene name or filename to load another listed scene. The current
callback and tick finish first. The editor prepares and switches the running
game while the authored scene stays open. A full Stop and new Play starts a
fresh session.

| Signature | Behavior and limits |
| --- | --- |
| `host.load_additive(scene [, pose [, parent]])` | Queues the objects of the saved scene a `"scene"` property names, under one new root object named after the file, and returns that pending root. The pose defaults to the origin. The same scene can be loaded more than once; `host.destroy(root)` unloads it. The running scene keeps its own sky, lighting, camera choice, gravity and input; the loaded scene's are ignored. The scene and its assets are packed with the scene that refers to it, so loading is not streaming; for that see [World Parts](#world-parts). A loaded scene cannot hold an Application script or Net Sync. Its UI Canvas is drawn and takes clicks while it is loaded, and its Timeline plays on that copy's own objects; both go when the root is destroyed. A cut to one of its own cameras takes the view from the gameplay camera until the scene is unloaded. |
| `host.load_scene(name)` | Stages a scene load. Exact file paths are accepted. An unknown or ambiguous name errors with the configured names and files. |
| `host.reload_scene()` | Stages a fresh copy of the running scene, keeping session time scale, audio mixer settings and globals. |
| `host.load_scene_async(name [, options])` | Starts loading a listed scene, named as for `host.load_scene`, while the running scene keeps playing. With `{activate = false}` the game waits on a ready scene until `host.activate_scene()`. One load at a time: a second call warns and is ignored. `host.load_scene`, `host.reload_scene`, `host.quit` or a network load replace it. See [Loading screens](#loading-screens). |
| `host.scene_load_progress()` | Returns the load's progress from 0 to 1 as of the start of this tick: stages done out of six, and 1 only when the scene is ready. 0 without a load. |
| `host.scene_load_ready()` | Returns `true` when the load began this tick ready. |
| `host.activate_scene()` | Lets the load switch once it is ready, at the end of the first tick that begins ready, or at the end of this tick when it is ready now. Warns and does nothing without a load. |
| `host.audio` | Read-only access to the Play session mixer. |
| `host.locale` | Read-only namespace for the game's languages and strings. See [Localization](#localization). |
| `host.save` | Read-only namespace for persistent game save slots. |
| `host.net` | Read-only namespace for hosting, joining and messages between running games. See [Networking](#networking). |
| `host.quality` | Read-only namespace for the player's graphics quality. See [Graphics quality](#graphics-quality). |
| `host.window` | Read-only namespace for the game window's mode, size and vertical sync. See [Window and resolution](#window-and-resolution). |
| `host.post` | Read-only namespace for the scene's post-processing while the game runs. See [Post-processing](#post-processing). |
| `host.ai` | Read-only namespace for making noises Behavior Trees hear. See [Noises for Behavior Trees](#noises-for-behavior-trees). |
| `host.wind` | Read-only namespace for the scene's Wind while the game runs. See [Wind](#wind). |
| `host.shader` | Read-only namespace for the project's Shader Values, which every material shader can read. See [Shader Values](#shader-values). |
| `host.debug` | Read-only namespace for drawing lines, shapes and labels to see what a script is doing. See [Debug drawing](#debug-drawing). |
| `host.profile` | Read-only namespace for naming a stretch of script time in the Profiler. See [Profile markers](#profile-markers). |
| `host.commands` | Read-only namespace for commands typed into the running game. See [Typed commands](#typed-commands). |
| `host.globals` | A shared Lua table for this Play session. Its values survive scene loads. Store plain nested tables, finite numbers, strings, or booleans with number, string, or Boolean keys. |
| `host.vars` | Read-only namespace for the project's Game Variables, shared with Visual Scripts. See [Game Variables](#game-variables). |
| `host.set_time_scale(scale)` | Stages a finite, nonnegative value. A value of 1 is normal. A value of 0 freezes updates, physics and animation while Canvas input and unscaled waits still run. |
| `host.time_scale()` | Returns the committed time scale. A new value applies from the next tick. |
| `host.set_shake_scale(scale)` | Stages the player's camera shake setting, a number from 0 to 1 that multiplies every `Camera:shake`; 0 turns shake off. It is saved with the player's other settings and applies from the next tick. Other values raise an error. |
| `host.shake_scale()` | Returns the camera shake setting, counting a value set earlier in this callback. It starts at 1 or the saved choice. |
| `host.unscaled_dt()` | Returns the real fixed tick length in seconds regardless of scale. |
| `host.quit()` | Stages closing the standalone game or stopping editor Play. |

Scene requests and changes to time scale, the audio mixer and globals commit together
at the end of a successful callback pass. The final load or reload in that
pass wins. Quit takes priority. Object handles and coroutines belong to
their scene. Keep shared scores and other plain data in `host.globals`.
A global table can have up to 65,536 total entries and 8 MiB of string data.

### World Parts

A **World Part** component brings a scene when the active camera, or the
object in **Measure From**, is near its box, and takes it away when far. No
script is needed, and there is no `host` call for it: `Object:set_enabled(false)`
on its object takes the scene away and `true` lets it come again.

- **When.** The tick that finds the part nearer than Load Distance begins to
  make it ready on another thread; 60 ticks later it is placed, all at once.
  That tick waits if the part is not ready, so the same input gives the same
  ticks on every machine and in a Play Check. A part the camera is already
  inside is placed in the next tick, and all near parts are there before a
  scene's first tick. At most one waiting part is placed in a tick.
- **Scripts.** A part's `on_start` runs on the tick after it was placed, when
  all of its objects can be found. When it leaves, `on_disable` and
  `on_destroy` run as for `host.destroy`.
- **Where.** The scene's objects are children of one new object, itself a
  child of the World Part's object. They have the same IDs each time.
- **An object moved away** from its part, or spawned below an object of it,
  still leaves with it. One marked with `host.keep` or **Keep Across
  Scenes** stays, as an object at the top, and its part comes back without
  another. What a part's scripts spawned at the top stays too.
- **What is kept.** A part that left starts again as its scene file has it.
  Only objects in the last `host.save.objects` or `host.save.restore` come
  back as that save has them: see
  [Saving the objects in a level](#saving-the-objects-in-a-level).
- **Assets.** A component a script adds can name the mesh, picture, sound or
  material of a part only while that part is in the game, in Play as in a
  build. The component keeps what it named when the part leaves.
- **Problems.** A part that cannot be placed is named once in the Console,
  the game goes on without it, and it is tried again after it was out of
  reach. The other parts of the same tick come all the same.
- **Limit.** Objects of parts and their components count toward the 100,000
  spawned rows that `host.spawn` shares. A part that would go over is left
  out.
- **Network games.** Each game brings parts by its own active camera, or its
  own object in **Measure From**. A host does not bring the part a client
  walks into, so the client's player has no ground in the host's world. A
  dedicated server measures from its scene's camera, and split screen counts
  one camera. In a session, keep the ground and walls that synced objects
  touch in the scene itself.

A part's scene has the limits of `host.load_additive`: no Application script
and no Net Sync, and the running scene keeps its own sky, lighting and
gravity.

### Assets by address

`host.assets` loads a prefab, mesh, texture, material, sound or Animation Clip
that has an [address](guide/assets.md#give-an-asset-an-address), while the game
runs, and lets it go again. A scene that does not name the asset does not hold
its files until a script asks.

| Call or field | Notes |
| --- | --- |
| `host.assets` | Read-only namespace for assets with an address. |
| `host.assets.load(address, done [, options])` | Starts to load the asset and returns an `Asset` handle. `done(asset, problem)` runs once: with the handle, or with `nil` and a text when the address is on no asset or a file is damaged. It runs 30 ticks after this one, or the number in `{ticks = n}`, 1 to 36,000. An asset that is loaded already, or an address nobody has, is answered on the next tick. `done` runs as a coroutine, so it can call `host.wait`. |
| `host.assets.list([prefix])` | The addresses that begin with `prefix`, in order, or all of them. Ignores case. |
| `Asset.address` | The address the script asked for. |
| `Asset.kind` | `"prefab"`, `"mesh"`, `"texture"`, `"material"`, `"sound"` or `"clip"`; `nil` when no asset has the address. |
| `Asset.ready` | `true` from the tick `done` runs until the handle is released. |
| `Asset.id` | The asset ID while ready, for a component field or a call that takes one, such as `MeshRenderer:set_material`; otherwise `nil`. |
| `Asset.prefab` | For a prefab, what `host.spawn` takes, while ready; otherwise `nil`. |
| `Asset:release()` | Lets go. A second call does nothing. When `done` has not run yet, it does not run. |
| `Asset:keep()` | Holds the asset through the next scene change too, until this handle is released. |

```lua
local ogre

host.assets.load("enemies/ogre", function(asset, problem)
    if problem then return host.log(problem) end
    ogre = asset
    host.spawn(asset.prefab, {
        translation = { 4, 0, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 },
    })
end)

-- Later, when no more will come:
ogre:release()
```

- **When.** The files are read and decoded on another thread. When the tick for
  `done` comes and they are not ready, that tick waits. So recorded input and a
  Play Check give the same result whatever the speed of the disk. Give a large
  asset more ticks if the game stands still for a moment.
  Loads that are due on one tick are answered in the order they were asked for.
- **How long.** An asset stays while a handle holds it. After the last release
  its files stay while an object of the scene uses them, and leave memory at
  most 15 ticks after the last one went. An object uses what it draws and
  plays, and also what it can place: the prefabs and scenes its scripts name in
  properties, the scene of a World Part and the pieces of a Breakable. So an
  ogre that throws rocks keeps the rock's files as long as it lives. Two loads
  of one address read it once and have a handle each, and each needs its own
  release.
- **Scenes.** A scene that ends releases its handles. `Asset:keep()` holds an
  asset for the next scene, where a load of its address is answered on the next
  tick. It goes with the scene after that unless it was loaded and kept again.
  An object kept with `host.keep` takes its own files along.
- **A script that goes** before its `done` ran lets go of that load. One that
  goes later leaves the asset to the scene, so release it in `on_destroy` if
  nothing else needs it.
- **Saves.** `host.save.objects` holds the prefab, not its address. A restore
  places the object also when nothing has loaded its prefab; its files are read
  in that tick. The same goes for an object another player spawned.
- **Before it is loaded** a script cannot name the asset in a component or in
  `set_material`; the error says so, in Play as in a build. What a living
  object has can be named, also after the release.
- **Languages.** The pictures and sounds that other languages use instead come
  and go with the asset.
- **Limit.** A scene can hold 4,096 handles. A load over that is an error at the
  call.

### Loading screens

`host.load_scene_async` is Unity's `LoadSceneAsync` with
`allowSceneActivation`: the running scene keeps ticking, drawing and taking
Canvas input while the next scene is prepared, so a Canvas can show a
progress bar with `UiImage:set_fill(host.scene_load_progress())`. The switch
is an ordinary scene load: kept objects, `host.globals` and the rest of the
session are taken as they are at the switch tick, not when the load began.

Progress counts six stages (the scene file, meshes, textures, sounds,
animation clips and preparing the scene), not bytes. A standalone game
prepares the scene on another thread and reports each stage as it finishes,
so when the switch comes depends on the machine. Editor Play, headless runs
and Play Checks count one stage per tick, so the scene is ready six ticks
after the call and a run switches on the same tick every time. A load asked
for in `on_start` counts startup as tick 0. A paused game (`host.ui.pause`)
holds the load; at time scale 0 it still counts, though `on_update` does
not run. With `activate = false`, keep a script that calls
`host.activate_scene()`: without one the game waits on the ready scene.

### Keeping objects across a scene change

A kept object, with its children and components, goes into the next scene
`host.load_scene`, `host.reload_scene` or a Visual Script **Load Scene**
starts, like Unity's `DontDestroyOnLoad`. Use it for a score keeper or a
player character that carries from one level to the next. The **Keep
Across Scenes** component marks an object from the start. A scene the
session host chooses in a network session and a Start Transition do not
carry kept objects.

| Signature | Behavior |
| --- | --- |
| `host.keep(object)` | Marks an Object handle from this session, and its children, to carry into the next scene. Applies with the tick; `host.is_kept` counts it at once. Logs a warning when the object could not leave its scene. |
| `host.release(object)` | Removes the mark. A child of a kept object goes with its parent; release the parent to leave both. |
| `host.is_kept(object)` | Returns `true` when the object or one of its parents is marked. |
| `host.arrived_kept` | `true` in a script whose object arrived kept in this scene, from `on_start` on. |
| `on_carry()` | A script callback with no arguments. On a kept object, it runs at the end of the tick that asks for the load and returns a table of data for the next scene, or nil. |
| `host.carried` | A copy of what this script's `on_carry` returned before the change, from `on_start` on. `nil` when nothing was carried. |

At the change the objects are copied as they are at that tick: components,
script property values, a kept root's pose in world space and a Rigid
Body's velocity. The scripts, modules, materials, prefabs, meshes,
textures, sounds and animation clips they use come too. An object that
arrived kept stays kept for the next change until it is released. A kept
Audio Source plays on through the change without a gap: its place in the
clip, picked variation, volume, pitch and a fade in progress carry over,
**Play On Start** does not pick again, and `is_playing` and `volume` read
the same in the new scene's `on_start`. Its voice follows the object's
position, bus and the new scene's listener and reverb zones. Every other
sound stops. A kept source whose clip the next scene has no sound for
stops with a Console warning.

Scripts on a kept object start again in the new scene: `on_start` runs,
module locals start fresh, and coroutines and `host.on` subscriptions do
not carry. Rot rebuilds the Lua state for each scene, so unlike Unity the
running script instance is not kept. A script carries its own values with
`on_carry`, and data every script shares goes in `host.globals` or Game
Variables:

```lua
local count = 0
return {
    on_start = function(transform, props, host)
        if host.carried then count = host.carried.count end
    end,
    on_carry = function()
        return { count = count, spot = { 1, 2, 3 } }
    end,
}
```

`on_carry` runs after the tick's other callbacks, with the same
instruction limits, and only on scripts whose object is kept. It returns
numbers, Booleans, text, vectors and tables of them, keyed by text or
numbers. The data is copied: `host.carried` is a new table at each read,
and changing it changes nothing else. Each script carries at most 4,096
keys and values, 64 KiB of text and tables 16 deep. A function, Object
handle or other userdata, a coroutine, a table that holds itself, a
number that is not finite, a value past a limit or an error in `on_carry`
refuses the load, naming the script, the object and the key, such as
`key "wave.next" holds a function`. Host calls inside `on_carry` fail.
Each change carries the data afresh: a script that has no `on_carry`, or
returns nil, reads `host.carried` as nil in the next scene.

A destination object with the ID of a kept object is not created, and
neither are its children, so returning to the scene that first held a kept
object leaves one copy. The load is refused, naming both objects, and the
running scene goes on when a kept child shares its ID or a component ID
with another destination object, when a kept object refers to an object
that stays behind (a script property, Joint, Skin, camera target, Two Bone
IK, Vehicle wheel, Animator or Timeline), or when it has a Net Sync. The
refusal is a Console warning that starts `Scene load refused.`.

### Game Variables

Game Variables are the project's named, typed values: Project Settings →
Game Variables lists each with a name, a type (number, Boolean or text) and
a default, and an AI app sets the list with `project_game_variables_set`.
Every Lua script and Visual Script reads and sets the same values. They keep
their values across scene loads and are back at their defaults whenever
Play starts or the built game launches. Unlike `host.globals`, a variable's
name and type are fixed by the project, so a Visual Script can read it and a
mistake names the variable.

| Signature | Behavior |
| --- | --- |
| `host.vars.get(name)` | The variable's value: a number, `true` or `false`, or a string. It counts a set earlier in the same callback pass. |
| `host.vars.set(name, value)` | Stage a value of the variable's type. When several scripts set one variable in a tick, the last set wins. It commits with the pass. A value of another type errors with, for example, `Game Variable "lives" is a number, not text`. |
| `host.vars.changed(name)` | `true` during the tick after a commit that changed the value, then `false`. Setting the value it already has is not a change. |

An unknown name errors with `Game Variable "score" does not exist`. A
callback pass that fails commits none of its sets.

To check a committed value from an AI app, call `behavior_runtime_variables`
through `rot_tools` with `variable`, the current scene guards and
`expected_run_id`, `expected_tick` and `expected_commit_revision` from
`behavior_runtime_inspect`. Use its `frame_run_id` for the run. Read
before and after a completed step while paused. A busy or historical
frame cannot verify a change.

### Save data

Use `host.save` inside callbacks for progress and preferences that should
survive restarting the game.

| Signature | Behavior |
| --- | --- |
| `host.save.get(key, default?)` | Read a key in the default slot. Returns the supplied default or nil when the key is missing. Saved tables are returned as fresh copies. |
| `host.save.set(key, value)` | Stage a value in the default slot. Pass a UTF-8 string for the key. |
| `host.save.delete(key)` | Remove a key from the default slot. |
| `host.save.clear()` | Remove script data from the default slot while preserving engine settings. |
| `host.save.slot(name)` | Select a named slot with the same four operations. Call them with a dot, for example `host.save.slot("profile-2").get("best_time")`. |
| `host.save.slots()` | Return existing slot names in sorted order. |
| `host.save.objects(key, objects)` | Stage the state of a list of objects, or of every object with a tag when `objects` is text, under `key`. Returns how many it saved. See [Saving the objects in a level](#saving-the-objects-in-a-level). |
| `host.save.restore(key)` | Put back the objects saved under `key`. Returns `false` when nothing is saved there. |
| `host.save.on_upgrade(fn)` | Register `fn(slot, from_version)` to update saves from an older Save Version. See [Upgrading old saves](#upgrading-old-saves). |
| `host.save.version(slot?)` | The Save Version a slot is at: the number in its file, or the project's for a new or upgraded slot. The default slot when no name is given. |
| `host.save.flush()` | Wait up to 5 seconds until everything earlier ticks saved is on disk, and return whether it is. Changes made in this tick are not included. Returns `true` without save files, as in a Play Check. |
| `host.save.edited(slot?)` | Whether a slot's file was changed outside the game, while **Notice Edited Saves** is on. See [Noticing edited saves](#noticing-edited-saves). |

Values can be booleans, finite numbers, UTF-8 strings, or plain nested
tables. Each table uses either string keys or consecutive integer keys
starting at 1. Slot names use 1–64 ASCII letters, digits, hyphens or
underscores. Names are case-insensitive and OS device names are reserved.
Each slot can hold up to 16 MiB of serialized data.

A callback can read its staged changes immediately. Accepted changes go
to a writer thread at the end of the tick, so a large save on a slow disk
does not hold the game up. A slot changed again before it is written is
written once, with the latest contents. Quitting, stopping Play and loading
another scene wait until everything is written. `host.save.flush()` waits
too, for what earlier ticks saved: call it on a later tick than the change,
for example before telling the player it is safe to switch off. It waits at
most 5 seconds and returns whether all of it is on disk. Do not let the
game's rules depend on the answer, since it comes from the disk. A write
that fails is reported in the Console and tried again. The engine reserves
`rot.settings` in the default slot for input binding overrides and mixer
gains. Editor Play keeps its own save data under the project.
Built games use the [Game ID](guide/play-and-build.md#keep-saves-across-updates)
in `.rot-project.json`. Keep that file when you move a project or build an
update. Give a copy its own Game ID before using it for a different game.

### Upgrading old saves

**Edit → Project Settings → Player → Save Version** is a whole number
that starts at 1. Each slot records the number of the game that wrote it,
and a save from before the setting existed counts as 1. When a new
release stores its progress differently, raise the number and register a
function that updates what is there:

```lua
local Progress = {}

function Progress.on_start(transform, properties, host)
    host.save.on_upgrade(function(slot, from_version)
        local save = host.save.slot(slot)
        if from_version < 2 then
            -- Version 1 kept the best time in seconds.
            local seconds = save.get("best_time")
            if seconds then
                save.set("best_time_ms", math.floor(seconds * 1000))
            end
            save.delete("best_time")
        end
        if from_version < 3 then
            save.set("coins", save.get("coins", 0))
        end
    end)
end

return Progress
```

The function runs in the tick that first reads or changes an older slot,
inside that `get`, `set`, `delete`, `objects` or `restore` call, as the
script that registered it. It uses the ordinary calls on the slot, which
do not start it again. When it returns, the slot is at the project's
version and is written with that tick, so it runs once for each slot. The
file from before the upgrade is kept as the slot's `.json.bak` until the
next write. The same file always gives the same result, since the
function is part of the tick.

- Register it in `on_start` of a script that starts before anything reads
  a save. The latest function registered counts, and it goes with its
  script, so every scene that may be the first to read a slot needs it.
- An error takes back everything the function saved and is raised from
  the call that read the slot. The file stays as it was and the Console
  says so. Like any script error it stops the game unless the script
  catches it with `pcall`; the next read, or the next run, tries again.
- An older slot read with no function registered keeps its number, and
  the Console says so once.
- A slot from a higher version is read as it is, and the function is not
  called. `host.save.version(slot)` returns its number, so a game can
  refuse to go on. A change the game makes keeps that number.
- `host.save.clear()` needs no upgrade: the slot starts again at the
  project's version. `host.save.slots()` and engine settings such as bus
  volumes do not upgrade a slot either.
- Objects saved with `host.save.objects` have a version of their own,
  which this leaves alone.
- Play Checks and recorded checks run without save files, so nothing in
  them is old and `host.save.version()` returns 1. In a network session
  each game upgrades its own saves, and nothing about them is sent.

A slot at Save Version 1 is written exactly as before the setting
existed. A slot above 1 is written in a newer file format. A game or
editor from before the setting treats such a file as damaged: it opens the
`.json.bak` if that is still in the old format, and otherwise starts empty
and sets the file aside.

### Noticing edited saves

Turn on **Notice Edited Saves** in **Edit → Project Settings → Player**
and each write adds a check value over the slot's data. When a slot's
file no longer matches its check value, the slot still loads as it is,
`host.save.edited(slot)` returns true for the rest of the run, and each
script that defines `on_save_edited(slot, host)` is called once at the
start of the next tick:

```lua
function Progress.on_save_edited(slot, host)
    host.log("Someone changed the " .. slot .. " save")
    host.save.slot(slot).set("ranked", false)
end
```

This notices casual edits and is not security. The key ships inside the
game, so a determined player can work out the check value, and removing
the check value from the file passes as a save made without one. Never
trust a save for anything that affects other players.

- **Save Key** is optional text mixed into the key along with the game's
  name, which is the project folder's name. Changing the key, or renaming
  the folder and carrying the saves over, makes every older save count as
  edited, so choose it before the first release.
- A file with no check value is not edited. The next write adds one.
- The next write by the game makes a file that matches again, so the next
  run is not told. To remember an edit, save a value of your own, as
  above.
- The callback goes to active scripts on enabled objects, once for each
  slot in a run, also across scene loads. If no script in the scene
  defines it, it waits for a scene that has one. The default slot is read
  when the game starts, since it holds the engine's settings; a named slot
  is read when a script first uses it.
- Editor Play does the same with its own saves. Without save files, as in
  a Play Check, nothing is edited.

A slot with a check value is written in the newer file format described
above, even at Save Version 1.

### Saving the objects in a level

`host.save.objects(key, objects)` and `host.save.restore(key)` work in the
default slot, and `host.save.slot(name).objects` and `.restore` in a named
one. The save is one value under `key`, staged and committed like
`host.save.set`, so a tick that fails saves and restores nothing.

| Signature | Behavior |
| --- | --- |
| `on_save()` | A script callback with no arguments that `host.save.objects` runs on each started script of a saved object. It returns a table of save values (as for `host.save.set`), or nil to save nothing for this script. |
| `on_load(transform, properties, data, host)` | Runs at the start of the tick after a restore, after spawned scripts' `on_start` and before `on_update`, with a fresh copy of the table this script's `on_save` returned. |

For each object a save holds its local position, rotation and scale, its
enabled switch, a Dynamic Rigid Body's velocity and spin, each Force
Volume's switch, Force and Drag, and each script's `on_save` table, keyed by the script's file name (`Crate`, then `Crate#2`
for a second one on the object). It also holds the weight, target and
current turn of each [Look At](#look-at) on the object or below it, so a
saved character's head carries on turning from where it was, and every
[loose bone](#let-part-of-a-character-loose) there. It reads the state at the start of the
tick, as `Object.transform` does. An authored object is named by its ID. An
authored object that is gone (or a destroyed handle in the list) is saved
as destroyed. An object from `host.spawn` is saved by the prefab or
template it came from, its parent and its pose, since its ID differs every
run; its children come back as the prefab has them. One spawned under an
object of a [World Part](#world-parts) belongs to that part. A spawned
object's child, a spawn under another spawned object, and an object from
`host.net.spawn` are refused with an error naming the object.

A restore checks the whole save first, then:

- listed authored objects get their pose, switch, velocity and Force
  Volume values, their Look At components their weight, target and
  turn, and their loose bones their pose, speed and weight;
- a saved spawn that has gone is spawned again, with its switch and, on
  the next tick, its velocity;
- an object saved as destroyed is destroyed;
- for a save by tag, spawns with the tag that the save does not hold are
  removed;
- each script with `on_load` gets its table on the next tick.

It applies in the saved order, wakes the bodies it moves, and two runs
of the same save and restore give the same result. A restored object
whose parent was not saved takes its saved local pose under wherever the
parent is now; joints and children carry on with the restored poses. An
authored object destroyed since the save does not come back, and an
object the level no longer has is skipped; each logs a Console warning
that starts `host.save.restore:`. Objects added to the level since the
save are left as they are.

Objects of a [World Part](#world-parts) are saved like authored ones, with
the part they belong to. A save by tag also keeps what the last save or
restore under the same key has of parts that are away, so a save in one
corner of the world loses nothing of the others. Objects of a part that is
away at a restore wait: they get their pose, switch, velocity, broken joints,
Force Volume values, Look At weight and script tables when the part comes,
each time it comes. A Look At then starts from its own turn. Saved spawns
under objects of the part are spawned again with it, unless a later save by
the same tag, made while the part was there, no longer has them.

A call saves at most 10,000 objects and 4 MiB of JSON; more is an error
that writes nothing. A save that is not an object list, is damaged, or
was written by a newer version is refused with an error such as
`host.save.restore: "level": it was saved by a newer version (3); this game reads 2`,
and nothing changes. `host.save.objects` cannot run inside `on_save`.

### Networking

One running game hosts a session and others join it over TCP. Net Sync's
updates and unreliable messages use UDP on the same port number where it
works. The host is
peer 1 and gives each game that joins the next number. Messages go through
the host, which passes them on to everyone else or to the one peer named.

| Signature | Behavior and limits |
| --- | --- |
| `host.net.host(port [, address])` | Stages hosting on a port from 1 to 65535. The address defaults to `"127.0.0.1"`, this machine only. Pass `"0.0.0.0"` to accept games on the local network. |
| `host.net.join(address, port)` | Stages joining a host, for example `host.net.join("127.0.0.1", 7777)`. The status becomes `"joining"` on the next tick and the game keeps running while the join looks up the address and connects in the background, trying each address it names for up to 1 second and giving up after 5 seconds in all. `"connected"` follows once the host welcomes this game; a failure arrives on a later tick as `net_status` with status `"offline"` and an `error`. `leave`, another `join`, `host`, a scene load or stopping Play gives up a join in progress, and anything it reaches afterwards is disconnected. |
| `host.net.leave()` | Stages leaving the session, or closing it on the host. |
| `host.net.announce(name)` | While hosting, answers searches from copies of the same game on the local network with `name`, 1 to 48 bytes of text. `nil` stops. Call it after `host.net.host`, in the same tick or later; leaving or losing the session stops it. An error on a game that is joining or connected. |
| `host.net.search([seconds])` | Stages a search of the local network for announcing hosts of the same game, for 0.5 to 10 seconds (default 2). Each host found raises `net_found` once, then `net_search_done` follows. A second call restarts the search. |
| `host.net.send(name [, payload [, peer [, options]]])` | Stages a message to every other peer, or to one peer ID. Names are 1 to 64 bytes. `options` is `nil` or `{unreliable = true}`: the message then goes by UDP where that works, may be lost, and is dropped when a newer one overtook it. One over about 1,100 bytes as JSON, or to a game UDP does not reach, goes by TCP as usual. A paused game does not keep it. |
| `host.net.send_to(object, name [, payload [, peer]])` | Stages a message to the scripts on `object` in every other game, or in one peer's; they receive it as `on_net_message`. In a session the object must have **Net Sync** in the scene or come from `host.net.spawn`, so its ID is the same in every game; any other object is an error. Any game may message any such object. Names, payloads and limits are those of `host.net.send`, and the two share the 256 calls a tick. Outside a session it sends nothing. |
| `host.net.load_scene(scene)` | Host only; elsewhere an error. Takes every game in the session to a scene from Scenes in Build, named as for `host.load_scene`, and keeps the session. Games name it to each other by its scene ID, so every game's Scenes in Build must list it. After the tick commits, each game hears `net_scene_loading` as the last event of a tick and loads the scene before its next one. Net-spawned objects, shared values and owners end with the old scene: the host owns every Net Sync object of the new one. The host hears `net_scene_ready` or `net_scene_failed` for each game, and every game hears `net_scene_loaded` when all have loaded or 30 seconds have passed. A game that cannot load the scene leaves the session with the reason and plays on alone. One load at a time: a call while one runs is ignored with a warning. `host.load_scene` still leaves the session. |
| `host.net.status()` | Returns `"offline"`, `"hosting"`, `"joining"` or `"connected"`. |
| `host.net.id()` | Returns this game's peer ID while hosting or connected, else `nil`. |
| `host.net.peers()` | Returns the other peers' IDs as a sorted array. |
| `host.net.play_player` | A number, not a function: which player of an editor Play with several players this game is. 1 in the editor and in an ordinary game, 2 to 4 in each extra player the editor starts. Read-only and fixed for the run. |
| `host.net.play_players` | A number: how many players the editor's Play started, 1 to 4. 1 in an ordinary game. Read-only and fixed for the run. |
| `host.net.server` | A Boolean, not a function: `true` in a game started with `rot-player --server`, which has no window, no GPU and no sound device and hosts from its first tick; `false` everywhere else. Read-only and fixed for the run. |
| `host.net.ping([peer])` | Returns the round-trip time to a peer in milliseconds, the median of the last eight pings, or `nil` before the first answer. A host measures each client; a client measures only the host (peer 1), so another client's ping is `nil`. Without an argument: a client's ping to the host, or a host's mean over its clients. Updated about once a second. |
| `host.net.stats()` | Returns `{role, peers, ping_ms, sent_per_second, received_per_second, dropped, path, loss, corrections}`: `role` is `"host"`, `"client"` (joining or connected) or `"offline"`, `peers` counts the other games, `ping_ms` is `host.net.ping()`, the rates are bytes a second over the last second, and `dropped` counts the messages this game dropped in this session: object messages for an object it has not got with Net Sync or from `host.net.spawn`, and messages sent from a scene the session was leaving. `path` is how this game's updates go out, `"udp"`, `"tcp"` or on a host with both `"mixed"`, and `nil` before the first measurement. `loss` is the per cent of the UDP datagrams sent to this game that did not arrive over the last 5 seconds, or `nil` while none are. `corrections` is how often in the last second the host's answer moved an object this game controls, or `nil` when it controls none with **Host Decides** and `on_predict`. |
| `host.net.spawn(prefab, pose)` | Spawns a prefab from a Script property in every game and returns its Object, like `host.spawn` without a parent. In a session its ID is `rot-net-{peer}-{n}` in every game, and so are its children's and components' IDs. This game controls it: with **Net Sync** it sends its pose. Outside a session it is `host.spawn`. Up to 64 a tick, and 1,024 spawned objects alive in a session. |
| `host.net.set_owner(object, peer)` | Host only. Stages handing a scene object with **Net Sync**, or an object from `host.net.spawn`, to a peer in the session, or back to the host with `1`. That game then sends its position and rotation. |
| `host.net.owner(object)` | Returns the peer that owns a Net Sync object while hosting or connected, else `nil`. The host owns every one until it hands it out. |
| `host.net.is_owner(object)` | Returns `true` when this game controls the object: it owns it, there is no session, or the object has no Net Sync. It then decides where the object is, unless its Net Sync has **Host Decides**. |
| `host.net.set_visible(object, peer, visible)` | Host only. Stages whether a peer in the session gets an object with **Net Sync**: `true` always, `false` never, `nil` as its **Send To** says. The game that controls the object always gets it, and so does the host: naming peer `1` is an error. Lasts until the object, the peer, the scene or the session goes. |
| `host.net.set_value(object, key, value)` | Stages a shared value on an object with **Net Sync**. Only the game that controls the object may set it; elsewhere it is an error naming the controlling peer. `key` is 1 to 32 bytes. `value` is `nil` (removes the key), a Boolean, a finite number, a string up to 256 bytes or a list of 1 to 4 numbers. An object holds up to 16 values. Setting the value it already has sends nothing. |
| `host.net.state(object)` | Returns a copy of the state that the object's [`on_predict`](#steps-that-can-run-again) left when it last ran, or `nil` before that. Works with and without a session. |
| `host.net.value(object, key)` | Returns a shared value of an object with **Net Sync**, or `nil`. Includes this callback's own staged `set_value`. |

Listen with `host.on`:

| Event | Payload |
| --- | --- |
| `net_status` | `{status, error}`. `error` explains a failed host or join, or a lost connection. |
| `net_peer_joined` | `{peer}`. A game that joins also hears about every peer already there. |
| `net_peer_left` | `{peer}`. Also raised when a game sends nothing for 5 seconds and the host drops it. |
| `"net:" .. name` | `{from, data}`, where `data` is the sent payload. |
| `net_value` | `{object, key, value, from}`. Another game set a shared value; `value` is `nil` when it was removed. A game that joins hears one for every value already set. |
| `net_found` | `{address, port, name, peers, max_peers}`. A search heard from a host: pass `address` and `port` to `host.net.join`. `peers` counts the host. |
| `net_search_done` | `{}`. The search ended. |
| `net_scene_loading` | `{scene}`. The host chose this scene ID for every game: this game loads it once the tick ends. Messages and changes sent from the old scene after this are dropped. |
| `net_scene_ready` | `{peer, scene}`. Host only: that game has loaded the scene. |
| `net_scene_failed` | `{peer, scene, error}`. Host only: that game could not load the scene and left the session. |
| `net_scene_loaded` | `{scene, waiting}`. Every game loaded the scene, or 30 seconds passed and the peers in `waiting` are still loading; they stay in the session. |

Calls are staged and go out after the tick commits. A tick that fails sends
nothing. Network events arrive before `on_update` on the next tick, up to
256 a tick. Status, ID and peers come from the start of the tick, including
that tick's events. A game makes up to 256 `host.net` calls a tick.

Payloads can be `nil`, booleans, finite numbers, UTF-8 strings up to 4,096
bytes, or plain tables nested up to three deep with 62 entries in total.
Each table uses either string keys or a sequence without gaps. Object
handles cannot be sent, because object IDs differ between games. The JSON
form of a payload is at most 60 KiB. A peer that sends anything else is
disconnected. Sessions hold up to 32 peers. Loading a scene or stopping
Play closes the session. Play Checks and other runs without a window stay
offline.

Objects with a **Net Sync** component replicate without a script: the
owner sends its position and rotation, and other games show it about two
send intervals behind, smoothed. Owners come from the start of the tick,
like status; `set_owner` takes effect when the tick commits. When a peer
leaves, its objects return to the host. Net Sync traffic does not count
against the 256 events or calls a tick. Events a failed tick never handled
wait for the next tick; past 1,024 of them the oldest are dropped, keeping
the session state they describe.

With **Host Decides** the host sends an object's place whichever game
controls it, and ignores any place that game sends. The controlling game
sends its input for the object's
[`on_predict`](#steps-that-can-run-again) instead.

Net Sync's **Send To** decides which games the host sends an object to:
Everyone, Near (an enabled object that game controls is within **Near
Distance**, or it controls none) or Owner Only. In a game that is not sent
it, the object is hidden: switched off with everything under it, so that
`on_disable` runs and it gets no pose, Animator, `net_value` or
`on_net_message`. `host.find`, `host.net.owner` and `host.net.value` still
work, the last with the last value received. `Object.enabled` and
`Object:set_enabled` use the object's own flag, which applies when it comes
back; `on_enable` then runs, and `net_value` is raised for each value that
changed.

Searching uses UDP port 47,777. A search sends a small request three times,
300 ms apart, to the IPv4 broadcast address and to `127.0.0.1`. Only hosts
with the same Game ID and network protocol answer. Editor Play reads the
ID when Play starts. Without an ID, Play skips discovery. The address in
`net_found` is where the answer came from.
A search reports at most 32 hosts. A host on `127.0.0.1` answers only this
computer, and every host answers at most 20 searches a second. Only one game
on a computer can announce at a time; another one that tries gets a Console
warning, and its session carries on. Nothing is sent until a script calls
`announce` or `search`. IPv6 is not searched.

An object from `host.net.spawn` appears in the other games when its tick
commits; a tick that fails spawns and sends nothing. A game that joins
later receives every one still alive. `host.destroy` on it removes it
from every game, but only in the game that controls it or on the host;
anywhere else it is an error naming the controlling peer. When a game
leaves, the objects it controls are removed, and leaving or losing the
session removes every spawned object in that game. A spawn whose prefab
this scene does not reference, or that breaks the ID or pose rules, is
skipped with one Console warning; the host drops a game that sends one.
Destroying more than 64 network objects in a tick is an error.

Shared values are reliable and ordered, and a value never arrives before
the spawn of its object. The host keeps the session's values and sends
them to a game that joins, after the spawned objects. Values stay when
control of an object changes and go when a spawned object is destroyed.
The host drops a game that sets a value on an object it never
controlled, and ignores poses from a game that does not control the
object. Outside a session values stay in that game; starting or leaving
a session clears them. A game makes up to 256 value changes a tick,
within the 256 `host.net` calls; a second set of the same key in one
tick replaces the first. `net_value` events share a lane of 256 a tick
with spawns and removals, apart from the script event limit.

### Physics queries and Kinematic Sphere movement

| Signature | Behavior and limits |
| --- | --- |
| `host.layer_mask(names)` | Returns a reusable 32-bit mask from a sequence of collision layer names. |
| `host.raycast(origin, direction, max_distance [, options])` | Finds the closest enabled collider on a world-space ray, returning a hit or `nil`. |
| `host.shapecast(shape, origin, direction, max_distance [, options])` | Sweeps a world-space shape and returns the closest hit or `nil`. Supported query shapes are sphere, box and capsule. |
| `host.overlap_all(shape, position [, options])` | Lists every object with an enabled collider inside a world-space sphere, box or capsule. Returns an array of `{object, object_id, is_sensor}` in scene order, one entry per object. |
| `host.sweep(probe, delta [, options])` | Sweeps an Object's enabled sphere against Box, Sphere, and Capsule blockers by a world-space displacement. Use `host.shapecast` for Mesh Colliders. Returns `{outcome, suggested_translation, fraction, target_id, point, normal, clearance}`. |
| `host.overlap(probe, position, sensor [, options])` | Checks an enabled sphere Object against a different enabled sensor Object at the given world-space position. The sensor can use any Collider shape. Returns `{probe_id, sensor_id, position, overlapping, signed_distance}`. |
| `host.move_and_slide(delta)` | Kinematic Sphere mode only. Moves by up to 100 units per axis and resolves up to four contacts. Call at most once per reset or tick and apply the exact `suggested_translation` to the callback's Transform while preserving rotation and scale. Returns `{outcome, suggested_translation, contacts}`. |
| `host.sensor_crossing(name)` | Kinematic Sphere mode only. After movement, reads a named Sensor Reference for a stationary Box Sensor. Returns `{state, sensor_id, was_inside, is_inside}`. State is `entered`, `inside`, `exited` or `outside`. |

For any of these five queries, pass `options.layers` as a sequence of exact,
case-sensitive names such as `{"Ground", "Enemy"}` or reuse the integer from
`host.layer_mask({"Ground", "Enemy"})`. Queries without a mask consider every
layer. An empty sequence or mask 0 excludes every layer. Unknown names raise an
error. These queries use layer membership independently of the Layer Collision
Matrix. An overlap against an excluded sensor returns `overlapping = false`
and leaves `signed_distance` unset.

Raycasts, shapecasts and `host.overlap_all` share a 1,024-query budget per tick. Use finite three-number vectors, a direction longer than `0.000001` units and a finite positive `max_distance`. Rot normalizes the direction. A hit contains `object`, `object_id`, `distance` in world units, `point`, `normal` and `is_sensor`. Options are `include_sensors` (default `false`), `exclude_self` (default `true`), and `exclude` (Object or ID). An explicit exclusion that resolves overrides the self exclusion. Raycasts also accept `solid` (default `true`) to report a hit at distance zero when the origin is inside a collider.

`host.overlap_all` takes the same options as a raycast apart from `solid`, counts as one query against the same 1,024 budget and returns an empty array when nothing is inside. It lists at most 256 objects; a shape with more inside raises an error, so use a smaller shape or a layer mask. An object with several colliders inside appears once; its `is_sensor` is `true` only when every one of them is a sensor. The order follows the Hierarchy, so it is the same on every run and in a built game.

Shapecast tables use `type="sphere"` with `radius`, `type="box"` with `half_extents`, or `type="capsule"` with `radius` and either `half_height` (half the central segment length) or `height` (full height). Boxes and capsules take an optional Euler `rotation` in radians; a capsule's axis is its local Y. `host.overlap_all` uses the same tables. Radius and half-extents are in `[0.001, 1000]`. The capsule half-height is in `[0, 1000]`. Given `height`, Rot uses `max(0, (height - 2 * radius) / 2)`.

Sweep, overlap, move and slide, and sensor crossing share 32 calls per reset or tick. Sweep and overlap use positions in `[-10000, 10000]` per axis. A sweep reports `clear`, `blocked`, `initial_overlap` or `precision_limited`. Fields describing a hit can be `nil`. Move and slide errors if it cannot produce a safe move.

### Coroutines, events and logs

| Signature | Behavior and limits |
| --- | --- |
| `host.start_coroutine(fn)` | Runs `fn()` immediately until it yields or finishes, and returns an integer ID. The scheduler allows 64 waiting coroutines per script and 4,096 per run. |
| `host.wait(seconds)` | Yields a scheduled coroutine for finite, nonnegative scaled simulation seconds. |
| `host.wait_unscaled(seconds)` | Yields for finite, nonnegative real tick seconds. Continues at time scale zero. |
| `host.wait_frames(frames)` | Yields a scheduled coroutine for a nonnegative integer number of fixed host ticks, including at time scale zero. |
| `host.stop_coroutine(id)` | Requests cancellation using a nonnegative integer ID from `start_coroutine`. Returns whether the stop request was accepted. |
| `host.stop_all_coroutines()` | Cancels scheduled coroutines owned by this script. |
| `host.on(name, fn)` | Subscribes `fn(payload, listener_host)` to an event and returns an integer subscription ID. Up to 8,192 subscriptions per run. |
| `host.off(id)` | Removes a subscription by ID. Returns `true` if it removed one. |
| `host.emit(name [, payload])` | Calls listeners synchronously with a separate copy of the payload for each listener. Up to 4,096 emits per tick and eight nested emits. |
| `host.log(value)` | Writes an Info entry to the Console. |
| `host.warn(value)` | Writes a Warning entry to the Console. |

The Console associates script output with its Lua source line. Select a
message for the full text and use **Open Source** to inspect the project file.

The scheduler counts waits after the tick's callbacks. A coroutine started by a callback can resume that tick if the wait is due. A coroutine that yields during its scheduled resume waits until a later scheduler pass.

Event names are 1 to 128 UTF-8 bytes. Payloads can be `nil`, booleans, finite numbers, UTF-8 strings up to 4,096 bytes, live Object handles, or plain tables with a maximum nesting depth of four and 64 keys in total. Each table key and value is subject to the same type and size checks. Logs accept `nil`, booleans, finite numbers and UTF-8 strings. They are truncated to 512 bytes, with entries after 64 per tick dropped.

### Debug drawing

Draw a line, ray, box, sphere or label from a script to see what the game is
thinking, like Unity's `Debug.DrawLine` or Unreal's `DrawDebugLine`. The
[guide](guide/scripting.md#draw-lines-and-shapes-from-a-script) and the
[Debug Draw sample](../examples/content/debug-draw/scanner.scene.json) show
a ray and its hit point.

| Signature | Behavior |
| --- | --- |
| `host.debug.line(from, to, options)` | A line between two points. |
| `host.debug.ray(origin, direction, options)` | A line from `origin` to `origin + direction`; the direction's length is the line's length. |
| `host.debug.box(center, size, options)` | The edges of a box lined up with the world axes. `size` is its full width, height and depth, each 0 or more. |
| `host.debug.sphere(center, radius, options)` | Three circles of 24 pieces, one around each world axis. `radius` is 0 to 1,000,000. |
| `host.debug.text(position, text, options)` | A label centred on the point, drawn with the Game UI's text. Strings, numbers and booleans; at most 256 bytes. |

Points are `{x, y, z}` tables, or `{x, y}` on the 2D plane at z 0, each
within 1,000,000 units of 0. `options` is optional:

| Option | Default | Meaning |
| --- | --- | --- |
| `color` | `{1, 1, 1}` | Red, green, blue and an optional alpha, 0 to 1 as on screen. Values outside are clamped. |
| `duration` | `0`: one tick | Seconds of game time the shape stays. It holds while the game is paused or at time scale 0. At most 600. |
| `depth_test` | `false`: on top | `true` hides the shape behind nearer geometry. |

Calls never raise an error and never change the game: a replay, a Play
Check and a networked game run the same with and without them. A shape with
a value that is not a finite number, too far from 0 or of the wrong type is
not drawn, and the first such call in each script shows one warning that
names the script. A frame shows at most 2,048 shapes, counting those that
last from earlier ticks; further calls are dropped with one warning per
Play. Shapes are committed with the callback pass, so a script error drops
that tick's shapes. They clear when Play stops, on Reset and on a scene
change.

The Scene view and the Game view show the shapes during Play. The Game
view's **Debug Draw** toggle hides them there. A built game draws them only
when it starts with `--debug-draw` or `ROT_DEBUG_DRAW=1`; otherwise each
call returns at once and queues nothing. Lines are drawn after the scene and
before Game UI, take the scene's post-processing, and are 2 pixels wide, or
one pixel for every 540 rows of the view when that is more. Each
split-screen camera draws them; a camera that renders to a texture does
not.

During editor Play an AI app reads the shapes with
`behavior_runtime_inspect`: at offset 0, `debug_shapes` holds the count,
the line pieces and the first 16 shapes of the current frame. It is absent
after Stop.

### Profile markers

| Signature | Behavior |
| --- | --- |
| `host.profile.scope(name, fn, ...)` | Calls `fn(...)` inside a marker named `name` and returns what `fn` returns. If `fn` raises an error, the marker closes and the same error is raised again. |
| `host.profile.begin(name)` | Opens a marker. Close it with `finish` in the same callback. |
| `host.profile.finish()` | Closes the innermost open marker. Without one it does nothing. |

The Profiler's **Scripts** tab shows each marker as a row under the
callback that ran it, with its whole time, its calls and its longest call;
a marker opened inside another shows under it. A marker still open when its
callback ends is closed there, with one warning per Play. Names are cut to
64 bytes. A Play session keeps 256 names; later ones count under **Other
markers**, with one warning. Markers nest 16 deep; deeper ones run their
function but are not timed, with one warning. A name that is not a string
counts under **Other markers**.

Markers never change the game. With the Profiler closed, or in a built game
without its Profiler on, `scope` checks one flag and calls `fn` directly,
and `begin` and `finish` return at once. Timing uses the Profiler's own
clock; a script cannot read it.

### Typed commands

| Signature | Behavior |
| --- | --- |
| `host.commands.add(name, help, fn)` | Adds a command for the life of the scene. `fn(words, host)` gets the rest of the typed line split at spaces, as a list of strings. Adding a name again replaces the earlier command. |

A name is 1 to 32 letters, digits, `_`, `.` or `-`, other than `help`; the
help is one line of at most 120 bytes. A scene keeps 128 commands; more
raise an error. Commands are typed in the editor Console's command line
during Play, sent from the editor's Profiler to a Development Build, or
carried in an MCP step's input frame as
`{"$commands":{"type":"commands","lines":["range 4"]}}`. A line is at most
256 bytes, and a tick takes 16 lines; later ones wait for the next tick.

Each line runs at the start of the next tick, after `on_start` for new
objects and before `on_update`, in the order it was typed. The words are
plain strings: nothing in a line is run as Lua. `help` logs each command
and its help, in name order. An unknown command, or one whose script is
not active, logs a warning. A command is input for its tick, so a recorded
session and a Play Check replay it at the same tick with the same result.
A built game that is not a Development Build refuses every line with a
warning and runs no handler, and its packaged Play Check fails if the
recording has typed commands. In a networked game the command runs only in
the game where it was typed.

## Handles

Use `host.self`, `host.find`, or a query or event to get an Object. Use `Object:component` to get a component handle. The names in the signatures below stand for the handle you obtained. Handles can be stored in module locals during Play. A removed object or old session can make a handle stale. Reads typically return `nil` and methods requiring a live handle raise an error. Most getters read the tick-start snapshot. Writes stage changes for commit, and the physics and Animator getters described below can show staged values.

### Object

| Signature | Behavior and limits |
| --- | --- |
| `Object.id` | Stable object ID. |
| `Object.name` | Display name. |
| `Object:has_tag(tag)` | Reports whether the live object has the exact, case-sensitive tag. |
| `Object.transform` | A copy of the local pose. |
| `Object.world_transform` | World pose resolved through the hierarchy in the same table shape as the local pose. |
| `Object.enabled` | The object's enabled flag. |
| `Object.layer` | Current collision layer name, including a value staged in this callback. |
| `Object.parent` | Parent handle or `nil` at the root. |
| `Object:set_transform(pose)` | Stages a validated local pose. Errors when changing a transform protected by animation or Kinematic Sphere movement. |
| `Object:set_enabled(enabled)` | Stages the object's Boolean enabled flag. |
| `Object:set_layer(name)` | Stages an exact, case-sensitive collision layer name for the current Play session. Unknown names raise an error. Queries see committed layer assignments. |
| `Object:children()` | Returns a 1-based array of immediate child handles. |
| `Object:component(kind [, id])` | Returns the first matching component when the exact ID is omitted, or selects that exact component on this object. Returns `nil` when missing. Kind is `Light`, `LensFlare`, `Light2D`, `MeshRenderer`, `Camera`, `RigidBody`, `Collider`, `Decal`, `Joint`, `CharacterController`, `NavAgent`, `Timeline`, `AnimationPlayer`, `Animator`, `AudioSource`, `ParticleSystem`, `LineRenderer`, `TrailRenderer`, `SpriteRenderer`, `Tilemap`, `Water`, `ForceVolume`, `Breakable`, `Path`, `TargetGroup`, `TwoBoneIk`, `LookAt`, `Vehicle`, `BehaviorTree`, `NavArea`, `NavObstacle`, `UiText`, `UiImage`, `UiButton`, `UiSlider`, `UiToggle`, `UiInputField`, `UiDropdown` or `UiRect`. An ID is at most 128 UTF-8 bytes. |
| `Object:add_component(kind [, fields])` | Adds a component to a live object, or to one spawned this tick, and returns its handle. See [Add and remove components](#add-and-remove-components). |
| `Object:remove_component(kind [, which])` | Removes the first component of the kind, the one numbered `which` from 1, or the one with that component ID. Raises an error when there is none. |
| `Object:script(name [, id])` | Returns a [Script](#script) handle for the first Script on this object whose file is `name`, exact and case-sensitive: `"Door"` for `Assets/Door.lua`. With `id`, only the Script with that component ID matches. Returns `nil` when missing. A disabled Script still has a handle; see `Script.enabled`. |
| `Object:script_with_function(name)` | Returns the first enabled, started Script on this object that offers the function `name`, in component order, as a Script Task picks one. When the only one has not started yet, returns that one, and calling it says so. When there is none, returns `nil` and the reason as text. |

### Add and remove components

A script can give an object a component during Play and take one away:

```lua
local flame
return {
    on_trigger_enter = function(transform, properties, other, host)
        if flame or not other:has_tag("fire") then return end
        flame = host.self:add_component("Light", {
            color = { 1, 0.5, 0.1 }, intensity = 4, kind = { type = "point", range = 6 },
        })
    end,
    on_trigger_exit = function(transform, properties, other, host)
        if flame and other:has_tag("fire") then
            flame:remove()
            flame = nil
        end
    end,
}
```

| Signature | Behavior and limits |
| --- | --- |
| `Collider:remove()` | Removes the component when the tick commits. Every kind in the table below has `remove`. |
| `Decal:remove()` | Removes the component when the tick commits. |

| Kind | Starts with, when `fields` leaves it out |
| --- | --- |
| `Light` | White, intensity 1, a point light with range 5. |
| `MeshRenderer` | A white cube. |
| `Collider` | A blocker shaped as a box 1 unit wide, high and deep. |
| `RigidBody` | A Dynamic body with mass 1. |
| `SpriteRenderer`, `Decal`, `ParticleSystem`, `LineRenderer`, `TrailRenderer`, `AudioSource`, `ForceVolume`, `LookAt`, `NavObstacle`, `LensFlare`, `Light2D` | What **Add Component** gives in the editor. A Decal shows nothing without a `texture`. |

`fields` has the names the component has in a scene file, plus `enabled`. A
list is a Lua list, a vector is `{ x, y, z }`, and a field with choices is a
table with its `type`, such as `shape = { type = "sphere", radius = 0.5 }`.
An Object can stand where a field takes an object's ID, as in
`{ target = host.find("player") }`. A wrong name, type or value raises an
error that names the field.

A Collider and a Decal have no other fields or functions on their handles.
Every other kind has the handle `Object:component` returns.

**When it happens.** Both calls are checked at once and take effect when the
tick commits, like `host.spawn`. The new handle works from the next tick;
reading it sooner raises an error. In one tick destroyed objects go first,
then spawned objects arrive, then components change in the order the calls
were made. A component added and removed in one tick is never made. Changes to
an object destroyed in the same tick are dropped. A copy made by
`host.spawn(object, pose)` has the components the object was saved with.

**What is refused.** The object must be valid as a scene file holds it: one
Rigid Body, no Mesh Renderer beside a Decal, and so on. A refused call raises
an error that gives the rule and changes nothing, so
[`pcall`](#catching-an-error) can catch it. Scripts, Animators, Skins, Net
Sync, UI, Cameras, Tilemaps, Foliage, Water, Joints and every other kind
cannot be added or removed: spawn a prefab that has one, or disable its
object. A Vehicle's Rigid Body cannot be removed.

**Meshes, textures and sounds.** A component can use only what Play already
holds, since a build carries nothing else:

- a mesh, texture or sound used by a component in this scene or in a prefab
  its scripts can spawn, on an enabled object or not;
- a sound in a `"sound"` property: `{ clip = properties.chime }`;
- a material in an `"asset"` property: `{ material = properties.gold }`.

Name a mesh or texture by its asset ID, as in
`geometry = { type = "imported", asset = properties.mesh_id }`. An asset that
is not held is refused by name. A Physics Material must be one that a Collider
in the scene uses.

**What a removal ends.** A handle to a removed component raises an error that
says so. An Audio Source stops. A Trail and a Particle System disappear with
what they had drawn. When a Rigid Body goes, so do the Joints on its object
and the Joints connected to it, as when an object is destroyed. A Timeline
drops the sounds and keys that name the component. Removing a Collider gives
no `on_collision_exit` or `on_trigger_exit`.

**What other objects keep.** Bodies keep their velocities, sounds, particle
systems, trails and Animators carry on, and a pair that is touching does not
enter again.

**Lighting.** A scene with no light and no ambient light is lit evenly. Its
first Light, added or not, ends that.

**Saves, networks and the editor.** A save does not record added or removed
components. Save what the script needs from `on_save` and add the component
again in `on_load`; an object restored during Play keeps the components it has
then. In a networked game the change is made only in the game whose script
made it: run the same call on each player's copy. In editor Play the
Hierarchy icon follows the components an object has now, the Inspector shows
an added component read-only, and Stop takes it away.

**Limits.** A tick accepts 1,000 adds. Past that `add_component` returns `nil`
and the Console has one warning. Added components count toward the 100,000
spawned objects and components a scene can hold. Every tick that adds, removes,
spawns or destroys rebuilds the scene once, however many changes it makes, so
make the changes together where you can.

### Script

`Object:script` gets another script on an object. Call the functions it
offers and read its properties, like Unity's `GetComponent<Door>().Open()`.
The [Script Calls sample](../examples/content/script-calls/README.md) has a
lever that opens a door and a camera that follows in `on_late_update`.

A script offers functions by returning them in `functions`. Each receives
the script's own `properties` and `host`, then the caller's arguments:

```lua
-- Assets/Door.lua
local open = false
return {
    functions = {
        open = function(properties, host, by)
            open = true
            host.log("Opened by " .. by)
        end,
        is_open = function() return open end,
    },
}
```

```lua
-- Assets/Lever.lua: point the door property at the door's object
local door
return {
    properties = { door = "object" },
    on_start = function(transform, properties, host)
        door = properties.door:script("Door")
    end,
    on_trigger_enter = function(transform, properties, other, host)
        if not door:call("is_open") then door:call("open", host.self.name) end
    end,
}
```

| Signature | Behavior and limits |
| --- | --- |
| `Script:call(name, ...)` | Runs the script's function `name` now and returns its results. It runs as that script: `host.self` is its object, its `Object:set_transform` writes apply in call order, and the profiler counts its time as a `Script:call` row for it. |
| `Script.properties` | A read-only view of the script's current properties. A table reads as a copy; a function or coroutine reads as `nil`. Assigning to it raises an error. |
| `Script.object` | The script's Object. |
| `Script.enabled` | Whether the Script component is enabled. |

Arguments and results are copied under the event payload rules in
[Coroutines, events and logs](#coroutines-events-and-logs): an Object
handle can be passed, but a function, a Script handle or a table with a
metatable cannot, and changing a returned table does not change the other
script. Calls and `host.emit` share the limit of eight nested levels. A
call uses the caller's instruction budget, and Object reads in the called
function see the same poses as the caller's.

A handle finds its script by component ID each time it is used, so it keeps
working after the script is reloaded. A call raises an error that names the
script and its object when:

- the object is inactive or the Script is disabled;
- the script has not started yet: its `on_start` has not returned, and
  scripts start in component ID order;
- the script uses the legacy `update` or state API and offers no functions;
- it offers no function with that name;
- its object was destroyed, or the handle is from a scene that is no longer
  loaded.

Reading `properties` raises the error for a disabled, legacy or state
script, a destroyed object or an old scene. It works on an inactive object
and before the script's `on_start` has returned. Check `Script.enabled`
and `Script.object.enabled` first when the other script may be off, or
wrap the call in [`pcall`](#catching-an-error). An error inside a called
function that nothing catches fails the tick like any other script error.
The world rolls back and the called script counts as having run, so Play
does not continue until it, the caller and any other script that ran are
replaced or Play restarts. Calls stay inside one game and never
go over the network. A breakpoint in the called function stops there, as
the called script.

A called function cannot wait: `host.wait` or `coroutine.yield` in it raises
an error in the call, which `pcall` can catch. Start a coroutine in the
function to wait there; the call returns at once and the coroutine goes on.

### Light

| Signature | Behavior and limits |
| --- | --- |
| `Light.intensity` | Intensity in `[0, 16]`. |
| `Light.color` | RGB, each channel in `[0, 1]`. |
| `Light.enabled` | Component enabled flag. |
| `Light:set_intensity(value)` | Stages intensity in `[0, 16]`. |
| `Light:set_color({r, g, b})` | Stages three RGB channels in `[0, 1]`. |
| `Light:set_enabled(enabled)` | Stages the Boolean enabled flag. |
| `Light.range` | A point, spot or area light's range, or `nil` on a directional light. |
| `Light.spot_angle` | A spot light's outer half-angle in degrees, or `nil` on other lights. |
| `Light:set_range(range)` | Stages a range in `[0.1, 10000]` on a point, spot or area light. |
| `Light:set_spot_angle(degrees)` | Stages a spot light's outer half-angle in `[1, 90]`; its inner angle is held below it. |
| `Light.width` | A rectangle area light's width in metres, or `nil` on other lights. |
| `Light.height` | A rectangle area light's height in metres, or `nil` on other lights. |
| `Light.radius` | A disc area light's radius in metres, or `nil` on other lights. |
| `Light:set_width(metres)` | Stages a width in `[0.01, 1000]` on a rectangle area light. |
| `Light:set_height(metres)` | Stages a height in `[0.01, 1000]` on a rectangle area light. |
| `Light:set_radius(metres)` | Stages a radius in `[0.01, 500]` on a disc area light. |
| `Light.affects_layers` | Bit `n` is set while the light reaches objects on collision layer `n`; 4294967295 is every layer. |
| `Light:set_affects_layers(layers)` | Stages the collision layers it lights and casts shadows from: a sequence of names, or a mask from `host.layer_mask`. `{}` or 0 lights nothing. |
| `Light.light_shafts` | Whether a Point or Spot Light shows in fog whose Light Shafts are on. |
| `Light:set_light_shafts(on)` | Stages it, `true` or `false`. |
| `Light:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

A Foliage group's object controls all its placements. Use
`Object:set_enabled(enabled)` to show or hide the group during Play. Paint
and erase stored placements in the [terrain guide](guide/physics.md#paint-foliage-on-terrain).

### Lens Flare

`Object:component("LensFlare")` switches a flare during Play. A flare beside a
light also goes out with that light and takes its colour. A flare that is
switched on starts at the full value of how much of its source shows.

| Signature | Behavior and limits |
| --- | --- |
| `LensFlare.enabled` | Component enabled flag, including a change made earlier in this tick. |
| `LensFlare.intensity` | Intensity in `[0, 100]`, including a change made earlier in this tick. |
| `LensFlare:set_enabled(enabled)` | Stages the Boolean enabled flag. |
| `LensFlare:set_intensity(value)` | Stages intensity in `[0, 100]`; raises an error naming the range otherwise. |
| `LensFlare:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

### Light 2D

`Object:component("Light2D")` changes a light on Lit sprites and tilemaps
during Play. Changes show when the tick commits.

| Signature | Behavior and limits |
| --- | --- |
| `Light2D.enabled` | Component enabled flag, including a change made earlier in this tick. |
| `Light2D.intensity` | Intensity in `[0, 100]`. |
| `Light2D.color` | RGB color, each channel in `[0, 1]`. |
| `Light2D.outer_radius` | How far a Point light reaches, in scene units. |
| `Light2D:set_enabled(enabled)` | Stages the Boolean enabled flag. |
| `Light2D:set_intensity(value)` | Stages intensity in `[0, 100]`; raises an error naming the range otherwise. |
| `Light2D:set_color({r, g, b})` | Stages RGB channels in `[0, 1]`. |
| `Light2D:set_outer_radius(value)` | Stages the outer radius in `[0.01, 10000]`. An inner radius past it is cut to it. |
| `Light2D:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

### MeshRenderer

| Signature | Behavior and limits |
| --- | --- |
| `MeshRenderer.tint` | RGBA tint, each channel in `[0, 1]`. |
| `MeshRenderer.enabled` | Component enabled flag. |
| `MeshRenderer:set_tint({r, g, b [, a]})` | Stages RGB or RGBA channels in `[0, 1]`, keeping existing alpha when omitted. |
| `MeshRenderer:set_enabled(enabled)` | Stages the Boolean enabled flag. |
| `MeshRenderer.cast_shadows` | `"on"`, `"off"` or `"shadows_only"`: whether the renderer casts a shadow and whether it is drawn. |
| `MeshRenderer:set_cast_shadows(mode)` | Stages `"on"`, `"off"` or `"shadows_only"`; any other value raises `set_cast_shadows expects "on", "off" or "shadows_only"`. Applies when the tick commits; the end of Play returns the saved value. |
| `MeshRenderer.material` | The asset ID of the material the renderer draws after the last tick, or `nil` without one. |
| `MeshRenderer:set_material(material [, slot])` | Stages a swap to the material with that asset ID, usually an `"asset"` script property. The scene keeps a copy of every material a script property names, so Play and a built game have it; an ID it does not have raises an error naming it. `slot` may only be 1: a Mesh Renderer draws one material, and a model's other materials are on its child objects. Applies when the tick commits. |
| `MeshRenderer:set_material_value(name, value)` | Stages a value for this renderer alone: other renderers using the material and the material file are unchanged. Names: `tint` and `emission_color` (`{r, g, b}` in `[0, 1]`), `opacity` (`[0, 1]`, Blend or Mask materials only), `emission_intensity` (`[0, 1000]`), `metallic` and `occlusion_strength` (`[0, 1]`), `roughness` (`[0, 1]`, Nonmetallic surfaces only), `normal_scale` (`[0, 2]`), `height` (metres in `[0, 1]`, materials with a Height Map only), `coat` and `coat_roughness` (`[0, 1]`, Nonmetallic surfaces without Terrain Layers only), `uv_tiling` and `uv_offset` (`{x, y}`), and the material's shader or graph parameters by name (a number, or a table of the parameter's 2 to 4 numbers). A shader parameter named `height`, `coat` or `coat_roughness` keeps the name. Other names and wrong types raise an error naming the value and what it accepts. Values stay across a swap and apply to the new material. Maps, the shader, its switches and the alpha mode cannot be changed. |
| `MeshRenderer:material_value(name)` | The value after the last tick: this renderer's own when set, else its material's. |
| `MeshRenderer:reset_material_values()` | Stages a return to the material's own values. |
| `MeshRenderer:set_shape(name, weight)` | Stages the weight of the mesh's blend shape with that name, kept from 0 (at rest) to 1. A name the mesh does not have, or a weight that is not finite, raises an error. |
| `MeshRenderer:shape(name)` | The weight after the last tick, whether the scene, a clip or a script set it. A name the mesh does not have raises an error. |
| `MeshRenderer:shape_names()` | A sequence of the names of the mesh's blend shapes, empty when it has none. |
| `MeshRenderer:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

A renderer with its own values draws its own copy of its material, so it
is no longer batched with renderers that share the material. At most
4,096 renderers hold their own values at once. The end of Play and a scene
load return every renderer to its saved material.

A weight a script sets wins over the clips for that tick. While an Animator
plays a clip with a track for the same shape, the clip moves it again on
the next tick, so set it in every `on_update` that should hold it. A shape
no clip moves keeps the weight until a script changes it. Each surface of
a model with several materials is a Mesh Renderer of its own: set the shape
on each. The end of Play returns the saved weights, and
[`host.save.objects`](#save-data) does not keep them.

### Save data

| Signature | Behavior |
| --- | --- |
| `host.save.set(key, value)` | Stage a value in the default slot. |
| `host.save.get(key, default)` | Read the latest staged or committed value. An absent key returns the supplied default or nil. |
| `host.save.delete(key)` | Remove a key from the default slot. |
| `host.save.clear()` | Remove all script data from the default slot. |
| `host.save.slot(name)` | Return a read-only table with the same four functions bound to the named slot. Use dot syntax. |
| `host.save.slots()` | Return a sorted array of save slot names. |
| `host.save.objects(key, objects)` | Stage the state of a list of objects, or of every object with a tag, under `key`. See [Saving the objects in a level](#saving-the-objects-in-a-level). |
| `host.save.restore(key)` | Put the objects saved under `key` back; `false` when nothing is saved there. |
| `host.save.on_upgrade(fn)` | Register `fn(slot, from_version)`, which updates a slot from an older Save Version before its first use. See [Upgrading old saves](#upgrading-old-saves). |
| `host.save.version(slot?)` | The Save Version a slot is at. |
| `host.save.flush()` | Wait up to 5 seconds for what earlier ticks saved to be on disk; `false` when some of it is not. |
| `host.save.edited(slot?)` | Whether a slot's file was changed outside the game. See [Noticing edited saves](#noticing-edited-saves). |

Keys and strings must be UTF-8. Save values can contain booleans, finite
numbers, strings, and nested plain tables. Use string keys for records or
contiguous integer keys starting at 1 for arrays. Each `get` returns a fresh
copy of a saved table. Slot names are case insensitive and use 1–64 ASCII
letters, digits, hyphens, or underscores. Device names are reserved. Each
slot has a 16 MiB limit including its JSON format fields. The default slot
reserves `rot.settings` for engine use. Scripts cannot access that key in
the default slot, and `host.save.clear()` preserves it.

Save changes commit with successful callbacks and survive a restart in a
built game. Editor Play uses its own saves under `.rot-cache/play-saves`.

### Audio mixer

The mixer starts with the volumes in **Project Settings → Audio** and
applies any saved gains for buses that still exist. Committed gain changes
survive scene loads and restarts. A new Play session clears the script pause.

| Signature | Behavior |
| --- | --- |
| `host.audio.set_bus_volume(name, volume)` | Stage a linear gain from 0 to 1. Use the current display name. Names are case-sensitive. |
| `host.audio.bus_volume(name)` | Read the committed gain. During a fade, the level the fade has reached. A write in the same callback leaves the getter unchanged until commit. |
| `host.audio.set_bus_low_pass(name, hz)` | Stage a low-pass filter on a bus: sound above `hz` is muffled. Use 20 to 20000, or `nil` to remove the filter. The change fades in, lasts for the session and is not saved. Master cannot have one. |
| `host.audio.bus_low_pass(name)` | Read the committed cutoff in hertz, or `nil` without a filter. While a snapshot moves the bus, this and the other effect readers give the value reached. |
| `host.audio.set_bus_high_pass(name, hz)` | Stage a high-pass filter on a bus: sound below `hz` is thinned out. Use 20 to 20000, or `nil` to remove the filter. The change fades in, lasts for the session and is not saved. Master cannot have one. |
| `host.audio.bus_high_pass(name)` | Read the committed high-pass cutoff in hertz, or `nil` without a filter. |
| `host.audio.set_bus_reverb(name, amount)` | Stage reverb on a bus: `amount` from 0 to 1 is the share of the bus that rings on, and 0 turns it off. The change fades in, lasts for the session and is not saved. Master cannot have it. Inside an Audio Reverb Zone for the bus, the zone's amount replaces this one; across the zone's Blend Distance the reverb moves from the zone's amount back to this one. |
| `host.audio.bus_reverb(name)` | Read the committed reverb amount: the bus's own, set in Project Settings or by `set_bus_reverb`, not what a zone gives it. |
| `host.audio.set_bus_echo(name, amount)` | Stage an echo on a bus: `amount` from 0 to 1 is the share of the bus that is repeated after its echo time (330 ms unless set), each repeat quieter, and 0 turns it off. The change fades in, lasts for the session and is not saved. Master cannot have it. |
| `host.audio.bus_echo(name)` | Read the committed echo amount. |
| `host.audio.set_bus_reverb_size(name, size)` | Stage how long a bus's reverb rings: 0 is a small room, 1 a long hall, 0.5 the default. The change glides in, lasts for the session and is not saved. Master cannot have it. |
| `host.audio.bus_reverb_size(name)` | Read the committed reverb Size. |
| `host.audio.set_bus_reverb_damping(name, damping)` | Stage how quickly a bus's reverb tail loses its highs, 0 to 1 (0.1 by default). Master cannot have it. |
| `host.audio.bus_reverb_damping(name)` | Read the committed reverb Damping. |
| `host.audio.set_bus_echo_time(name, ms)` | Stage the time from a sound to its first repeat, and between repeats: 20 to 1000 milliseconds (330 by default). The repeats cross over to the new time in 50 ms without a click; repeats already in the echo come at the new time. Master cannot have it. |
| `host.audio.bus_echo_time(name)` | Read the committed echo time in milliseconds. |
| `host.audio.set_bus_echo_feedback(name, db)` | Stage how much quieter each repeat is than the one before: -40 to -1 dB (-7 by default). Master cannot have it. |
| `host.audio.bus_echo_feedback(name)` | Read the committed echo feedback in decibels. |
| `host.audio.set_bus_eq(name, fields)` | Stage a bus's three-band equaliser. `fields` is a table of any of `low_hz`, `low_db`, `mid_hz`, `mid_db`, `mid_octaves`, `high_hz` and `high_db`; fields left out keep their values, or the defaults (200, 0, 1000, 0, 1, 5000, 0) on a bus without one. Frequencies are 20 to 20000 Hz, gains -24 to 24 dB, the width 0.1 to 4 octaves. `nil` removes it. A band at 0 dB changes nothing. Master may have one. |
| `host.audio.bus_eq(name)` | Read the committed equaliser as a table of those seven fields, or `nil` without one. |
| `host.audio.set_bus_compressor(name, fields)` | Stage a bus's compressor. `fields` is a table of any of `threshold_db` (-60 to 0), `ratio` (1 to 20), `attack_ms` (0.1 to 500), `release_ms` (1 to 5000) and `makeup_db` (0 to 24); fields left out keep their values, or the defaults (-18, 4, 10, 150, 0). `nil` removes it. Master may have one. |
| `host.audio.bus_compressor(name)` | Read the committed compressor as a table of those five fields, or `nil` without one. |
| `host.audio.set_paused(paused)` | Stage a Boolean game-audio pause. The UI bus stays active during game pause. |
| `host.audio.fade_bus(name, volume, seconds)` | Move a bus to a gain from 0 to 1 over 0 to 600 seconds, from the level it has reached. The target is saved, not a level on the way. A later `set_bus_volume` or `fade_bus` takes over from where the fade got to. The fade counts real time and waits while game audio is paused, except on Master and UI. |
| `host.audio.set_snapshot(name, seconds)` | Move the mix to the project's mixer snapshot `name` over 0 to 600 seconds. Volumes move as one `fade_bus` a bus: the targets are saved, and a later `set_bus_volume` or `fade_bus` on one bus takes over that bus. Effects the snapshot holds move on the same clock and are not saved: frequencies by ratio, the rest evenly, and the echo time once, at the start. An effect that is off starts or ends at a setting that changes nothing. A later call such as `set_bus_low_pass` takes over its own effect, and the others go on. A snapshot of volumes only leaves effects as they are. A bus added after the snapshot was made is left alone; a bus it names that was removed is passed over. An unknown name is an error that lists the snapshot names. A bus's Duck is not part of a snapshot and scripts cannot read how far it holds a bus down. |
| `host.audio.snapshots()` | Read the names of the project's mixer snapshots as a list, in the order the Audio Mixer shows them. It is empty when there are none. |
| `host.audio.snapshot()` | Read the name of the last snapshot `set_snapshot` switched to, or `nil` before the first in this session. It stays through scene changes, and a later change to one bus does not clear it. It is not saved. |
| `host.audio.crossfade(from, to, seconds [, options])` | Fade the Audio Source `from` out and stop it, and fade `to` in, over 0 to 600 seconds. With `{on = "beat"}` or `{on = "bar"}` both begin on the next [beat or bar](#beat-clock), and `to` starts there from its sound's First Beat, whether or not it was playing. `to` starts from silence if it is stopped, or from its level if it is playing. Both follow equal-power curves, so the total loudness stays level while they cross. `from` and `to` must be different sources. |

Unknown bus names and invalid values raise a Lua error. Mixer changes commit
only when the callback pass succeeds.

### Beat clock

A scene has at most one beat clock. It starts when an Audio Source with
**Sets Beat** on plays a sound that has a tempo in its import settings, or
from a script. See [Play sounds on the beat](guide/audio.md#play-sounds-on-the-beat).

| Signature | Behavior |
| --- | --- |
| `host.audio.beat()` | Returns the bar, the beat in it and the part of that beat that has passed, from 0 to 1. Bars and beats count from 1; the bar is 0 or less before the first beat. Returns `nil` without a clock. |
| `host.audio.tempo()` | The clock's beats a minute now, or `nil` without a clock. |
| `host.audio.start_clock(tempo [, beats_in_bar])` | Start the clock at 20 to 400 beats a minute with 1 to 16 beats in a bar (4 by default), in place of one that runs. Beat 1 of bar 1 is a tenth of a second later, so a sound asked for in the same callback can start on it. |
| `host.audio.stop_clock()` | Stop the clock. Sounds that wait for a beat are dropped; stops and fades that wait happen now. |
| `host.audio.set_tempo(tempo)` | Change the clock's tempo from the next beat. Sounds already asked for keep their beat. Does nothing while an Audio Source sets the beat, or waits to: its `set_pitch` changes the tempo. |

`play`, `stop`, `play_one_shot` and `host.audio.crossfade` take
`{on = "beat"}` or `{on = "bar"}`:

```lua
return {
    on_update = function(_, _, _, host)
        if host.button("drum").pressed then
            host.self:component("AudioSource"):play_one_shot({ on = "beat" })
        end
    end,
    on_beat = function(_, _, bar, beat, host)
        if beat == 1 then host.log("Bar " .. bar) end
    end,
}
```

- A request takes the next beat, or first beat of a bar, at least 0.06
  seconds away. One made later than that, or in the tick of the beat
  itself, takes the one after. The margin is the same at any tick rate.
- Without a clock, the option does nothing: the sound plays now.
- `is_playing` is true while a start waits. A sound that is playing goes on
  until the beat, where it starts again from its First Beat.
- A later `play` on the same source replaces one that waits. One shots do
  not replace each other: each plays.
- `play`, `stop`, `pause`, `fade_in` and `fade_out` without the option take
  effect now and drop what the source has waiting. So do disabling or
  removing the source and changing scene.

What a script reads comes from ticks, so it is the same in a Play Check and
with no sound device. The clock counts real time: Time Scale does not change
it, and it waits while game audio is paused (Time Scale 0 included).
Saves do not keep the clock.

### Localization

The editor steps for the table, languages and fonts are on the
[Translate the game](guide/localization.md) page.

Keep the strings in `strings.csv` at the project root: a `key` column and
one column per language, such as `key,en,fr`. Play and a built game load it
with no script. An empty cell means no string for that language, and a cell may be
quoted to hold commas, quotes and line breaks. A malformed file is one
Console warning in Play, and Build refuses it with the line number. An AI
app can edit the table in shared Undo with `project_localization_inspect`
and `project_localization_edit` in `rot_tools`. Creators can also edit it
under Edit → Project Settings → Localization or in a text editor.
A file holds at most 64 languages and 4,096 keys, keys of 1 to 128 bytes,
and 4 MiB.

A game starts in the first of the player's system languages that has a
column, then in the **Default Language** of Project Settings →
Localization, then in the first column. A language the player chose and
the game saved always wins. A column matches a system language when its
name is a language tag such as `en`, `en-GB`, `pt_BR` or `zh-Hant`
(any case, `-` or `_`): the same tag first, then the same language with
no region, then with another region. A script must agree, and a Chinese
region implies one (Taiwan, Hong Kong and Macao Traditional, others
Simplified). A column named `English` or `Français` is not a tag and is
never picked from the system, though it can be the default. Each system
language is tried in the player's order before the next. On Linux the
system languages are `LANGUAGE`, then the first set of `LC_ALL`,
`LC_MESSAGES` and `LANG`, with `.UTF-8` dropped, and none when that is
`C` or `POSIX`. macOS reads the same variables. Windows supplies the
player's preferred display languages in order.
The list is read once when the game starts. A headless player run,
a Play Check and the Build's check run use no system languages, so their
results never depend on the machine. A key the shown language has no
string for uses the **Fallback Language** when one is set, else the Text's
authored text.

Canvas Text and Input Fields draw with the fonts listed under **Game Fonts**
on the same page, in order, then with the built-in font. The list is kept
as `player.localization.fonts` in `.rot-project.json`: up to 8 `.ttf`,
`.otf` or `.ttc` files inside the project, each at most 64 MiB; a
collection uses its first font. Build packs them into the game's `fonts`
folder. A listed font that is missing or cannot be read is named in the
error output of a built game and on the Localization page, and its characters
come from the next font. Fonts need no script.

A language reads from right to left when its tag says so (`ar`, `he`, `fa`,
`ur` and others, or a script such as `az-Arab`). `player.localization.directions`
in `.rot-project.json` overrules it by column name: `left_to_right`,
`right_to_left` or `automatic`. A Canvas with **Mirror for Right-to-Left** on
is then drawn mirrored; `UiRect.position` and every other place a script
reads or sets stays the authored one. In a string with right-to-left letters
`host.locale.format` puts each value between U+2068 and U+2069, two invisible
characters that keep its order. A string that is one place alone gets none.

Scripts can also register strings with `host.locale.add`, merged over the
file. Every Canvas Text whose **Localization Key** has a string in the
current language shows that string; a Text set with `set_text` keeps the
script's text, and a key the language lacks keeps the authored text. The
languages and the choice last across scene loads. A language chosen with
`host.locale.set` is saved with the game's settings and shown again at the
next launch, when its strings are still known. A built game that has no
save store keeps the choice across Reset only.

| Signature | Behavior |
| --- | --- |
| `host.locale.add(language, strings)` | Stage a table of `key = string` for a language, merged over what it already has. A language name is 1 to 32 bytes, a key 1 to 128 bytes, and a string as long as a Text allows. At most 64 languages of 4,096 strings each. |
| `host.locale.set(language)` | Stage the language to show. It must have strings added. An empty string shows the authored text again. |
| `host.locale.language()` | The current language, including one set earlier in the same callback. Empty before any is set. |
| `host.locale.text(key)` | The current language's string for a key, else the fallback language's, or `nil`. It sees strings and a language staged earlier in the same callback. |
| `host.locale.system()` | A list of the system's languages as it reported them, most preferred first, such as `{"pt_BR", "en"}`. Empty when the system reports none and in runs that do not read it. |
| `host.locale.format(key, values)` | The current language's string for a key with its places filled from `values`, or `nil` when no language has the key. `values` maps names to strings or finite numbers; it may be left out. |
| `host.locale.number(value, options)` | `value` written for the current language, such as `1,234.5` in English and `1 234,5` in French. `options` may be left out or set `style` to `"number"` (the default), `"percent"` or `"duration"`, and `decimals` to a fixed count of fraction digits from 0 to 9. See [Numbers](#numbers). |
| `host.locale.date(value, style, zone)` | A date or time written for the current language. `value` is a number of seconds since 1970 in UTC, or a table of parts. `style` is `"short"` (the default), `"long"`, `"time"` or `"date and time"`. `zone` is `"utc"` (the default), `"local"` or whole minutes from UTC, -1440 to 1440. See [Dates and times](#dates-and-times). |
| `host.locale.date_parts(seconds, zone)` | A table with the `year`, `month`, `day`, `hour`, `minute` and `second` of a number of seconds since 1970, in a zone as for `date`. |
| `host.locale.currency(amount, code)` | An amount of money in the currency's main unit, such as `12.5` for $12.50, written for the current language. `code` is an ISO 4217 code such as `"EUR"`. See [Money](#money). |
| `host.locale.escape(text)` | `text` with `<` and `&` written as `&lt;` and `&amp;`, so a Rich Text draws it as typed. |

Changes commit only when the callback pass succeeds, and the Canvas shows
them from the next drawn frame.

#### Values in strings

A string can carry values. Name each place in braces, such as
`{name} found {count} coins`, and give the values from a script with
`host.locale.format(key, values)` or a Text's `set_values(values)`:

```lua
-- strings.csv: score,{name} found {count} coins,{name} a trouvé {count} pièces
host.log(host.locale.format("score", { name = "Ada", count = 3 }))
host.self:component("UiText"):set_values({ name = "Ada", count = 3 })
```

A place name is 1 to 64 letters, digits, `_` or `.`, and a string takes at
most 64 values. Spaces inside the braces are ignored. `{action:jump}` is not
a value: see [Prompt names](#prompt-names). Write `\{`, `\}` or
`\\` for a brace or a backslash; any other backslash is kept. A string with
values is filled only when values are given, so a cell with braces shows as
written until a script gives it values. A place with no value is shown as
written, such as `{name}`, and a malformed string, such as one with a `{`
that is never closed, is shown exactly as written. Either is reported once
per session as a Console warning that names the key and the language. The
result is cut at 16 KiB. A value with a wrong name or type is the script's
error.

#### Plurals

A plural place chooses a form by a whole number and the shown language's
plural rules. `#` in a form is the number, and `\#` writes `#`:

```text
key,en,fr,ru
coins,"{count, plural, =0 {No coins} one {# coin} other {# coins}}","{count, plural, one {# pièce} other {# pièces}}","{count, plural, one {# монета} few {# монеты} many {# монет} other {# монеты}}"
```

```lua
host.self:component("UiText"):set_values({ count = 3 })
```

The forms are `zero`, `one`, `two`, `few`, `many` and `other`, plus `=N`
for one exact number. `other` is required. An exact number is tried first,
then the language's category, then `other`, so a form the language does
not use is never chosen. Use `=0` for exactly zero: only Arabic has a
`zero` category. A cell with commas needs quotes in `strings.csv`. Forms can hold places and other plural places,
four deep.

Rules are built in for Arabic (`ar`), Chinese (`zh`), Czech (`cs`), Dutch
(`nl`), English (`en`), Finnish (`fi`), French (`fr`), German (`de`),
Indonesian (`id`), Italian (`it`), Japanese (`ja`), Korean (`ko`), Polish
(`pl`), Portuguese (`pt`; `pt-PT` has its own), Russian (`ru`), Slovak
(`sk`), Spanish (`es`), Swedish (`sv`), Thai (`th`), Turkish (`tr`),
Ukrainian (`uk`) and Vietnamese (`vi`). The language is read from the
column name as a tag, so `fr-CA` uses French; any other language, and a
column name that is not a tag, uses `other`. Only whole numbers choose a
form. A value that is not one, such as `1.5` or `"many"`, uses `other`
and is reported like a missing value. A string from the fallback language
uses the shown language's rules.

#### Numbers

A place can name a style: `{score, number}`, `{share, percent}` or
`{left, duration}`. The value is then written for the shown language, and a
plain `{score}` is still written as before, such as `1234.5`. `#` in a
plural form stays plain too, so write `{count, number}` in the form to group
it:

```text
key,en,fr
coins,"{count, plural, one {{count, number} coin} other {{count, number} coins}}","{count, plural, one {{count, number} pièce} other {{count, number} pièces}}"
```

```lua
host.log(host.locale.number(1234.5))                      -- 1,234.5 in English
host.log(host.locale.number(0.25, { style = "percent" })) -- 25%
host.log(host.locale.number(65, { style = "duration" }))  -- 1:05
```

- **number** groups thousands and shows up to 3 fraction digits, dropping
  trailing zeros. **percent** multiplies by 100 and shows none.
  `host.locale.number` can fix the count with `decimals`, 0 to 9, which
  keeps trailing zeros: `number(2, { decimals = 2 })` is `2.00`.
- **duration** writes seconds as `m:ss`, or `h:mm:ss` from an hour, counting
  whole seconds toward zero: `65.9` is `1:05`.
- Rounding is half away from zero on the shortest decimal form of the value,
  so `0.125` to two places is `0.13` and `2.5` to none is `3`.
- `NaN` prints `NaN`, infinities `∞` and `-∞`; minus zero prints `0`. Whole
  numbers print exactly; a fraction beyond 2^53 prints its shortest digits
  followed by zeros. The minus sign is `-` in every language.
- The marks come from a table for the languages that have plural rules:
  - `,` and `.`: English, Arabic (with Western digits), Chinese, Japanese,
    Korean and Thai.
  - `.` and `,`: German, Dutch, Italian, Indonesian, Vietnamese, Turkish,
    Brazilian Portuguese, and Spanish, which writes four digits whole
    (`1234`, `12.345`).
  - A no-break space and `,`: French, Swedish, Finnish, Russian, Ukrainian,
    Czech, Slovak, and Polish and `pt-PT`, which write four digits whole.
    French uses a no-break space where its custom is a narrow one, which
    the built-in font lacks.
  - The percent sign follows a no-break space in French, German, Spanish,
    Swedish, Finnish, Russian, Czech and Slovak, comes first in Turkish
    (`%45`), and follows the number directly elsewhere.
  - Any other language, and a column name that is not a tag, uses English.
- A value that is not a number, such as `"many"`, is written as given and
  reported once. A style that is not one of these, such as
  `{score, numbr}`, makes the string malformed: it shows as written and is
  reported.

Nothing asks the operating system, so a number reads the same on every
machine.

#### Dates and times

A place can write a date: `{when, date}`, or with a style after another
comma, such as `{when, date, long}` or `{when, date, date and time}`:

```lua
local at = 1796828759                                     -- in UTC
host.log(host.locale.date(at))                            -- 12/9/2026 in English
host.log(host.locale.date(at, "long"))                    -- 9 décembre 2026 in French
host.log(host.locale.date(at, "date and time", "local"))  -- the player's clock
host.log(host.locale.date({ year = 2024, month = 2, day = 29 }, "long"))
```

- **short** is in numbers with the whole year, **long** has the month's name,
  **time** has hours and minutes, and **date and time** is short with time.
- A table of parts needs `year`, `month` and `day`; `hour`, `minute` and
  `second` are 0 when left out. It is written as it is and takes no zone.
- Years are 1 to 9999 in the Gregorian calendar, also before 1582. Seconds
  before 1970 are negative, and a fraction counts down to the whole second.
- In a string a value is seconds in UTC or a table of parts. For the player's
  time give the parts: `{ when = host.locale.date_parts(at, "local") }`.
- `"local"` is the player's time zone, read once when the game starts. On
  Linux and macOS it is `TZ`, else `/etc/localtime`, with the summer time of
  the date written. On Windows it is the computer's offset now, for every
  date. A zone that cannot be read is UTC.
- A headless player run, a Play Check and the Build's check run have no local
  zone: `"local"` is UTC there, so what they record never depends on the
  machine. A game that puts local time into its own state still differs from
  one player to the next.
- Scripts have no clock to ask for today's date.

#### Money

`{price, currency, EUR}` writes an amount in a string. The language chooses
the symbol, its side, a space and the marks; the currency chooses the
decimals, such as none for `JPY` and three for `KWD`:

```lua
host.log(host.locale.currency(1234.5, "EUR")) -- €1,234.50 in English
host.log(host.locale.currency(1234.5, "EUR")) -- 1.234,50 € in German
host.log(host.locale.currency(-500, "JPY"))   -- -¥500 in English
```

- Rounding is half away from zero on the amount's shortest decimal form, as
  for numbers: `1.005` is `1.01` and `-0.125` is `-0.13`.
- Keep prices in whole cents in a script and divide only to show them; sums
  of fractions such as `0.1 + 0.2` drift.
- A code is three letters. One the tables do not list is written as itself
  with 2 decimals. Nothing converts one currency to another.
- The decimals are those in use, from CLDR, not ISO 4217's: Colombian pesos,
  Hungarian forints and Indonesian rupiah are written with none.

Dates and money are written for the languages that have plural rules, from
tables copied from [Unicode CLDR 49](https://cldr.unicode.org/); nobody who
reads these languages has reviewed them. Portuguese has one row for Brazil and
one for Portugal; every other region uses its language's row, so `en-GB` is
written as `en`. Any other language uses English. Digits are Western in every
language, and a narrow no-break space is written as a no-break space.

### Graphics quality

A game starts at the **Quality** level set in Project Settings → Player.
Low, Medium and High each set anti-aliasing, a render scale, the largest Sun
shadow map, a LOD bias and the most a scene's Light Shafts and Screen Reflections take; Default uses the project's **Render Scale** and
the renderer's own values. A settings menu can change the level or the
render scale while the game runs. The choice is saved with the game's
settings, like rebinding, and used again at the next launch. A built game
that has no save store keeps the choice across Reset only.

| Signature | Behavior |
| --- | --- |
| `host.quality.get()` | A table: `level` (`"Default"`, `"Low"`, `"Medium"` or `"High"`), `render_scale`, `anti_aliasing` (samples, or `nil` for the renderer's own), `shadow_resolution` (pixels, or `nil` for each light's own), `lod_bias`, and `light_shafts` and `screen_reflections` (the most a scene's take: `"Off"`, `"Low"`, `"Medium"` or `"High"`, or `nil` for the scene's own). It counts a change made earlier in the same callback. |
| `host.quality.set(name)` | Stage a level by name, in any case: `"Low"`, `"Medium"`, `"High"` or `"Default"`. The level's own render scale comes with it. Any other name errors with `Unknown quality level`. |
| `host.quality.set_render_scale(value)` | Stage a render scale from 0.5 to 1 over the current level's, until the next `set`. Anything else errors with `Render scale must be a number from 0.5 to 1`. |

A change commits when the callback pass succeeds and is drawn from the next
frame. Game UI stays at full resolution at every scale. Anti-aliasing
changes while the game runs for scenes with an HDR display profile; a scene
with the legacy display keeps the samples it started with until the game
restarts.

### Window and resolution

A settings menu can read the window and the sizes worth offering. The
answer is the window at the start of the tick. A run without a window
(a headless run, a Play Check, a replay or a test) always reads the same
fixed window: Windowed, 1280 × 720, on a 1920 × 1080 display, refresh
rate `nil`, vertical sync on. Reading it never changes the game, and
`get()` there does not follow `set`. A built game remembers the choice: each `set` is saved
with the player's other settings (beside quality and rebinding, in the
same file, written the same atomic way) and the next launch opens with it
before the first frame. A saved size larger than the display falls back
to the project's **Initial Window Size**, clamped to the display. When the
desktop does not confirm a mode switch within 2 seconds, the window stays
as the desktop left it and the mode the desktop reports is saved instead,
so the next launch does not ask again. **F11** saves the mode it switches to once the desktop
confirms it, so the saved choice and the window agree. In editor Play the
calls succeed and
are recorded: the Game view's top line shows what was asked for, and the
editor's window is never resized, moved or made fullscreen.

Modes are **Windowed** and **Borderless** (a borderless window covering
the display). Exclusive fullscreen, a change of the display's video mode,
is not offered: the windowing library ignores it on Linux Wayland, and the
fullscreen request the player uses only asks for borderless. Vertical sync
on asks the GPU for a present mode that waits for the display (FIFO
relaxed, else FIFO); off asks for one that does not (immediate, else
mailbox, else FIFO when the display offers nothing else, which is in
effect on). A compositor that syncs every window, as Wayland compositors
do, still shows frames without tearing when it is off.

| Signature | Behavior |
| --- | --- |
| `host.window.get()` | A table: `mode` (`"Windowed"` or `"Borderless"`), `width` and `height` of the window in pixels, `display_width` and `display_height`, `refresh_rate` (hertz, or `nil` where the platform does not say; it is always `nil` in this version) and `vsync` (`true` or `false`). Cheap enough to call every tick. |
| `host.window.resolutions()` | An array of `{width, height}` tables: the sizes from 800 × 600, 960 × 540, 1024 × 768, 1280 × 720, 1280 × 800, 1366 × 768, 1440 × 900, 1600 × 900, 1680 × 1050, 1920 × 1080, 1920 × 1200, 2560 × 1080, 2560 × 1440, 3440 × 1440, 3840 × 2160 and 5120 × 2880 that fit the display in both directions, plus the display's own size, sorted by width then height, without duplicates. The same display always gives the same list. |
| `host.window.set(options)` | Ask for a window. `options` is a table with any of `mode` (`"Windowed"` or `"Borderless"`, in any case), `width` and `height` (whole numbers from 1 to 16384, given together) and `vsync` (`true` or `false`). Fields left out keep their value. A size is the windowed size: it is kept to at least 800 × 540 and at most the display, and Borderless always covers the display, keeping the size for the next time the game is windowed. The host applies the request between frames, at most once a frame; several calls before then merge, the later fields winning. Nothing else in the game changes: its state, GPU resources and input bindings stay as they are. Refusals are errors that name the problem, such as `Unknown window mode "Fullscreen"; use Windowed or Borderless`, `host.window.set: width must be a whole number from 1 to 16384`, `host.window.set: give width and height together`, `host.window.set: vsync must be true or false` and `host.window.set: unknown field "fullscreen"; use mode, width, height or vsync`. A refused call or a callback that errors asks for nothing. |
| `host.window.reset()` | Return to the project's window (Project Settings → Player: **Window Mode** and **Initial Window Size**, vertical sync on) and clear the saved choice. Applied like `set`; a `set` after it in the same frame applies over it. |

### Post-processing

A script can read and change the scene's post-processing while the game
runs, for example to fade the colour out when the player is hurt. The names,
ranges and choices are the scene file's, as in the **Post-Processing**
section of the Scene Display dialog and `scene_display_set`; see
[Post-processing](guide/look.md#post-processing) in the guide.

| Signature | Behavior |
| --- | --- |
| `host.post.get()` | A table of tables keyed like the scene file: `grading.saturation`, `bloom.enabled`, `film_grain.strength`, `color_lookup.texture` (an ID or `nil`), and `anti_aliasing` at the top. It counts values set earlier in the same callback; during a blend it returns the value now. A scene without post-processing reads the Inspector's defaults. |
| `host.post.set(values, seconds)` | Stage values from a table such as `{grading = {saturation = 0}}`. Numbers blend from their current value over `seconds` of game time (default 0: at once); on/off values and choices switch at once. A wrong value refuses the whole call with a named error, such as `host.post.set: grading.saturation must be a number from 0 to 2` or `host.post.set: unknown value "grading.sharpness"`. `color_lookup.texture` is chosen in the Inspector; scripts can set `color_lookup.strength`. |

Values commit when the callback pass succeeds and are drawn from the next
frame. A blend advances with game time, so it pauses with the game, follows
the time scale and repeats exactly in a replay. Values a script set last
until the scene is left, Reset, or Play stops; they are never written to the
scene file. If the Inspector changes post-processing during Play, the names
a script set keep the script's values and every other name takes the
Inspector's. Setting a value in a scene with post-processing off turns it on
with the Inspector's defaults for the rest. `host.post.get` returns the
values before [Post Process Volumes](guide/look.md#post-process-volumes),
which each camera applies over them while it is inside a volume.

### Wind

A script can read and change the scene's Wind while the game runs, for
example to raise a gust before a storm. Foliage with a **Wind Response**
sways in it; see [Hide distant plants and sway them in the
wind](guide/terrain.md#hide-distant-plants-and-sway-them-in-the-wind).
The names and ranges are the scene file's, as in Scene Display and
`scene_display_set`.

| Signature | Behavior |
| --- | --- |
| `host.wind.get()` | A table: `direction` (degrees the wind blows toward: 0 is +X, 90 is +Z), `strength` (0 to 1; 0 is calm) and `speed` (sways per second, 0 to 10). It counts a value set earlier in the same callback. A scene without a Wind reads `0`, `0` and `1`. |
| `host.wind.set(values)` | Stage any of `direction`, `strength` and `speed` from a table such as `{strength = 0.3}`; the others keep their current values. A wrong value refuses the whole call with a named error, such as `host.wind.set: wind.strength must be a number from 0 to 1` or `host.wind.set: unknown value "gust"; use direction, strength or speed`. |
| `host.wind.at(position)` | The wind at a world point as `{x, y, z}`: a direction times a strength, as Dynamic bodies and particles feel it this tick. It is the scene's Wind, which swells and sinks between nothing and its full strength, and every enabled [Wind Zone](guide/physics.md#blow-with-a-wind-zone) there, where the zones were when the callback pass began. `position` is three finite numbers. |

A body or particle whose **Wind** is 1 speeds up by 10 units a second each
second in wind of strength 1. To switch a Wind Zone, switch its object with
`set_enabled`; to aim it, turn the object.

A change commits when the callback pass succeeds and is drawn from the next
frame, and bodies and particles feel it from the next tick. It lasts until
the scene is left, Reset, or Play stops, and is never written to the scene
file. The sway follows game time, so it pauses with the game and repeats
exactly in a replay.

### Shader Values

Shader Values are the project's named values that any material shader reads
as `shared.name`, such as one `wetness` that darkens every ground material
at once. **Edit › Project Settings… › Shader Values** lists up to eight, each
with a name, a type and a default; see [Values every material can
read](guide/look.md#values-every-material-can-read).

| Signature | Behavior |
| --- | --- |
| `host.shader.get(name)` | The value now: a number, or a table of 2 to 4 numbers for a Vector or a Color (`{red, green, blue}`, linear). It counts a value set earlier in the same callback. |
| `host.shader.set(name, value)` | Stage a new value: a number, or a table with as many numbers as the value's type has. The last set in a tick wins. |

A change commits when the callback pass succeeds, and every material that
reads the value shows it in the next frame. It holds until it is set again,
through scene loads too, and returns to its default when Play starts or
stops. Saves do not store it: a game that wants it back sets it after
loading. A Timeline cannot key one. In a network session each game has its
own; to change one for all, send a message and set it in each game.

An unknown name, a number that is not finite or the wrong count of numbers
raises an error naming the value, such as `host.shader.set: "wetnes" is not
a Shader Value; use wetness, sun_tint`.

### Audio Source

Use `host.self:component("AudioSource")` to get the first source, or pass the
component ID as the second argument. Setters and transport actions publish
when the callback's tick commits. Getters read the committed source state
from the start of the tick. The assigned clip uses its asset's
[Compression and Load Type settings](guide/assets.md#choose-how-sound-is-packaged)
in a built game.

| Signature | Behavior |
| --- | --- |
| `AudioSource.is_playing` | True while the source transport is playing. |
| `AudioSource.volume` | Current linear volume from 0 to 1. During a fade, the level the fade has reached. |
| `AudioSource.pitch` | Current playback rate from 0.1 to 3. |
| `AudioSource.looping` | Whether the source repeats. |
| `AudioSource.doppler` | How much motion toward or away from the listener shifts the pitch, from 0 (off) to 5; 1 is true to life. |
| `AudioSource.occlusion` | How much a collider between the source and the listener lowers and muffles it, from 0 (off) to 1. |
| `AudioSource:play([options])` | Start the assigned clip, or resume a paused source. Calling Play on an already playing source restarts the clip. `{on = "beat"}` or `{on = "bar"}` starts it on the next [beat or bar](#beat-clock), from its First Beat. |
| `AudioSource:stop([options])` | Stop and rewind the source, now or with `{on = "beat"}` or `{on = "bar"}` on the next [beat or bar](#beat-clock). Volume, pitch and loop settings stay in effect. |
| `AudioSource:pause()` | Pause the source at its current position. |
| `AudioSource:set_volume(volume)` | Set linear volume from 0 to 1. |
| `AudioSource:set_pitch(pitch)` | Set playback rate from 0.1 to 3. |
| `AudioSource:set_looping(looping)` | Set whether the source repeats. |
| `AudioSource:set_doppler(doppler)` | Set the Doppler from 0 to 5. The shift itself is worked out each tick for the sound output only; no script reads it. |
| `AudioSource:set_occlusion(occlusion)` | Set the Occlusion from 0 to 1. Whether a wall is in the way is worked out for the sound output only; no script reads it. |
| `AudioSource:play_one_shot([volume] [, options])` | Play the assigned clip once alongside the source. The optional volume multiplier is 0 to 1 and defaults to 1. `options` takes `volume` too, and `on = "beat"` or `on = "bar"` to play on the next [beat or bar](#beat-clock). |
| `AudioSource:fade_in(seconds)` | Start the source from silence, or resume it if paused, and raise it to its volume over 0 to 600 seconds. On a playing source the fade starts from the level it has reached. |
| `AudioSource:fade_out(seconds)` | Lower the source to silence over 0 to 600 seconds, then stop and rewind it. Its volume is kept for the next play. |
| `AudioSource:fade_to(volume, seconds)` | Move the source to a new volume from 0 to 1 over 0 to 600 seconds. On a stopped source it sets the volume. |
| `AudioSource:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

A fade changes the level every sample and starts from the level already
reached, so a new fade, `set_volume`, `play` or `stop` takes over from an
earlier one without a jump. `set_volume` ends a fade at the new volume,
`play` on a playing source restarts it at its volume, and `stop` ends the
fade and stops at once. A paused source holds its fade, and the fade goes on
when it resumes. Fades count real time: Time Scale does not change them, and
they wait while game audio is paused (Time Scale 0 included), except on
the UI bus.

The first enabled Audio Listener in Hierarchy order supplies the listener
pose. When no listener is enabled, the active Game camera supplies it. Paused manual Steps stay
silent. When the output has 64 active voices, it can replace its quietest
one-shot to admit a new voice.

### Particle System

Use `host.self:component("ParticleSystem")` to get the first system, or pass
its component ID as the second argument. Commands take effect when the
callback commits, and the getter reads the state at callback start.

| Signature | Behavior |
| --- | --- |
| `ParticleSystem.is_playing` | True while automatic emission is active. |
| `ParticleSystem:play()` | Start automatic emission from time zero. A playing system keeps its current progress. |
| `ParticleSystem:stop()` | Stop automatic emission and let existing particles finish their lifetimes. |
| `ParticleSystem:emit(count)` | Emit an integer number of particles from 0 to 1,000,000, including while automatic emission is stopped. Emission fills only available capacity. |
| `ParticleSystem:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

The system's Max Particles and the scene-wide safety ceiling of 1,000,000
live particles apply to both scripted and automatic emission. Systems that
draw meshes also share a limit of 20,000 live particles a scene. Emission
time and particle ages use scaled simulation time. Explicit calls can
emit during a paused UI callback. Particles a script emits fire the
system's sub emitters like any others. Scripts get no callback when a
particle dies. A system with **Simulate on GPU** on counts toward a limit of
its own, 2,000,000 live particles a scene; its object hears no
`on_particle_hit`, and see [what else it leaves
out](guide/particles.md#use-hundreds-of-thousands).

A script on the object of a Particle System with **Collide With World**
on may define `on_particle_hit(transform, properties, hit, host)`. It runs
once for each hit, before `on_update` of the tick after the hit, in a
fixed order: systems by component ID, then particles in the order they
were emitted, then the object's scripts in their order. `hit.position`
is the world-space point the particle hit and `hit.normal` the surface
normal there, each a 1-based sequence of three numbers. `hit.object` is
an Object handle for what was hit and `hit.object_id` its ID; both are
`nil` if that object is gone. A particle resting on a surface hits it
every tick, so give the system some **Lifetime Loss** when only first
contacts matter.

```lua
return {
  on_particle_hit = function(transform, properties, hit, host)
    if hit.object_id == "floor" then
      host.log("splash at " .. hit.position[1] .. ", " .. hit.position[3])
    end
  end,
}
```

A scene delivers at most 4,096 hits a tick across all systems. Further
hits that tick are dropped and counted, and the Console warns once a Play.
A system whose object has no `on_particle_hit` keeps no hits and costs
nothing more. Editor Play and built games deliver the same hits in the
same order.

### Line Renderer

Use `host.self:component("LineRenderer")`, or pass its component ID as the
second argument. A point is a table `{x, y, z}` in the object's space, or
in world space when the line uses world space. Changes take effect when
the callback commits, also from a UI callback while time is paused, and
the values read the state at callback start. They last for the rest
of Play; an edit to the component in the Inspector resets them. A save by
`host.save.objects` does not hold them, so set them again in `on_load`.

| Signature | Behavior |
| --- | --- |
| `LineRenderer.point_count` | The number of points the line runs through. |
| `LineRenderer:set_points(points)` | Replace the points with a list of 2 to 256 points, each coordinate within 1,000,000. |
| `LineRenderer:set_point(index, point)` | Move one point; `index` counts from 1 to `point_count`. |
| `LineRenderer.width_scale` | What a script multiplies the width by, 1 at first. |
| `LineRenderer.color` | The `{r, g, b, a}` a script multiplies the colors by, all 1 at first. |
| `LineRenderer.texture_offset` | How far a script moved the texture, 0 at first. |
| `LineRenderer:set_width_scale(scale)` | Multiply the width all along the ribbon by 0 to 1,000, round ends included. |
| `LineRenderer:set_color({r, g, b[, a]})` | Multiply the colors along the ribbon, each channel 0 to 1. A left-out alpha stays as it is. |
| `LineRenderer:set_texture_offset(offset)` | Move the texture on by this many of its own lengths, as Scroll does and on top of it. A ribbon without a texture shows no change. |
| `LineRenderer:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

### Trail Renderer

Use `host.self:component("TrailRenderer")`, or pass its component ID as the
second argument. Changes take effect when the callback commits, and the
values read the state at callback start. They last for the rest of Play; an
edit to the component in the Inspector resets them. A save by
`host.save.objects` does not hold them, so set them again in `on_load`. A
trail records its object on the scaled simulation clock and draws only in
Play.

| Signature | Behavior |
| --- | --- |
| `TrailRenderer.emitting` | Whether the trail adds points as the object moves. |
| `TrailRenderer:set_emitting(on)` | Start or stop adding points for the rest of Play; a stopped trail shortens to nothing. An edit to the component in the Inspector resets it. |
| `TrailRenderer.width_scale` | What a script multiplies the width by, 1 at first. |
| `TrailRenderer.color` | The `{r, g, b, a}` a script multiplies the colors by, all 1 at first. |
| `TrailRenderer.texture_offset` | How far a script moved the texture, 0 at first. |
| `TrailRenderer:set_width_scale(scale)` | Multiply the width all along the ribbon by 0 to 1,000, round ends included. |
| `TrailRenderer:set_color({r, g, b[, a]})` | Multiply the colors along the ribbon, each channel 0 to 1. A left-out alpha stays as it is. |
| `TrailRenderer:set_texture_offset(offset)` | Move the texture on by this many of its own lengths, as Scroll does and on top of it. A ribbon without a texture shows no change. |
| `TrailRenderer:clear()` | Remove the trail drawn so far. While emitting, a new trail starts from where the object is. |
| `TrailRenderer:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

Line and Trail Renderer commands share the Particle System limit of 4,096
commands a tick.

### Sprite Renderer

Use `host.self:component("SpriteRenderer")`, or pass its component ID as the
second argument. Frames count from 0: the frames cut in the Sprite Editor,
or without any the sheet's cells, left to right, then top to bottom.
Changes take effect when the callback commits; the getters read the state
at callback start.

| Signature | Behavior |
| --- | --- |
| `SpriteRenderer.frame` | The frame shown. |
| `SpriteRenderer.is_playing` | True while a clip or the Animation is playing. |
| `SpriteRenderer.clip` | The name of the clip playing or last played, or `nil` for the Animation or none. |
| `SpriteRenderer:set_frame(frame)` | Show a frame from 0 to the last one. A playing clip continues from that frame, or from its frame nearest to it. |
| `SpriteRenderer:play([name])` | With a name, play that clip from its first frame; the clip already playing goes on. An unknown name is an error naming the clip and the object. Without a name, play the current clip, else the Animation: it resumes, or starts over when it shows another frame or a one-shot finished. With neither it does nothing. |
| `SpriteRenderer:stop()` | Stop on the current frame. |
| `SpriteRenderer:set_flip(x, y)` | Mirror the sprite left to right and top to bottom, replacing Flip X and Flip Y. A cut frame mirrors about its pivot. |
| `SpriteRenderer:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

Clips step on the fixed tick by whole frames and follow the time scale. A
Loop clip starts over after its last frame, a Ping Pong clip runs back to
its first frame without repeating either end, and a Once clip stops and
holds its last frame. The Default Clip plays when Play starts.

### Tilemap

Use `host.self:component("Tilemap")`, or pass its component ID as the second
argument. Cells count from 0 at the map's bottom-left corner.

Cells a script sets in Play or in a built game are applied after the tick's
callbacks: the picture and the colliders change together, and every Tilemap
the tick changed is rebuilt once. Scripts may set at most 4096 cells per
tick across all Tilemaps. A cell or tile off the map raises an error that
names the call, the cell or tile and the map. Changed cells are not saved:
like moved objects, Play and a built game start again from the scene's
cells. A script that wants them kept stores them with
`host.save` and sets them again in `on_start`.

Each call takes an optional layer name last. Without one it uses the map's
first layer; a name the map does not have raises an error that lists its
layers. Hidden layers can be read and set.

| Signature | Behavior |
| --- | --- |
| `Tilemap:get_cell(x, y [, layer])` | The tile in a cell, including a change set earlier in this tick: 0 when empty or outside the map, otherwise n for the sheet's cell n − 1, counted left to right, then top to bottom. An animated tile reads as the tile painted, never the frame shown. |
| `Tilemap:set_cell(x, y, tile [, layer])` | Sets one cell to `tile`, from 0 (empty) to the sheet's Columns × Rows. `x`, `y` and `tile` are whole numbers. |
| `Tilemap:set_cells(x0, y0, x1, y1, tile [, layer])` | Sets every cell of the rectangle with corners (x0, y0) and (x1, y1), both inside the map, to `tile`. |

### Water

Use `host.find("pond"):component("Water")`, or pass its component ID as
the second argument. The fields read the authored values.

| Signature | Behavior |
| --- | --- |
| `Water:height_at(x, z)` | The world height of the surface at world `x`, `z` now: the object's height plus the waves the shader draws at `host.time()`, within **Wave Height** of it. Set an object's height to it to float the object. |
| `Water:contains(x, y, z)` | Whether a world point is under water now: inside **Size X** and **Size Z**, below the waves at `host.time()` and above **Depth**. It answers the same whether **Underwater** is on or off, and `false` while the component or its object is off. |
| `Water.size` | `{x, z}` in scene units, before the object's scale. |
| `Water.color` | Shallow water colour, `{r, g, b}` in `[0, 1]`. |
| `Water.deep_color` | Colour where the ground is far below, `{r, g, b}` in `[0, 1]`. |
| `Water.clarity` | Metres of depth at which the colour reaches `deep_color`. |
| `Water.shore_fade` | Metres of depth over which the edge fades in; 0 is a hard edge. |
| `Water.opacity` | `[0, 1]`. |
| `Water.smoothness` | `[0, 1]`. |
| `Water.wave_height` | Scene units the waves rise and fall. |
| `Water.wave_length` | Scene units from crest to crest of the longest wave. |
| `Water.wave_speed` | Scene units per second. |
| `Water.direction` | Degrees the waves travel: 0 is +X, 90 is +Z. |
| `Water.foam` | Metres of depth the shore foam line covers; 0 is none. |
| `Water.foam_color` | Foam colour, `{r, g, b}` in `[0, 1]`. |
| `Water.whitecaps` | `[0, 1]`, the top fraction of the waves' rise that foams. |
| `Water.depth` | Metres of water below the surface, before the object's scale. |
| `Water.underwater` | Whether a camera below the waves sees through the water. |
| `Water.underwater_color` | What the view fades to under water, `{r, g, b}` in `[0, 1]`. |
| `Water.underwater_visibility` | Metres of water through which 5% of the view is left. |
| `Water.underwater_distortion` | `[0, 1]`, how much the view bends and wavers under water. |

### UI Text and Image

Use `host.find("coin-counter"):component("UiText")` or
`host.find("health-bar"):component("UiImage")`. The optional second argument
selects a component by ID. Setters stage values for the end of the tick.
Text, colour and fill getters read the last committed frame.

| Signature | Behavior |
| --- | --- |
| `UiText.text` | The current UTF-8 text. |
| `UiText.color` | The current RGBA colour, `{r, g, b, a}` each in 0 to 1, as of the last committed frame. |
| `UiText:set_text(text)` | Stages up to 16 KiB of UTF-8 text. |
| `UiText:set_values(values)` | Stages values for the places in the string of the Text's **Localization Key**, shown in each language the game switches to. `nil` shows the string as written. It replaces text from `set_text`, and `set_text` replaces it. A Text without a key raises an error. See [Values in strings](#values-in-strings). |
| `UiText:set_color(color)` | Stages RGB or RGBA channels in 0 to 1. Omitted alpha keeps its current value. Runs with their own `<color>` tag keep it. |
| `UiText.rich_text` | Whether the Text reads tags now: a script's choice, else its **Rich Text**, as of the last committed frame. |
| `UiText:set_rich_text(on)` | Stages whether the Text reads tags such as `<b>` and `<color=red>`. Off, every `<` is a character. See [Styles in one Text](guide/ui.md#styles-in-one-text). |
| `UiText:set_screen_position(x, y)` | Stages where the centre of the Text's object goes: pixel `x, y` of the Game content, measured as `host.mouse_position()` and `Camera:world_to_screen` are. The rectangle keeps its size, its children move with it, and it stays there for the rest of Play. Use it to pin a label over a moving object. |
| `UiImage.fill` | The currently visible fraction from 0 to 1. |
| `UiImage.color` | The current RGBA colour, `{r, g, b, a}` each in 0 to 1, as of the last committed frame. |
| `UiImage:set_fill(fraction)` | Stages a visible fraction from 0 to 1 along the Image's fill direction. |
| `UiImage:set_color(color)` | Stages RGB or RGBA channels in 0 to 1. Omitted alpha keeps its current value. |
| `UiImage:set_screen_position(x, y)` | The same as `UiText:set_screen_position` for the Image's object. |

Call `object:set_enabled(false)` to hide an object and its Canvas descendants.
When Play ends, the authored values return.

On a Rich Text, `set_text` reads tags in the whole text, so text a player
typed, such as a name, can restyle the line. Give such text as a value
instead: values from `set_values` are always drawn as typed, `<` and all.
`host.locale.format` returns plain text and does not escape its values.
Before passing its result to `set_text` on a Rich Text, make each typed
value safe with `host.locale.escape`:

```lua
local name = host.locale.escape(player_name) -- "<b>Ada</b> & Bo" stays as typed
label:set_text(host.locale.format("welcome", { name = name }))
```

A Text with **Fit Width** or **Fit Height** sizes its Rect Transform as it
is drawn. The fitted size is not game state: `UiRect.size` reads the size
the scene or a script gave, the same on every machine, and a fitted axis
ignores `set_size` and `resize_to` while it fits.

### Canvas buttons and menus

Put a Button and Rect Transform on an object under a Canvas. Access it
through `object:component("UiButton")`. A click calls the object's enabled
scripts' `on_click` callbacks and emits `ui_click` with the clicked Object.
Both run in the same commit. If a callback fails, staged changes are discarded.

| Signature | Behavior |
| --- | --- |
| `UiButton.interactable` | The committed Boolean flag. |
| `UiButton:set_interactable(enabled)` | Stages whether a Button can be focused or activated. Disabling interactivity applies its Disabled Tint. |
| `host.ui.focus(object)` | Requests focus for an Object with a Button or a Slider. It must be visible and interactable when the change is presented. |
| `host.ui.pause(paused)` | Pauses or resumes fixed simulation and game audio. Canvas input and its callbacks continue at the same simulation tick. |
| `host.ui.enable_menu(enabled)` | Routes Escape and controller Start to `ui_menu` while Game owns input. The event carries `nil`. |
| `host.ui.start()` | Activates the project's configured one-way Startup Transition when Play is running its source scene. |
| `host.ui.quit()` | Stops editor Play or closes the standalone player window. |

While a Canvas menu captures a binding, Escape cancels the capture and
emits `binding_capture_cancelled` with `nil`. UI-controlled binding changes
emit `binding_changed` before the next simulation step, including during a
game menu pause. Buttons consume intercepted inputs before gameplay sees them.

### Canvas sliders

Put a Slider and Rect Transform on an object under a Canvas. Access it
through `object:component("UiSlider")`. When a player drags the Slider or
changes it with the arrow keys, a D-pad or the left stick, the new value is
stored, the object's enabled scripts' `on_value_changed` callbacks run and
`ui_value_changed` is emitted with the Slider's Object. All of it shares one
commit and does not advance the simulation tick.

| Signature | Behavior |
| --- | --- |
| `UiSlider.value` | The current value, including one set earlier in the same callback. |
| `UiSlider.min_value` | The authored lower end of the range. |
| `UiSlider.max_value` | The authored upper end of the range. |
| `UiSlider.interactable` | Whether the Slider can be focused or changed. |
| `UiSlider:set_value(value)` | Stages a finite number, clamped to the range and rounded when Whole Numbers is on. It does not run `on_value_changed`. |
| `UiSlider:set_interactable(enabled)` | Stages whether the Slider can be focused or changed. Disabling it applies its Disabled Tint. |

### Canvas toggles

Put a Toggle and Rect Transform on an object under a Canvas. Access it
through `object:component("UiToggle")`. When a player clicks the Toggle, or
presses Enter, Space or the gamepad's South button while it has focus, it
turns on or off, the new state is stored, the object's enabled scripts'
`on_value_changed` callbacks run and `ui_value_changed` is emitted with the
Toggle's Object. All of it shares one commit and does not advance the
simulation tick.

| Signature | Behavior |
| --- | --- |
| `UiToggle.is_on` | Whether it is on, including a state set earlier in the same callback. |
| `UiToggle.group` | The authored group name, or an empty string. Toggles with the same group are one choice: when a player turns one on, the others that were on turn off, each running its own `on_value_changed` and `ui_value_changed` after the clicked one's, and the one that is on cannot be turned off by the player. |
| `UiToggle.interactable` | Whether the Toggle can be focused or changed. |
| `UiToggle:set_on(on)` | Stages the Boolean state of this Toggle, following the click's group rule: turning one on in a group turns the others that were on off, and the one that is on in a group stays on. It runs no `on_value_changed`, for this Toggle or the others. |
| `UiToggle:set_interactable(enabled)` | Stages whether the Toggle can be focused or changed. Disabling it applies its Disabled Tint. |

`host.ui.focus(object)` also accepts an Object with a Slider. When Play
ends, the authored value returns.

### Canvas input fields

Put an Input Field and Rect Transform on an object under a Canvas. Access
it through `object:component("UiInputField")`. A player focuses it with the
mouse, the arrow keys, Tab or a gamepad and types. Inside it the caret
moves, selects, copies, cuts and pastes as in any one-line text box; see
[Let the player type](guide/ui.md#let-the-player-type). Each change from a
key, a cut or a paste stores the text, runs the object's enabled
scripts' `on_value_changed` callbacks and emits `ui_value_changed` with the
field's Object. Enter runs `on_submit` and emits `ui_submit`. Each shares
one commit and does not advance the simulation tick; moving the caret or
the selection changes nothing a script sees. While a field has focus, keys
without Ctrl, Alt or Command are text and do not reach gameplay, and
neither do the caret and deleting keys with them, Ctrl+A, Shift, Ctrl or
Alt presses or keys held down.
The gamepad follows the same rule: South submits as Enter does, D-pad and
left stick Up and Down move focus, Start opens the menu, and no other
button press or stick reaches gameplay.

| Signature | Behavior |
| --- | --- |
| `UiInputField.text` | The current text, including one set earlier in the same callback. |
| `UiInputField.max_length` | The authored limit in characters. |
| `UiInputField.interactable` | Whether the field can be focused or typed in. |
| `UiInputField:set_text(text)` | Stages one line of at most `max_length` characters without control characters. It does not run `on_value_changed`. |
| `UiInputField:set_interactable(enabled)` | Stages whether the field can be focused or typed in. Disabling it applies its Disabled Tint. |

`host.ui.focus(object)` also accepts an Object with an Input Field. When
Play ends, the authored text returns. A `set_text` while a player is
typing puts the caret at the end of the new text and clears the
selection, so typing goes on after it. IME composition is not
supported.

### Scrolling Layout Groups

Access a Layout Group through `object:component("UiLayout")`. When **Scroll**
is on, a player moves it with the mouse wheel, by dragging the list or its
bar's thumb, by pressing the bar above or below the thumb, or by moving
focus to a control out of view, whether or not its children are controls.
When its content or size changes, the position stays within the new end.
Each move stores the new position and emits
`ui_scrolled` with the group's Object, in one commit that does not advance
the simulation tick. A script's own change does not emit it.

| Signature | Behavior |
| --- | --- |
| `UiLayout.scroll` | How far the group has scrolled along its direction, from 0 at the start to 1 at the end, including a position set earlier in the same callback. Assign a finite number to move it; it is kept between 0 and 1. |

The position lasts for the Play session; it is not saved with the scene.

### Canvas dropdowns

Put a Dropdown and Rect Transform on an object under a Canvas. Access it
through `object:component("UiDropdown")`. A player opens its list with a
click, or with Enter, Space or the gamepad's South button while it has
focus. Up and Down on the arrows, the D-pad or the left stick move the
marked option, the wheel scrolls a list longer than six rows, and a click,
Enter, Space or South chooses. A click outside, Escape or East closes the
list and keeps the value. Choosing another option stores it, runs the
object's enabled scripts' `on_value_changed` callbacks and emits
`ui_value_changed` with the Dropdown's Object, in one commit that does not
advance the simulation tick. Choosing the option it shows does neither.

| Signature | Behavior |
| --- | --- |
| `UiDropdown.value` | The chosen option counted from 1, so `options[value]` is its text, including a value set earlier in the same callback; 0 while it has no options. |
| `UiDropdown.options` | A new list of the option texts. |
| `UiDropdown.interactable` | Whether the Dropdown can be focused or opened. |
| `UiDropdown:set_value(index)` | Stages the option from 1 to the number of options; another number is an error. It does not run `on_value_changed`. |
| `UiDropdown:set_options(list)` | Stages at most 64 options, each a string or `{text = ..., key = ...}` whose Localization Key shows its string when there is one. The value stays, or moves to the last option when fewer are left. It does not run `on_value_changed`. |
| `UiDropdown:set_interactable(enabled)` | Stages whether the Dropdown can be focused or opened. Disabling it closes its list and applies its Disabled Tint. |
| `UiDropdown:show()` | Opens its list and gives it focus, as a player's click does. |
| `UiDropdown:hide()` | Closes its list if it is open. |

One list is open at a time. It also closes when focus moves away, when the
Dropdown is disabled or removed, and when the scene changes or Play ends.
When Play ends, the authored options and value return.

### Canvas position, size and opacity

Access an object's Rect Transform through `object:component("UiRect")`.
Position and size are in the Canvas's reference units, as the Inspector
shows them. On an axis whose anchors meet, `position` is **Pos X** or
**Pos Y** and `size` is **Width** or **Height**. On a stretched axis,
`position` moves the element from the middle of its anchors, and `size`
is how far it reaches past them: 0 fills the anchors exactly and a
negative size is inset. A child placed by a Layout Group keeps the place
the group gives it. `host.ui`'s `set_screen_position` on a Text or Image
still wins over `position` for that object.

Opacity multiplies the alpha of the element and everything under it. At
0 nothing in it draws, it takes no pointer input, and focus skips its
controls.

| Signature | Behavior |
| --- | --- |
| `UiRect.position` | A table `{x, y}`: the element's centre offset from its anchors, including a position set earlier in the same callback. |
| `UiRect.size` | A table `{x, y}`: its width and height past its anchors. |
| `UiRect.opacity` | Its own opacity from 0 to 1, not counting its parents'. |
| `UiRect:set_position(x, y)` | Stages the centre offset; each number is finite and within -1000000 to 1000000. |
| `UiRect:set_size(width, height)` | Stages the size past the anchors, with the same range. |
| `UiRect:set_opacity(opacity)` | Stages an opacity from 0 to 1. It stops a running fade. |
| `UiRect.clip_children` | Whether it cuts its children to its rectangle. |
| `UiRect:set_clip_children(clip)` | Stages Clip Children. A scrolling Layout Group clips its children either way. |
| `UiRect:set_follow(object [, offset])` | Stages Follow: the element's anchor point sits where `object`, plus `offset` `{x, y, z}` in world units, appears on screen. |
| `UiRect:clear_follow()` | Stops following, including the object chosen in the Inspector. |
| `UiRect.x` | The `x` of `position`. |
| `UiRect.y` | The `y` of `position`. |
| `UiRect.width` | The `x` of `size`. |
| `UiRect.height` | The `y` of `size`. |
| `UiRect:set_x(x)` | Stages the position's `x`, keeping its `y`; within -1000000 to 1000000. It stops a running move. |
| `UiRect:set_y(y)` | Stages the position's `y` the same way. |
| `UiRect:set_width(width)` | Stages the size's `x`, keeping its `y`, with the same range. It stops a running resize. |
| `UiRect:set_height(height)` | Stages the size's `y` the same way. |
| `UiRect.moving` | Whether a `move_to` is running. |
| `UiRect.resizing` | Whether a `resize_to` is running. |
| `UiRect.fading` | Whether a `fade_to` is running. |
| `UiRect:move_to(x, y, seconds [, ease])` | Moves the position from where it is now to `x, y` over `seconds` of game time. |
| `UiRect:resize_to(width, height, seconds [, ease])` | Changes the size the same way. |
| `UiRect:fade_to(opacity, seconds [, ease])` | Changes the opacity the same way. |

`set_follow` takes effect on an element directly under a Canvas, and may
name an object spawned in the same callback. It keeps the **Hide Behind
Camera** choice made in the Inspector, which is on when Follow was not
set. The element hides while its object is disabled and once it is
destroyed. Following moves only what is drawn: `position` still reads and
sets the offset from the followed point. To place an element with your
own rules, use `Camera:world_to_screen`.

On a World Canvas, `set_screen_position` counts pixels of the canvas's own
picture, from its top left, and a followed element stays where its Rect
Transform puts it.

`set_position` and `set_size` also stop a running change of that value.
A timed change takes 0 to 3600 seconds; 0 sets the value at once. The
ease is `"linear"` (the default), `"smooth"` or `"step"`, as on Timeline
keys; `"step"` holds the start until the time is up. Each change advances
with the fixed tick by game time, before scripts run, so it pauses with
the game, follows the time scale, and a replay of the same ticks gives the
same values. A newer call for the same value replaces the running one and
starts from where the value is. At most 1024 changes run at once in a
game; one more is an error.

When Play ends, the authored values return. An authored move or resize
of the Rect Transform during Play replaces the script's position and
size and stops their changes; an authored opacity replaces the script's
opacity and stops its fade.

### Camera

| Signature | Behavior and limits |
| --- | --- |
| `Camera.fov` | Vertical field of view in degrees for Transform Perspective, or `nil` for other views. |
| `Camera.enabled` | Component enabled flag. |
| `Camera.priority` | The committed signed 32-bit priority. The highest enabled priority wins. Equal priorities prefer the saved Game Camera, then the first camera in Hierarchy order. |
| `Camera:set_fov(degrees)` | Stages a vertical FOV in `[10, 120]` on a Transform Perspective camera. |
| `Camera:set_enabled(enabled)` | Stages the Boolean enabled flag. |
| `Camera:set_priority(priority)` | Stages a signed 32-bit whole-number priority for this Play session. A change in the active camera cuts. |
| `Camera.near_clip` | A Transform view's near clip plane, or `nil` for other views. A perspective view without its own clip reads 0.1. |
| `Camera.far_clip` | A Transform view's far clip plane, or `nil` for other views. A perspective view without its own clip reads 1000; one with a clip but no far plane reads `math.huge`. |
| `Camera.orthographic_size` | A Transform Orthographic view's vertical size, or `nil` for other views. |
| `Camera:set_near_clip(distance)` | Stages a near clip plane in `[0.01, 1000]` on a Transform camera. A far plane at or before it is held just beyond it. |
| `Camera:set_far_clip(distance)` | Stages a far clip plane in `[0.1, 1000000]` on a Transform camera. |
| `Camera:set_orthographic_size(size)` | Stages a vertical size in `[0.01, 10000]` on a Transform Orthographic camera. |
| `Camera.path_position` | A camera on a Path: its Position along the path in world units, as set this Play (by this tick's call too) or authored. `nil` for a camera without a Path. |
| `Camera:set_path_position(distance)` | Stages Position, a number from -1000000 to 1000000 world units from the path's first point, on a Transform camera with a Path. A camera without a target sits there from this tick; a closed path wraps it and an open one holds it to its ends. A camera with a target ignores it. A Timeline property track on `view.path.position` writes the same value. |
| `Camera.look_yaw` | Third Person Follow only, otherwise `nil`. The committed Player Look turn from behind the target in degrees, within `(-180, 180]`; positive turns the view right. Assigning a finite number stages a new yaw and restarts the Recenter Delay. |
| `Camera.look_pitch` | Third Person Follow only, otherwise `nil`. The committed view angle above horizontal in degrees; it starts at Elevation. Assigning a finite number stages a pitch held within Pitch Min and Pitch Max and restarts the Recenter Delay. |
| `Camera:screen_ray(x, y)` | Returns `origin, direction`, two `{x, y, z}` tables: the world-space ray through pixel `x, y`, starting on the near plane, with `direction` of length 1. Pass it to `host.raycast` to find what is under a pixel: `camera:screen_ray(host.mouse_position())`. Returns `nil` when `x` is `nil` (no pointer), when the pixel is outside the camera's rectangle, or when no window shows the Game view. Other values raise an error. |
| `Camera:shake({ strength, seconds [, frequency] [, seed] })` | Shakes the camera's drawn view from this tick. `strength` is 0 to 10: each unit moves the view up to 0.05 world units and turns it up to 0.5 degrees on each axis. `seconds` is 0 to 60; the shake fades to nothing over that time. `frequency` is 0 to 60 times a second, 15 by default. `seed`, a whole number, picks the motion; without one the camera, tick and call order pick it, so a run repeats. Shakes on one camera add up, held to strength 10 in total, and a camera keeps at most 32. Strength or seconds of 0, other keys and other values raise an error. |
| `Camera:world_to_screen(point)` | Returns `x, y, depth, visible` for a world point `{x, y, z}`: the pixel where it appears, its distance in front of the camera along the view, and whether it is between the near and far planes and inside the camera's rectangle. A point level with or behind the camera returns `nil, nil, depth, false`. Returns `nil` when no window shows the Game view. |

These requests take effect when the callback's tick commits. A blend eases
position, orientation and perspective FOV on rendered frames using the
current camera poses. Two orthographic cameras blend their vertical size.
Changes in projection type, clip planes or fixed aspect take effect at the
midpoint. A new target during a blend starts from the current blended view.
The transition clock advances while the Game view is paused. Stop or Reset
restores the saved priorities.

`screen_ray` and `world_to_screen` measure pixels as `host.mouse_position()`
does: physical pixels from the top left of the active camera's picture, so
bars added for a fixed aspect are not part of it. They use the camera's pose
at the start of the tick, the same rectangles and projection the frame draws
with, and never the shake. A gameplay camera answers in that space; one that
is not active answers as if it were. A split-screen viewport answers in the
same space, measured from the active camera's corner, so its pixels can lie
right of or below the active picture. A render texture camera answers in the
texture's own pixels and needs no window. Render Scale does not change the
answers. During a blend, `host.active_camera()` is the destination, and its
answers are the destination's view, not the mixed picture on screen. With a
project **Pixel Size** the pixels are the game's own, not the screen's, and
**Snap to Pixels** does not change the answers. Headless
runs, Play Checks and supplied input have no Game view; the answers are
`nil` there, except for render texture cameras.

On a camera with **Fit Group**, a size from `set_orthographic_size` or a
field of view from `set_fov`, or a Timeline track on either, replaces
the fitted one for the Play session. A camera with **Confine To** is
held inside its box after it is placed, so `screen_ray`,
`world_to_screen` and the poses scripts read use the held position.

Shake moves only the picture. The camera's object, its Transform, physics,
the audio listener, `screen_ray`, `world_to_screen` and the poses scripts
read keep the steady view, so clicks and labels land where the camera
points rather than where it shakes. Shakes run on scaled game time: a time
scale of 0 holds the picture still, and Stop or Reset ends them. During a
camera blend the blended picture is drawn without shake. Gameplay and
viewport cameras shake; Orbit cameras and render texture cameras do not.

### RigidBody

| Signature | Behavior and limits |
| --- | --- |
| `RigidBody.body_type` | `dynamic`, `kinematic` or `static`, including a switch staged earlier in this tick. Assign `"dynamic"` or `"kinematic"` to switch a Dynamic or Kinematic body; the switch is applied after the tick's callbacks, with every other switch in the tick, and lasts for the Play session. The body keeps its velocity, so a Kinematic bone that followed an animation keeps moving the way it moved. A Static body cannot switch, and a tick that fails switches nothing. |
| `RigidBody.simulated` | `false` while another game in a network session controls this Dynamic body with Net Sync and this game only shows it; `true` otherwise. |
| `RigidBody.mass` | Authored mass in `[0.001, 1000000]`. |
| `RigidBody.linear_damping` | Authored linear damping in `[0, 1000]`. |
| `RigidBody.angular_damping` | Authored angular damping in `[0, 1000]`. |
| `RigidBody.gravity_scale` | Authored gravity multiplier in `[-100, 100]`. |
| `RigidBody.enabled` | Authored component enabled flag. |
| `RigidBody.velocity` | Current world linear velocity, including any staged setter. |
| `RigidBody.angular_velocity` | Current world angular velocity in radians per second, including any staged setter. |
| `RigidBody:set_velocity(vec3)` | Stages a world linear velocity. Use three finite numbers representable as `f32`. This and the force, impulse and angular velocity writes are ignored, with one Console warning, while `simulated` is `false`. |
| `RigidBody:set_angular_velocity(vec3)` | Stages a world angular velocity. Use three finite numbers representable as `f32`. |
| `RigidBody:add_force(vec3)` | Adds a finite world force for this tick. Calls accumulate. |
| `RigidBody:add_impulse(vec3)` | Adds a finite world impulse for this tick. Calls accumulate. |
| `RigidBody:drop_through([seconds])` | Lets the body fall through every one-way platform (a Collider with **One Way**, or a Tilemap's **One Way Tiles**) for `seconds`, above 0 and at most 5, 0.25 when omitted, from the next physics step. A later call replaces the time. |
| `RigidBody:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

A frozen axis (Freeze Position or Freeze Rotation on the Rigid Body) ignores the matching part of a velocity set by `set_velocity` or `set_angular_velocity`, and of a force or impulse.

### ForceVolume

Use `host.find("fan"):component("ForceVolume")` to switch a Force Volume
on and off or change its push during Play, like enabling a Unity area
effector or changing its force. A change applies from this tick's physics
step and lasts for the Play session. `host.save.objects` saves each volume's
switch, Force and Drag with its object, and `host.save.restore` puts them
back.

| Signature | Behavior and limits |
| --- | --- |
| `ForceVolume.enabled` | Whether the volume pushes, including a change made earlier in this tick. Read only; use `set_enabled`. |
| `ForceVolume.force` | `{x, y, z}` in the volume's own axes, including a change made earlier in this tick. Read only; use `set_force`. |
| `ForceVolume.drag` | Per second, including a change made earlier in this tick. Read only; use `set_drag`. |
| `ForceVolume.size` | Authored box `{x, y, z}` before the object's scale. |
| `ForceVolume.force_is_acceleration` | Authored: `true` pushes every mass the same; `false` treats Force as newtons. |
| `ForceVolume.falloff` | Authored `[0, 1]`. |
| `ForceVolume:set_enabled(enabled)` | Turns the volume on or off. A sleeping body inside wakes when the volume starts pushing it. |
| `ForceVolume:set_force(x, y, z)` | Sets Force. Each number from -1000000 to 1000000; raises an error naming the range otherwise. |
| `ForceVolume:set_drag(drag)` | Sets Drag, a number from 0 to 1000; raises an error naming the range otherwise. |
| `ForceVolume:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

An Inspector edit to Force, Drag or the component's Enabled made in Play
does not replace a value a script has already set in that session.

### Breakable

An object with a **Breakable** and a Collider breaks when one contact pushes
it with more than its **Strength** in one tick. `contact.impulse` in
`on_collision_enter` is that same number, a mass times a change of speed.
In the next tick, after contact and joint callbacks, its scripts hear
`on_break(transform, properties, contact, host)`; then the object and its
children go, as with `host.destroy`, and its **Pieces** prefab takes its
place, turn and size.

| Signature | Behavior and limits |
| --- | --- |
| `Breakable.enabled` | Authored component enabled flag. |
| `Breakable.strength` | Authored Strength, in newton seconds. |
| `Breakable:break_now()` | Breaks the object without a hit. `on_break` runs in the next tick with a `nil` contact. Returns `false` when it cannot break: it is switched off, has no Collider or is already breaking. |

| Field | Value |
| --- | --- |
| `contact.point` | Where it was hit, in the world. |
| `contact.normal` | The direction of the hit, into the object that breaks. |
| `contact.impulse` | How hard, in newton seconds: more than Strength. |
| `contact.object`, `contact.object_id` | What hit it, as a handle and an ID; `nil` when that has gone. |

```lua
return {
  on_break = function(transform, properties, contact, host)
    if contact then
      host.log(string.format("hit with %.1f", contact.impulse))
    end
  end,
}
```

The pieces are ordinary objects from the next step on: find them with a tag
on the prefab. They go on with the object's speed and spin unless **Carry
Speed** is off, and share an impulse of Strength, most of it near the hit.
What hit the object keeps the rest of its speed. An object breaks once, and
one its own `on_break` destroys leaves no pieces. **Pieces Last** counts game
time and takes the pieces whatever a script does with them.

One tick makes at most 1000 objects of pieces. The breaks past that wait for
the next ticks, in the order they came (those of one tick in Hierarchy
order), and the Console says so. `host.save.objects` keeps a broken object as
destroyed. It keeps pieces as it keeps any spawned object, by the root of the
prefab; the time they have left is not saved, so restored pieces stay. In a
networked session a hit breaks an object only in the game that controls it.
`break_now` breaks the caller's own copy, so tell the other games with
`host.net.send_to` and call it there too.

### Path

Use `host.find("rail"):component("Path")` to measure a path and place
things along it, like Unity's spline evaluation. The points are the
object's enabled child objects in Hierarchy order, at their world positions
when the tick began. Distances are in world units from the first point, so
equal steps of distance are equal steps along the line. A closed path wraps
a distance round; an open one holds it to its ends.

| Signature | Behavior and limits |
| --- | --- |
| `Path.length` | Length in world units; 0 with fewer than two points. |
| `Path.point_count` | How many enabled child objects it runs through. |
| `Path.smooth` | Authored: `true` curves through every point, `false` runs straight between them. |
| `Path.closed` | Authored: `true` joins the last point to the first. |
| `Path:position_at(distance)` | The world position `{x, y, z}` at a distance along it, or `nil` with fewer than two points. A distance that is not a finite number raises an error. |
| `Path:direction_at(distance)` | The unit direction `{x, y, z}` the path runs at a distance, or `nil` with fewer than two points. |
| `Path:nearest_distance(point)` | The distance along the path of its place nearest a world point `{x, y, z}`, or `nil` with fewer than two points. |

To move an object along a path, step a distance each tick and give the
point to the object, for a root object with
`local pose = mover.transform; pose.translation = rail:position_at(host.time() * speed); mover:set_transform(pose)`.
A camera rides a path without a script: see the Camera's Path part in the
[scene guide](guide/scene.md#move-a-camera-along-a-path).

### TargetGroup

Use `host.find("pair"):component("TargetGroup")` to change which objects a
Target Group stands for during Play, like Unity's Cinemachine Target Group.
Each fixed tick, after scripts and physics, the group's object moves to the
weighted centre of its members that are in the scene, enabled and weigh
more than 0; with none it stays where it was. A change counts from the next
tick and lasts for the Play session; Reset and Stop go back to the authored
list, and `host.save.objects` does not keep it.

| Signature | Behavior and limits |
| --- | --- |
| `TargetGroup:add(object [, weight [, radius]])` | Adds an Object, or an object ID in this scene, with a weight from 0 to 100 (1 when omitted) and a radius from 0 to 10000 world units (1 when omitted). Adding a member again changes its weight and radius. The group's own object, a 17th member or another value raises an error. |
| `TargetGroup:remove(object)` | Takes an Object, or an object ID, out of the group. Returns `true` when it was a member. |
| `TargetGroup:members()` | A list of `{ id, weight, radius }`, in order, with this tick's changes. |

The group's object is moved like any object, so scripts read its position
with `Object.transform`. Do not move it yourself: the group places it again.

### Joint

A Hinge or Slider joint with **Motor** ticked drives itself at a target velocity, up to its Max Force. A joint measures its angle or travel on the object that owns it, for limits and for the motor alike, as in Unity: a positive velocity turns or moves the owning object the positive way about or along the axis. Scene and prefab files saved before this change are converted when opened, but scripts are not: a `set_motor_velocity` call written for the old direction now runs the other way and needs its sign flipped.

| Signature | Behavior and limits |
| --- | --- |
| `Joint.kind` | `"fixed"`, `"hinge"`, `"slider"`, `"ball"` or `"spring"`. |
| `Joint.enabled` | Authored component enabled flag. |
| `Joint.motor_velocity` | The motor's target velocity, including a request made earlier in this tick: radians per second for a hinge, units per second for a slider. `nil` without a motor. |
| `Joint:set_motor_velocity(velocity)` | Retargets the motor from this tick's physics step, for the rest of the Play session. Use a number in `[-10000, 10000]`; `0` holds the joint still against forces up to Max Force. Fails on a joint without a motor. |
| `Joint.broken` | `true` once the joint has let go past its **Break Force** or **Break Torque**, for the rest of Play. |

A Joint with a **Break Force** (newtons) or **Break Torque** (newton metres)
lets go when it carries more, as Unity's `breakForce` does: both objects stay,
and the joint stops acting. In the next tick, after contact callbacks, each
script on the object with the Joint and then on the object it was connected
to hears `on_joint_break(transform, properties, info, host)` once. `info` has:

| Field | Value |
| --- | --- |
| `info.force` | The pull that broke it, in newtons. |
| `info.torque` | The twist about the anchor, in newton metres. |
| `info.joint` | The Joint. Its `broken` reads `true`. |
| `info.object`, `info.object_id` | The object at the other end, as a handle and an ID; `nil` for a joint to the world. |

```lua
return {
  on_joint_break = function(transform, properties, info, host)
    host.log(string.format("let go at %.0f N", info.force))
  end,
}
```

Both are the mean over one tick: a blow that takes 5 kg m/s through the joint
in one tick reads as 300 N at 60 ticks a second. Joints that break in one tick
are heard in scene order. A broken joint stays broken when its object is
switched off and on; **Reset** and loading the scene again make it whole.
`host.save.objects` remembers which joints were broken and
`host.save.restore` puts them back that way, broken or whole, without
calling `on_joint_break`. In a networked session a joint is judged only by
the game that controls both of its objects: other games see the objects come
apart, but their copy of the joint does not break and their scripts hear
nothing.

### CharacterController

| Signature | Behavior and limits |
| --- | --- |
| `CharacterController.grounded` | Whether the controller found ground, including the latest staged move. |
| `CharacterController.is_sliding` | Whether the controller is sliding, including the latest staged move. |
| `CharacterController.radius` | Authored capsule radius in `[0.05, 100]`. |
| `CharacterController.height` | Authored capsule height of at least twice the radius and at most 200. |
| `CharacterController.slope_limit_degrees` | Authored climbable slope limit in `[0, 89]` degrees. |
| `CharacterController.step_height` | Authored maximum step height in `[0, 10]`. |
| `CharacterController.enabled` | Authored component enabled flag. |
| `CharacterController:move(delta)` | Stages motion from a finite world-space displacement. Returns `{translation, grounded, sliding, hits}` with the actual displacement and hit Object handles. Requires an enabled controller with a writable pose. A one-way platform blocks a move only when the controller's lowest point is at or above the platform's landing face. |
| `CharacterController:drop_through([seconds])` | Lets the controller move through every one-way platform for `seconds`, above 0 and at most 5, 0.25 when omitted, from the next tick's moves. A later call replaces the time. |

### NavAgent

A Nav Agent walks its object to a destination across the ground, around fixed colliders. The ground is every fixed, solid surface an agent can stand on with at least 2 units of clear height above it: the top of a bridge and the floor under it, a roof and the room below, read when an agent or a script first asks for a path, and [kept up to date](#ground-that-changes) from then on. Floors are joined by ramps and stairs an agent can walk up, as on one floor. An agent follows the floor it is on, and agents more than 2 units apart in height do not step round each other. Colliders on a Dynamic or Kinematic body, sensors, and the agent's own colliders are not obstacles. A request takes effect in the tick that makes it; `status` and the other fields show the result from the next callback on. The agent turns so that its +Z axis faces its motion, unless it has a parent. With Avoid Other Agents on, it steps round other agents that also have it on, and one stopped by a crowd within 2 units of its destination reports `"arrived"`.

| Signature | Behavior and limits |
| --- | --- |
| `NavAgent.status` | `"idle"` before any request and after `stop`, `"moving"` on a path, `"arrived"` within the stopping distance, or `"unreachable"` when no path joins the agent to the destination. |
| `NavAgent.destination` | The last requested `{x, y, z}`, or `nil` when idle. |
| `NavAgent.remaining_distance` | Distance left along the path, measured across the ground. `0` without a path. |
| `NavAgent.speed` | Units per second: the authored Speed, or the value from `set_speed`. |
| `NavAgent.stopping_distance` | Authored Stopping Distance. |
| `NavAgent.enabled` | Authored component enabled flag. A disabled agent keeps its path and does not move. |
| `NavAgent:set_destination(position)` | Finds a path to a finite world position `{x, y, z}` and starts walking. Height chooses the floor: the highest ground at or below 0.3 units above the point, or else the ground nearest its height. A point off the walkable ground takes the nearest walkable point within 2 units that the agent can reach. Requires a writable pose. |
| `NavAgent:stop()` | Drops the path and the destination. |
| `NavAgent:set_speed(speed)` | Sets the speed for this Play session, in `[0, 1000]`. |

### Path queries

Ask whether and how far a point can be reached before sending anyone
there, like Unity's `NavMesh.CalculatePath` and `SamplePosition`. Queries
use the same ground, links and search a Nav Agent uses, need no agent, and
change nothing, so they are safe to call every tick.

| Signature | Behavior and limits |
| --- | --- |
| `host.nav` | Read-only namespace for the four queries below and `up_to_date`. |
| `host.nav.path(from, to [, options])` | Returns `{status, points, length}`. `status` is `"complete"`, `"partial"` when the search stopped at its limit, or `"unreachable"` when `from` has no ground within 2 units or nothing joins it to `to`. `points` is the start on the ground, then each corner an agent at `from` would walk to, with each Navigation Link's takeoff and landing; a partial path ends at the searched point nearest the goal. `length` is measured across the ground, as `remaining_distance` is. A goal off the ground takes the nearest walkable point within 2 units, as `set_destination` does. |
| `host.nav.nearest(point, max_distance [, options])` | Returns the walkable point nearest `point`, measured in 3D, within `max_distance` (0 to 50), or `nil`. A point over ground within 0.3 units of its height is kept as it is. |
| `host.nav.reachable(from, to [, options])` | Returns whether an agent at `from` has a path to `to`. It checks the connected ground and links without searching. |
| `host.nav.sample(center, radius, count [, options])` | Returns a list of at most `count` (5 to 256) points on the ground within `radius` (above 0, at most 100) of `center` that an agent standing at `center` can reach, spread evenly and nearest first. The same arguments on the same ground give the same list; it is empty with no ground within 2 units of `center`. These are the points a [Find Spot](guide/physics.md#give-an-agent-a-behavior-tree) node scores. |
| `host.nav.up_to_date()` | Returns whether the ground is that of the fixed colliders as this tick began: `false` from the tick after one of them changed until the new ground is used. While a fixed collider moves in every tick it stays `false` for as long as it moves, so do not wait for it there; see [Ground that changes](#ground-that-changes). Areas, obstacles and links do not count, as the next tick always uses them. `true` before anything asked for ground. It uses none of the budget below. |

Points are `{x, y, z}` tables of finite numbers within 1,000,000 of 0.
`from` is where an agent stands: ground more than 0.3 units above it is not
used, so its height chooses the floor. `to` chooses its floor by height as
`set_destination` does. `options` is `{ radius = r }` (0.05 to 100) or `{ agent = nav_agent }`
to use that NavAgent's Radius and Slope Limit; without options the default
agent's are used (0.4 and 45 degrees). A bad argument raises an error that
names it.

One `path` call searches at most 65,536 cells. The queries of one tick share
a budget of 262,144 cells: cells searched, cells scanned by `nearest`,
`reachable` and `sample`, and the cells sampled when a query is the first to need ground
for an agent size. A call starts while any budget is left, but `sample`
needs room for all its points; once the budget is spent, later calls that tick return `nil` and the first one shows a warning naming
the script. Queries in `on_start` when Play starts return `nil` with the same
warning: the ground is read from the first tick. Ground for at most 16 agent
sizes is kept.

### Ground that changes

The ground follows the level. When a script, a Timeline or an animation
moves, turns or scales a collider that is ground or a wall, or one is
spawned, destroyed, switched off or broken, the ground near it is made
again, like a Unity `NavMeshSurface` that is updated or Unreal's dynamic
navmesh. Nothing needs to be called. Colliders on a Dynamic or Kinematic
body, sensors and objects without a collider change nothing.

- **When.** The game does not stop for it. The tick after a change finds it,
  and the new ground is used 2 to 30 ticks later: 2 for one wall in most
  levels, more when much of a large level changes. How many follows from the
  level alone, so every run and every machine plays the same. Changes made
  meanwhile are brought in by the next update. Ticks at time scale 0 do not
  count.
- **Meanwhile** paths, queries and agents use the ground as it was.
- **Then** an agent looks for its route again if its way ahead meets the
  change and is blocked, uses a Navigation Link, or can be shorter; at most
  16 agents each tick, in scene order. Others keep walking. An agent that
  reported `"unreachable"` and still has a destination tries again when
  ground opens.
- **An agent whose own place changed** keeps its height. When a block comes
  down on it, it stays at the height it walked at and walks out by the
  nearest ground it could step to, within 2 units. It is never lifted onto
  the block. If there is no way to its destination from there, or no such
  ground, it stops and reports `"unreachable"`. So does an agent whose floor
  is gone, with none within 2 units of its feet; it goes on when the floor
  is back. An agent that was not walking then keeps its status until it is
  next given a destination, and follows the same rules from there. This
  needs ground that an agent or a script asked for before the change.
- Only colliders take this time. A Navigation Obstacle, Navigation Area or
  Navigation Link that was added, moved, switched or removed is used by the
  next tick, and `on_nav_changed` runs in it.
- An agent rides a floor that rises or sinks only while it walks: an idle
  one is not carried. A floor that rises by more than a step (0.3 units, or
  what the agent's slope limit allows from one cell to the next) between two
  updates is a block to the agent, not a lift.
- **A collider that never rests**, such as a door that swings all the time,
  has the ground always a few ticks behind, and `host.nav.up_to_date()`
  stays `false`. Give it a [Navigation Obstacle](#navigation-obstacles)
  instead: its own collider is then no ground and no wall, and agents go
  round it from the next tick.
- Saves hold no ground. After `host.save.restore` it follows the objects
  that were put back, as after any other move.

```lua
-- Decide again each time the ground changed. This also works while some
-- collider in the level keeps moving.
local decide = true

return {
  on_nav_changed = function() decide = true end,
  on_update = function(_, _, _, host)
    if not decide then return end
    decide = false
    local open = host.nav.reachable({0, 0, -5}, {0, 0, 5})
    host.log(open and "The gate is open." or "The gate is shut.")
  end,
}
```

Use `host.nav.up_to_date()` to wait for a change that comes to an end, such
as a level a script has just put together.

In the [drawbridge sample](../examples/content/drawbridge/README.md) a walker
waits for a bridge and a wall.

### Navigation Areas

Use `host.find("mud"):component("NavArea")` to change a Navigation Area
during Play, like Unity's `NavMeshModifierVolume` area cost. Changes last for
the Play session and apply at the end of the tick. The ground changes on the
next tick, and Nav Agents that are walking find their route again, 16 each
tick in scene order. An area also follows its object when a script moves it.
Queries see the same areas.

| Signature | Behavior and limits |
| --- | --- |
| `NavArea.cost` | What one unit of ground inside counts as when choosing a route: above 1 agents avoid it, below 1 they prefer it. Speed is unchanged. Reads include a change made earlier in the same tick. Read only; use `set_cost`. |
| `NavArea.blocked` | Whether the area removes the ground inside it and within an agent's radius of it. Read only; use `set_blocked`. |
| `NavArea.enabled` | Whether the area applies. Read only; use `set_enabled`. |
| `NavArea:set_cost(cost)` | Sets the cost, a number from 0.1 to 100. Raises an error naming the range otherwise. |
| `NavArea:set_blocked(blocked)` | Blocks or unblocks the area. |
| `NavArea:set_enabled(enabled)` | Turns the area on or off. |

Where areas overlap, Blocked wins, otherwise the highest cost applies. An
agent standing on Blocked ground walks to the nearest ground within 2 units,
and a destination on it takes the nearest ground within 2 units; with none,
the agent reports `"unreachable"`. Every agent sees every area: there is no
per-agent list of areas to ignore. The
[slow ground sample](../examples/content/navigation/slow-ground.scene.json)
uses `host.nav.reachable` and `host.nav.path` to pick the nearer goal.

### Navigation Obstacles

Use `host.find("gate"):component("NavObstacle")` to turn a Navigation
Obstacle on or off during Play, like setting `enabled` on Unity's
`NavMeshObstacle` with carving on. A change lasts for the Play session, and
agents walk on the changed ground from the same tick. To move an obstacle,
move its object: from the next tick the ground follows, once any part of it
has moved further than its Move Threshold since the ground was last updated.

| Signature | Behavior and limits |
| --- | --- |
| `NavObstacle.enabled` | Whether the obstacle removes ground. Reads include a change made earlier in the same tick. Read only; use `set_enabled`. |
| `NavObstacle:set_enabled(enabled)` | Turns the obstacle on or off. |
| `NavObstacle:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

When obstacles change, a walking agent finds a new route only when its way
ahead no longer passes, when it uses a Navigation Link, or when ground an
obstacle left lies near its way ahead, so it can take the shorter way; other
agents keep their path. An agent that reported `"unreachable"` and still has
a destination tries again when an obstacle opens ground. At most 16 agents
find a new route each tick, in scene order. Queries see the obstacles too.
At most 32 obstacles apply at once; the rest are left out with one Console
warning. In the
[sliding gate sample](../examples/content/navigation/sliding-gate.scene.json)
a Timeline slides the gate and the walker goes round it.

### AI Controller and Lua navigation

An AI Controller can manage a Nav Agent directly from its state rules.
A Lua script on the same object can still call the Nav Agent methods.
Explicit Lua navigation commands take precedence for that tick. The
controller continues to evaluate its own state and can issue a new
command after a transition or when its target moves.

### Timeline

A Timeline keys the position, rotation and scale of other objects and plays without a script. Each tick it poses its targets before scripts run, so a script that writes the same object in that tick wins. Requests from a script apply at the start of the next tick.

A Timeline's Events call `on_animation_event` on scripts on its own object, with the event's name and its **Event Value** (a number, a string or `nil`), in the tick that shows the event's time. Events a fast timeline passes in one tick arrive in time order; a loop delivers an event at its end before one at its start. `set_time` and `stop` do not deliver the events they jump over, and an event exactly at the new time is delivered when the timeline plays from it.

A Timeline's Activation ranges switch objects in the same tick that shows the time, before scripts run: scripts on a switched object get `on_enable` or `on_disable` in that tick, and an object first switched on also gets `on_start` in that tick, then `on_update` from the next. A script's `Object:set_enabled` in the same tick wins for that tick. Audio entries play their Audio Source as a one-shot, and Camera Cuts raise their Camera as `host.set_active_camera` does, when playback passes their time, under the same rules as events; a script's `set_active_camera` in the same tick wins. A disabled source or camera is skipped.

A Timeline's Animations entries start an Animator's state as `Animator:play(state, crossfade)` does, when playback passes their time, under the same rules as events. They are staged before scripts run, so in that tick a script reads the new `Animator.state`, and a script's own `Animator:play` is applied after and wins. Two entries for one Animator in one tick: the later wins. A disabled Animator, or a state name the Animator does not have, is skipped.

A Timeline's Property Tracks write a keyed value each tick it plays, in the same tick that shows its time and before scripts run, where the matching setter writes. Every number, whole number, toggle and colour a script can set is keyable: the list is the [Visual Script guide's field list](guide/visual-scripts.md), generated from the same table, with its text fields left out. A track writes only when its value differs from what the field shows. A script that calls the same setter in that tick wins for that tick; the track writes again on the next tick while it plays. A paused or finished timeline leaves the last value in place, `stop` shows the value at 0 s, and the end of Play returns the saved values.

| Signature | Behavior and limits |
| --- | --- |
| `Timeline.time` | Current time in seconds, from 0 to the duration. |
| `Timeline.duration` | Authored length in seconds; for a Timeline that plays a Timeline file, the file's. |
| `Timeline.playing` | Whether the timeline is advancing. A one-shot stops itself on its last key. |
| `Timeline.looping` | Authored Loop flag. |
| `Timeline.speed` | Seconds of timeline per second of game time: the authored Speed, or the value from `set_speed`. |
| `Timeline.enabled` | Authored component enabled flag. A disabled timeline does not pose its targets. |
| `Timeline:play()` | Continues from the current time. |
| `Timeline:pause()` | Holds the current time. Targets are no longer posed and may be moved by other means. |
| `Timeline:stop()` | Pauses at time 0 and shows that pose once. |
| `Timeline:set_time(seconds)` | Jumps to a time from 0 to the duration and shows that pose, playing or not. |
| `Timeline:set_speed(speed)` | Sets the speed for this Play session, in `[0, 100]`. |

### AnimationPlayer

An Animation Player plays an Animation Clip file on its own object through the same runtime as a Timeline, so the timing, event and request rules above apply. It moves the object from its saved pose: each key's change since the clip's first key is added to the position and rotation and multiplies the scale. A number that every key holds at the first key's value is never written, so a script can set it while the clip plays; a script that writes a number the clip changes wins for that tick. Rotation offsets are added as Euler angles, which is exact for a turn about one axis. A property track keys the first component of its kind on the object; a track whose component is missing is skipped with one Console warning, and a player whose clip is missing plays nothing with one warning. On an object a Net Sync follows from another game, the received pose replaces the clip's. `host.self:component("AnimationPlayer")` returns the handle; a Timeline's ID does not open it. The clip cannot be changed from a script.

| Signature | Behavior and limits |
| --- | --- |
| `AnimationPlayer.time` | Current time in seconds, from 0 to the clip's duration. |
| `AnimationPlayer.duration` | The clip's length in seconds, or 0 when the clip is missing. |
| `AnimationPlayer.playing` | Whether the clip is advancing. Without Loop it stops itself on its last key. |
| `AnimationPlayer.looping` | Authored Loop flag. |
| `AnimationPlayer.speed` | Seconds of clip per second of game time: the authored Speed, or the value from `set_speed`. |
| `AnimationPlayer.enabled` | Authored component enabled flag. A disabled player does not move its object. |
| `AnimationPlayer:play()` | Continues from the current time. |
| `AnimationPlayer:pause()` | Holds the current time. The object is no longer posed and may be moved by other means. |
| `AnimationPlayer:stop()` | Pauses at time 0 and shows that pose, the saved pose, once. |
| `AnimationPlayer:set_time(seconds)` | Jumps to a time from 0 to the duration and shows that pose, playing or not. |
| `AnimationPlayer:set_speed(speed)` | Sets the speed for this Play session, in `[0, 100]`. |

### Animator

State and parameter methods require an active Animator with an authored state machine. Use exact state and parameter names. Reads can reflect staged writes in the same tick. In a network session, an object whose **Net Sync** has **Sync Animator** follows the game that owns it: in every other game its Animator writes (parameters, triggers, `play`, `speed`) are ignored with one Console warning. Check `host.net.is_owner` first.

| Signature | Behavior and limits |
| --- | --- |
| `Animator.state` | Current state name, or `nil` without an active state machine. |
| `Animator.current_state` | Alias for the current state name. |
| `Animator.normalized_time` | Unwrapped playback phase in state cycles. A blend tree shares this phase across its clips. Returns `0` for an active single clip without a state machine. |
| `Animator.is_transitioning` | Whether a crossfade is active. |
| `Animator:state_weight(name)` | Current contribution of a named state. A crossfade gives the outgoing and incoming states complementary weights between `0` and `1`. An inactive state or Animator returns `0`. An unknown name on an active state machine raises an error. |
| `Animator.speed` | Active playback speed. Assign a finite positive `f32` value to change it. |
| `Animator.root_motion` | Whether [Root Motion](guide/animation.md#walk-with-root-motion) is on: the root bone's travel and turn (and rise, with Include Height) move its target, through the target's Character Controller when it has one. Assign `false` to leave the travel on the bone and stop moving the target for this Play session, `true` to resume. Assigning `true` on an Animator without a Root Bone raises an error. Without Root Motion it reads `false`. Root motion moves the target before scripts run, so a `CharacterController:move` in the same tick starts from the moved position. |
| `Animator.enabled` | Whether the Animator poses its bones, including a switch staged earlier in this tick. Assign `false` to stop it after this tick's callbacks: its bones keep their last pose, scripts and physics may move them, and its state methods stop working. Assign `true` to start it again from its entry state. The switch lasts for the Play session. |
| `Animator:get_bool(name)` | Reads a Bool parameter. |
| `Animator:set_bool(name, value)` | Sets a Bool parameter. |
| `Animator:get_float(name)` | Reads a Float parameter. |
| `Animator:set_float(name, value)` | Sets a Float parameter to a finite `f32` value. |
| `Animator:get_int(name)` | Reads an Int parameter. |
| `Animator:set_int(name, value)` | Sets an Int parameter to a signed 32-bit integer. |
| `Animator:set_trigger(name)` | Sets a Trigger parameter. |
| `Animator:reset_trigger(name)` | Clears a Trigger parameter. |
| `Animator:play(state [, crossfade])` | Plays the named state with a crossfade in `[0, 10]` seconds. The default is `0`. |
| `Animator:play_from_pose([state [, seconds]])` | Starts the Animator from the pose its bones have now and blends to `state` (the entry state when omitted) over `seconds` in `[0, 10]`, `0.5` when omitted. It also switches the Animator on, so it works after `enabled = false`, and on an Animator that is running. See [Get up from a pose](#get-up-from-a-pose). |
| `Animator:body_pose([object])` | Where the character's body is as the tick began, as a table `{position, ground, rotation, side, lying}`. See [Get up from a pose](#get-up-from-a-pose). |
| `Animator:set_loose(object, weight [, options])` | Gives the bone `object` and every bone below it to physics while the Animator plays the rest. At `weight` 1 physics alone moves them, at 0 the clip does, and in between they are pulled to the clip. `options` is a table with `seconds`, in `[0, 10]`, to reach the weight over that long, and `strength`, above 0 and at most 60. See [Let part of a character loose](#let-part-of-a-character-loose). |
| `Animator:loose(object)` | How loose a bone is, from 0 to 1, with changes made at once earlier in this tick. A fade reads as far as it has come. |

#### Get up from a pose

A script gets a [ragdoll](guide/physics.md#get-up-again) up in one tick:

```lua
local animator = host.self:component("Animator")
local body = animator:body_pose()
if body.ground then
    host.self:set_transform({
        translation = body.ground, rotation = body.rotation, scale = {1, 1, 1},
    })
    for _, id in ipairs(bones) do
        host.find(id):component("RigidBody").body_type = "kinematic"
    end
    animator:play_from_pose(body.side == "back" and "Get Up Back" or "Get Up Front", 0.5)
end
```

`body_pose` returns, in world space:

- `position`: the hips.
- `ground`: the first solid straight below the hips within 100 units, not
  counting the character's own colliders; `nil` over nothing.
- `rotation`: an upright rotation for the object that turns it the way the
  body would face standing up. Pass the object the script moves when it is a
  parent of the Animator's; the default is the Animator's object.
- `side`: `"back"` when the body's front is turned up, else `"front"`.
- `lying`: whether the body leans more than 45 degrees.

The hips, spine and upper legs are found by the names Create Ragdoll knows,
and the front is read from the pose the scene places them in. Without a hips
bone the topmost Rigid Body below the Animator stands in for it, and without
both upper legs the front is the object's `+Z`. With neither a hips bone nor
a Rigid Body the call raises an error. It counts as one physics query.

`play_from_pose` captures the pose last drawn, whether the Animator, physics
or a script made it, for every bone the clips move and every object below
the Animator with a Kinematic Rigid Body. That tick draws the same pose
again. Then each bone keeps what it had over the clip's first pose, and that
fades to nothing over `seconds`, so no bone turns faster than 180 degrees
over the blend on top of the clip's own motion, and the last frame is the
clip's. The order of the calls in the tick does not matter. Bones stay where
they lie when the object above them moves in the same tick; move it in the
same tick or before, since a later move takes the body along. If the topmost
body below the Animator is still Dynamic after the tick, the Console says
so, because physics keeps the character limp.

While it blends:

- `enabled = false` ends the blend where it is, so a character can go limp
  again at any time. In one tick, the last of the two calls wins.
- Another `play_from_pose` starts again from the pose reached.
- `play`, parameters and transitions work as usual under the blend.
- At time scale 0 it holds. When its object is disabled the Animator carries
  on unseen, and so does the blend.
- A saved game holds no Animator pose, and a loaded scene starts its
  Animators from their entry states.
- Two Bone IK and Look At come back over the same time.

An unknown state, one for an Animator without a state machine, or seconds
outside the range raise an error. An Animator that plays one clip on a
button cannot start this way. In `on_start` there is no pose yet and the
state starts at once. In a network session the blend shows only in the game
that calls it; with **Sync Animator** on, other games see the state change.

#### Let part of a character loose

A hit on an arm of a [ragdoll](guide/physics.md#make-a-ragdoll) that goes on
running takes three calls in one tick:

```lua
local animator = host.self:component("Animator")
local arm = host.find("LeftArm")
animator:set_loose(arm, 1)
arm:component("RigidBody"):add_impulse({4, 1, 0})
animator:set_loose(arm, 0, {seconds = 0.8})
```

The arm lets go at the speed the clip gave it, takes the push, and is pulled
back harder and harder until the clip has it again. `set_loose` works in call
order, so the push reaches a body that is already loose.

What is loose:

- `object` is below the Animator's object. It and every object below it with a
  Kinematic or Dynamic **Rigid Body** gets the weight; none there is an error.
  **Create Ragdoll** adds the bodies and the Joints that hold them.
- A later call on a bone further down changes that part alone. A bone below a
  loose one stays with physics even at weight 0, pulled at full strength. One
  spawned or switched on there later joins it if its Joint hangs from the
  loose bone.
- The bone's own **Joint** holds it to the body above, from where the clip has
  it: limits the clip goes past open that far. A bone without a Joint to a
  bone above falls. A Spring or Slider Joint keeps the pose it was made with.
- A loose bone passes through the rest of its own character, and hits the
  world and other characters. The nearest Rigid Body above the Animator is the
  character's own when the first bone hangs from it by a Joint or is inside of
  its collider; else it is something the character stands on, such as a lift.
  `RigidBody` calls work on a loose bone, and its `body_type` still reads what
  the scene gives it.
- **Strength** is how fast the bone swings back to the clip at weight 0, in
  swings a second, 5 when omitted. It allows for what hangs from the bone, and
  weight 0.5 swings half as fast. Weight 1 has no pull.
- At weight 0 the bone is the clip's. What is left between the two poses goes
  over a quarter of a second, starting at the bone's own speed.

What else moves the character:

- The clip a loose bone is pulled to is the Animator's whole pose, with layers,
  blends, Timeline clips, Two Bone IK and Look At. IK works from the clip's
  pose, so a hand it places stays off its target while the arm is loose.
- Bones without a Rigid Body, such as fingers, play their clip from where
  their loose parent is, and skins bend with both.
- Root Motion goes on, unless the root bone itself is loose.
- An object placed more than 1 unit off its way or turned more than 30 degrees
  in one tick takes its loose bones along at once. One that goes on as fast
  gives them its speed in the next tick.
- `play_from_pose` starts from a loose bone's pose too, and the bone stays
  loose.
- `Animator.enabled = false` ends it: the bones stay where they are, for a
  script to make Dynamic.
- `host.save.objects` keeps every loose bone on a saved object or below it:
  its weight, fade, strength, pose, velocity and spin. A restore brings those
  back, and gives any other bone there back to its clip. The Animator's own
  clip time is not saved. A saved spawn that has to be spawned again, and a
  kept object in its next scene, start with no bone loose.
- In a network session looseness is not sent. While another game controls an
  Animator with Sync Animator, or a bone with Net Sync, `set_loose` leaves it
  alone and the Console says so.
- A bone of a [2D character](guide/2d.md) works the same way, with
  a Rigid Body that locks Position Z and Rotation X and Y, and a Hinge about Z.

### Two Bone IK

Use `host.find("hand"):component("TwoBoneIk")` on the end bone that carries
[Two Bone IK](guide/animation.md#reach-a-target-with-two-bone-ik). It bends
the bone's parent and grandparent after animation, root motion, scripts and
Nav Agents in each tick, so a target a script moves is reached in the same
tick. Scripts cannot set the transforms of the three bones while it is on;
`Object:set_transform` on one raises an error. Move the target instead.
While any of the three bones has an enabled Dynamic Rigid Body, for example
after a [ragdoll](guide/physics.md#make-a-ragdoll) goes limp, the component
does nothing and scripts may move the bones.

| Signature | Behavior and limits |
| --- | --- |
| `TwoBoneIk.weight` | How far the bones reach for the target: `0` keeps the animated pose, `1` reaches it. Reads include a weight set earlier in the same tick. Assign a number in `[0, 1]`; it lasts for the Play session. |
| `TwoBoneIk.target` | The Object the end bone reaches for, or `nil` when none is set. Read only. |

### Look At

Use `host.find("head"):component("LookAt")` on the bone that carries
[Look At](guide/animation.md#turn-a-head-toward-a-target). It turns the bone,
and a share of the turn on its parent, toward the target after animation,
root motion, scripts and Nav Agents and before Two Bone IK in each tick.
Scripts cannot set the bone's transform while it is on, nor its parent's
when the parent shares the turn; `Object:set_transform` on one raises an
error. Move the target or change it instead.

| Signature | Behavior and limits |
| --- | --- |
| `LookAt.weight` | How far the bone turns: `0` keeps the animated pose, `1` turns all the way. Reads include a weight set earlier in the same tick. Assign a number in `[0, 1]`; the bone moves to the new turn at its speed. It lasts for the Play session and `host.save.objects` keeps it. |
| `LookAt.target` | The Object the bone turns toward, or `nil` when none is set. Assign an Object, an object ID or `nil`; not the bone itself, nor its parent when the parent shares the turn. With `nil` the bone turns back to the animated pose at its speed. It lasts for the Play session and `host.save.objects` keeps it. |
| `LookAt:remove()` | Removes the component when the tick commits. See [Add and remove components](#add-and-remove-components). |

### BehaviorTree

Use `host.self:component("BehaviorTree")` on an agent that carries a
[Behavior Tree](guide/physics.md#give-an-agent-a-behavior-tree). Scripts
run before the tree in each tick, so a value a script sets is read by the
tree in the same tick. Values a script sets are staged with the tick; a
rejected tick discards them. They last until changed, and Reset restores
the authored values. A key that is not declared, or a value of the wrong
type, raises an error naming the key.

| Signature | Behavior and limits |
| --- | --- |
| `BehaviorTree:get(key)` | The key's value: a number, a Boolean, a string, an `{x, y, z}` table for a vector, an Object for an object key, or `nil` when unset. Reads include a value set earlier in the same tick. |
| `BehaviorTree:set(key, value)` | Sets the key to a value of its declared type: a finite number, a Boolean, a string of at most 1024 bytes, three finite numbers `{x, y, z}`, or an Object from this Play session. `nil` clears it. |

#### Script Task and Script Check

A tree's **Script Task** and **Script Check** nodes call a function by
name from the `functions` table of a Script on the tree's own object; the
first started, enabled Script that offers it is used. The call runs as
that script, after every script's `on_update` and late update in the
tick, each time the tree reaches the node.

| Node | Called as | Returns |
| --- | --- | --- |
| Script Task | `fn(properties, host, seconds)` | `"running"` to run again next tick, `"success"` or `"failure"`. `seconds` is how long the task has been running: `0` on its first call. |
| Script Check | `fn(properties, host)` | `true` succeeds and `false` fails. A Sequence checks it again each tick, as it does its other checks. |

Inside the call, `BehaviorTree:get` and `set` on the tree's own handle read
and change the blackboard as the tree has it at that node; setting another
tree's key raises an error. Each call has its own instruction budget, as a
callback has, and shares the tick's budget and memory limit. A missing
function, an error, running out of memory, the instruction budget, or a
return value other than those above fails the node. It logs one warning
naming the node's path, such as `Behavior Tree root.children[1]: aim
stopped at the instruction limit.`, once for the Play session. Cancelling
Play, or the whole tick's budget running out, fails the tick as a
callback would.

#### Noises for Behavior Trees

| Signature | Behavior and limits |
| --- | --- |
| `host.ai.noise(position, radius[, tag])` | Makes a noise at an `{x, y, z}` world position. Every Behavior Tree whose agent's position is within `radius` (0 to 1,000,000) in a straight line hears it with its **Heard Noise** nodes; walls do not stop it. `tag` is a string of 1 to 128 bytes without surrounding spaces, for nodes that listen for one kind of noise. Bad arguments raise an error naming the argument. |

A noise lasts one tick. Trees run after scripts, so every tree hears it in
the tick that makes it, wherever its object is in the scene. A noise made
once the trees are running, in a Script Task or Script Check, or while no
game time passes, in `on_start` or from a menu at time scale 0, is heard by
every tree in the next tick that advances the game. An agent also hears the
noises its own scripts make; give those a tag and listen for another.

A tick takes at most 256 noises; further calls make none and show one
warning per scene. Noises change the game: the same ticks replay the same.
Reset, a scene load and Stop drop them, and nothing about them is saved
except what a tree stored in its blackboard. In a networked session a noise
is heard only in the running game whose script made it. Playing a sound
does not make a noise.

### Vehicle

Use `host.self:component("Vehicle")` on a car that carries a
[Vehicle](guide/physics.md#drive-a-car-with-a-vehicle). Inputs a script sets
are staged and reach the car at the tick's commit, just before the physics
step; a rejected tick discards them. They last until changed, and Reset
clears them. Throttle drives the car's forward, `-Z`, and wakes a sleeping
car. Brake overrides throttle on every wheel. Scripts cannot set the
transform of a wheel object; `Object:set_transform` on one raises an error
that names the Vehicle.

| Signature | Behavior and limits |
| --- | --- |
| `Vehicle.throttle` | Engine force as a share of Max Engine Force, in `[-1, 1]`; negative drives in reverse. With an Engine it is a share of the torque curve at the current revs; throttle against the gear brakes, and with automatic shifting negative throttle near rest selects reverse and positive selects first. Assign a finite number; it is clamped to the range. Reads include a value set earlier in the same tick. |
| `Vehicle.brake` | Brake force as a share of Max Brake Force, in `[0, 1]`. Assign a finite number; it is clamped. |
| `Vehicle.steer` | Steering as a share of Max Steer, in `[-1, 1]`; positive turns right. Assign a finite number; it is clamped. |
| `Vehicle.speed` | Signed speed along the car's forward in metres per second, as the last physics step left it; negative when reversing. Read only. |
| `Vehicle.handbrake` | `true` locks the wheels that do not steer; they stop turning and take no engine force. Assign `true` or `false`; anything else raises an error. Starts `false`. |
| `Vehicle.rpm` | Engine revs per minute, as the last physics step left them: the driving wheels' speed through the gear, held between Idle RPM and Max RPM. `0` without an Engine. Read only. |
| `Vehicle.gear` | The current gear: `-1` reverse, `0` neutral, `1` first and up. Reads include a shift made earlier in the same tick. `0` without an Engine. Read only; use `Vehicle:shift`. |
| `Vehicle.automatic` | `true` (the default) lets the Engine shift up at Shift Up RPM, down at Shift Down RPM and between reverse and first near rest. `false` holds the gear until `Vehicle:shift`. Assign `true` or `false`; anything else raises an error. |
| `Vehicle:shift(gear)` | Changes to `gear`, a whole number from `-1` to the number of gears, at the tick's commit; the engine does not push for Shift Time. Raises an error for a gear that does not exist and for a Vehicle without an Engine. |
| `Vehicle:wheel(index)` | Wheel `index`, from `1`, as the last physics step left it: a table with `grounded` (Boolean), `compression` (metres the spring is shorter than its rest length) and `ground` (the Object the wheel stands on, or `nil`). Returns `nil` for an index out of range. |

## Attach a file through MCP

Write the source as a `.lua` file under the project's `Assets/` folder. Use `asset_inspect` to find any asset ID the editor assigned through file watching. If the file is absent from the catalog, call `asset_import` with the relative path and a new `asset_id`. If the watcher imports it first, inspect again and use the ID it assigned. Use the current scene and asset revision guards from inspection. Add the Script with `scene_components_edit`, a unique component ID and the asset ID as the binding's `source_id`.

```json
{
  "operation": "add",
  "object_id": "probe",
  "component": {
    "id": "ground-probe",
    "enabled": true,
    "type": "script",
    "source_kind": "asset",
    "binding": {"object_id": "probe", "source_id": "ground-probe-lua", "enabled": true, "properties": {}}
  }
}
```

`rot_tools` also serves the editable component wire reference through `{"action":"describe","name":"topic:components"}`.

## Editor scripts

A file in the project's `Editor/` folder returns `{ name = "...", run = function(editor, args, context) ... end }` (or `gizmos` in place of `run`) and appears in the editor's **Tools** menu. It is not part of the game and has no `host` table; its other globals are a Script's, [`pcall`](#catching-an-error) included. The editor reads a script again after it is saved (**Reload Editor Scripts When Saved**); a version that does not load keeps the last one that did. `editor.call("scene_prefab", ...)` takes `action = "save"` (with an optional `source` under `Assets/`) and `action = "apply"`; applying to a prefab the run did not save needs `overwrite = true`. See [Add your own Tools commands](guide/editor-scripts.md).

| Field | Behavior |
| --- | --- |
| `name` | The command's name in **Tools** and the palette. |
| `arguments` | Optional. `{ count = 20, around = "object" }`: up to 16 fields, typed by their defaults as Script `properties` are. The command asks for them in a dialog and gets the entered values as `args`. A reference is an id, or `""` when empty. |
| `inspector` | Optional. `{ script = "door.lua", buttons = { "Open", "Close" } }`: up to 8 buttons under the fields of every Script using that file. A click runs with the declared default `args`. With `draw` it may have no buttons; see [Drawing in a panel or the Inspector](#drawing-in-a-panel-or-the-inspector). |
| `panel` | Optional. `{ buttons = { "Refresh", "Select Them" } }`: 1 to 8 buttons in **Window → Script Panels**, under fields for `arguments`. A click runs with the values in those fields. See [Keep a tool open in a panel](guide/editor-scripts.md#keep-a-tool-open-in-a-panel). |
| `menu` | Optional Boolean. A script with `panel` is listed in **Tools** only when `menu = true`. |
| `shortcut` | Optional. `"Ctrl+Alt+G"`: keys that choose the command as **Tools** does, written as the Keyboard Shortcuts page writes them. Needs Ctrl or Alt, optionally Shift, and one key: a letter, digit, F1–F20, Space, Enter, Tab, Backspace, Delete, Insert, Home, End, PageUp, PageDown, `,` `.` `=` `;` `/` `\` `[` `]` or `` ` ``. A built-in shortcut on the same keys wins, then the first file by name. A bad value is ignored with a Console warning. See [Give a command a shortcut](guide/editor-scripts.md#give-a-command-a-shortcut). |
| `gizmos` | Optional. `{ script = "door.lua", selected_only = false, draw = function(draw, object) ... end }`: draws in the Scene view while editing for every object (at most 256) with an enabled Script using that file. `object` has `id`, `name`, `selected`, world `position`, `rotation` and `scale`, and `properties` (the Script's values over its declared defaults). `draw.line`, `draw.ray`, `draw.box`, `draw.sphere` and `draw.text` take `host.debug`'s values and `color`; `duration` and `depth_test` are ignored. No `editor` table. Per file each pass: 1,000,000 instructions, 16 MiB, 16 printed lines; 1,024 shapes in all. An error turns the file's gizmos off until it changes. A file with `gizmos` needs no `run`, and is then not a command and may not declare `inspector`, `panel` or `shortcut`. `object.component` is the id of the Script using the file. `draw.handle_position(id, point)`, `draw.handle_slider(id, origin, axis, value)` and `draw.handle_radius(id, center, radius)` draw grips the creator drags (64 per pass in all); they need `on_handle`. See [Draw gizmos in the Scene view](guide/editor-scripts.md#draw-gizmos-in-the-scene-view). |
| `gizmos.on_handle(editor, object, id, value)` | Optional. Runs when the creator releases a dragged handle, like `run`: it has the `editor` table and its changes are one Undo step named after the script. `value` is a number, or `{ x, y, z }` for `handle_position`. See [Drag handles](guide/editor-scripts.md#drag-handles). |
| `run(editor, args, context)` | `context.object` is the object whose Inspector button was clicked and `context.button` the clicked label; both are `nil` for a Tools run. `context.panel` is `true` for a Script Panels button and `false` otherwise. |

| Call | Behavior |
| --- | --- |
| `editor.selection()` | Selected object ids, the active object first. |
| `editor.select(ids)` | Replaces the selection; the first id becomes active. |
| `editor.call(operation, args)` | Runs one allowed scene operation with the MCP arguments and returns its result. Errors stop the run, which is then undone. |
| `editor.report(text)` | In a panel run, adds a line to the panel's report: at most 500 lines of 512 bytes, then one truncation note. A successful run's report replaces the last one; a failed run keeps it. Otherwise writes the line to the Console. |
| `editor.report_object(id, text)` | As `editor.report`, and clicking the line selects object `id`. |
| `editor.write_asset(path, text, options)` | Writes UTF-8 `text` to `Assets/<path>` when the run ends: renamed into place from a hidden temporary file in the same folder. `path` uses `/`, has no `..`, `.`, empty, hidden or Windows-reserved segments, no symlinks, and ends in `.lua`, `.json`, `.csv`, `.txt`, `.md` or `.wgsl` (not `*.x.json`, which the editor writes). Replacing a file this run did not write needs `options = { overwrite = true }`. Bounds: 1 MiB per file, 256 files and 32 MiB per run, 200-byte paths, 16 folders deep. **Undo** does not change the file; a failed run removes what it made and restores what it replaced. |
| `editor.read_asset(path)` | Returns the UTF-8 text of `Assets/<path>`, or what this run wrote there. Same path rules; 1 MiB per file and 1,024 reads per run. |
| `editor.copy_asset(from, to)` | Copies `Assets/<from>` and its `.rotmeta` (with new ids) to `Assets/<to>` when the run ends. Any file type but `.rotmeta` and scenes; same type at both ends; the destination and its `.rotmeta` must not exist. Counts as one written file, and its bytes toward the run's 32 MiB. **Undo** does not change files. |
| `editor.move_asset(from, to)` | Moves `Assets/<from>` and its `.rotmeta` to `Assets/<to>` when the run ends, keeping its ids. Refused for an asset the open scene uses while it has unsaved changes, and on Linux and Windows for a file a saved project file (not an `Editor/` script) names by path. |
| `editor.delete_asset(path)` | Moves `Assets/<path>` and its `.rotmeta` into a new folder under the project's `.rot-trash` when the run ends. Refused as `move_asset` is for unsaved uses. |
| `editor.create_material(path)` | Writes a starter material to `Assets/<path>`, which ends in `.material.json`, when the run ends. |
| `editor.report_heading(text)` | As `editor.report`, drawn as a heading. |
| `editor.report_row(label, value)` | As `editor.report`, drawn as a label and value row; prints `label: value` outside a panel. |
| `editor.report_separator()` | As `editor.report`, drawn as a line across. |
| `editor.report_progress(label, fraction)` | As `editor.report`, drawn as a bar filled to `fraction` (clamped to 0 to 1); prints `label: 50%` outside a panel. |
| `print(...)` | Writes a line to the Console. |

### Import and build functions

A file in `Editor/` may also declare `import = function(asset) ... end` and `build = { before = function(build) ... end, after = function(build) ... end }`, with or without `run`. They run by themselves once a person allows the project's scripts, with `print` but without the `editor` table. A build from the command line needs `--scripts run` or `--scripts skip`. See [Choose settings for new files](guide/editor-scripts.md#choose-settings-for-new-files) and [Check a build and add files](guide/editor-scripts.md#check-a-build-and-add-files).

| Name | Behavior |
| --- | --- |
| `asset.path`, `asset.folder`, `asset.name`, `asset.extension` | The new file, such as `Assets/Pixel/brick.png`, and its parts. |
| `asset.kind` | `"texture"`, `"mesh"`, `"model"`, `"sound"` or `"script"`. |
| `asset.refuse(message)` | Keeps the file out of the project. **Assets** shows the message. |
| `build.configuration`, `build.development`, `build.format` | The configuration's name, whether it is a Development Build, and `"folder"` or `"archive"`. |
| `build.scenes`, `build.version` | The scene files, the first one first, and the Product Version or `nil`. |
| `build.date`, `build.time` | When the build started, in UTC: `"2026-12-31"` and `"18:05:09"`. |
| `build.stop(message)` | Ends the build. Nothing is published. |
| `build.write_file(path, text)` | `after` only. Adds a text file of at most 1 MiB to the build. Refused for a path the build already has. |
| `build.copy_file(project_path, path)` | `after` only. Adds a copy of a project file of at most 64 MiB to the build, under the same rules. |

`import` returns a table of settings, or nothing. `before` and `after` return nothing.

### Drawing in a panel or the Inspector

`panel.draw = function(canvas, context) ... end` draws a box under a panel's buttons; `inspector.draw = function(canvas, object, properties) ... end` draws one at the end of each Script section using `inspector.script`. `height` beside `draw` sets the box's height, 16 to 240 points (120 by default); the width is the pane's. An `inspector` with `draw` needs no `buttons` and no `run`. A panel's `context` has `arguments`, `selection` (`{ id, name }` for each selected object, the active one first) and `report` (the last report's lines as `{ kind, text, value, object }`). An Inspector drawing's `object` has `id`, `name` and `component`, and `properties` holds the Script's values over its declared defaults, in Play as well. A drawing runs only while its box is shown, and again when what it reads changes. No `editor` table. Each pass: 1,000,000 instructions, 16 MiB, 16 printed lines and 1,024 shapes; an error or a stopped pass keeps the last drawing and shows why under it. See [Draw in a panel or the Inspector](guide/editor-scripts.md#draw-in-a-panel-or-the-inspector).

x runs right and y down from the box's top left; a coordinate outside the box is moved to its edge. `options` is optional: `color` is `{ r, g, b [, a] }` from 0 to 1 or `"text"`, `"weak"`, `"accent"`, `"success"`, `"warning"` or `"error"`; `width` is a line or outline width, 0 to 8 (1 by default); `fill = true` fills a rectangle or circle. A bad value skips that shape, with one Console warning per pass.

| Call | Behavior |
| --- | --- |
| `canvas.width` | The box's width in points. |
| `canvas.height` | The box's height in points. |
| `canvas.line(x1, y1, x2, y2, options)` | A line, in `"text"` colour by default. |
| `canvas.rect(x, y, width, height, options)` | A rectangle outline, or a filled one in `"accent"` by default with `fill = true`. |
| `canvas.circle(x, y, radius, options)` | A circle outline, or a filled one with `fill = true`. |
| `canvas.text(x, y, text, options)` | One line of plain text, at most 256 bytes, centred vertically on `y`. `options.size` is 8 to 32 points (13 by default) and `options.align` is `"left"`, `"center"` or `"right"` of `x`. |

## Play tests

A `.lua` file in the project's `Tests/` folder returns `{ scene = "level-1.scene.json", tests = { ["The door opens"] = function(t) ... end } }`. **Window → Run All Play Checks** and `rot-editor --test` start the scene afresh for each test, in name order, and run its function with `t`. The file is not part of the game and has no `host`; its other globals are a Script's. See [Write a play test](guide/play-and-build.md#write-a-play-test).

The function runs between two ticks of the game. Only a wait moves the game on. The first check that is not true, or the first wrong call, ends that test; `pcall` cannot catch it.

| Call | Behavior |
| --- | --- |
| `t:press(action, value?)` | Holds an Input Action from the next tick until `t:release`. A Button takes no value, a one-axis action -1, 0 or 1 (1 when left out), a two-axis action `{x, y}`. |
| `t:release(action)` | Lets go of the action. Nothing happens when it is not held. |
| `t:tap(action, value?)` | As `t:press`, for the next tick only. It does not wait. |
| `t:wait(seconds)` | Plays the game this long, in whole ticks and at least one. Every wait fails while `host.ui.pause(true)` holds the game. |
| `t:wait_ticks(count)` | Plays this many ticks, 1 or more. |
| `t:wait_until(check, seconds)` | Plays until `check()` gives a value other than `false` or `nil`, and returns that value. The test fails when the time is over first. `check` cannot wait itself. |
| `t:object(name)` | The object with this name, or `nil`. Two objects with the name are an error that lists their IDs. |
| `t:object_by_id(id)` | The object with this ID, or `nil`. |
| `t:count(name)` | How many objects have this name. |
| `t:variable(name)` | A [Game Variable](#game-variables). |
| `t:scene()` | The running scene's file, or `nil` once the game has quit. |
| `t:tick()` | The ticks played so far, over all scenes. |
| `t:expect(value, text?)` | Fails when `value` is `false` or `nil`. `text` names the check in the result. |
| `t:expect_equal(actual, expected, text?)` | Fails when the two differ. Tables are compared by what they hold. |
| `t:expect_near(actual, expected, tolerance, text?)` | Fails when two numbers, or the numbers of two lists, are further apart than `tolerance`. |
| `print(...)` | Adds a line to the test's result. |

An object can only be read:

| Field | Value |
| --- | --- |
| `object.id`, `object.name` | Its ID and name. |
| `object.position` | Its world position, `{x, y, z}`. |
| `object.enabled` | Whether it is on. |
| `object.text` | The text the player sees on it, or `nil`. |
| `object:state(field)` | A value its script keeps with `host.state`. |
| `object:get(component, field)` | A component's value, such as `object:get("Light", "intensity")`, or `nil` when the object lacks it. |

Using an object after it was destroyed, or after the game went to another scene, is an error. What the test holds is let go when the scene changes; press it again. After `host.quit()` the test goes on and can check `t:scene()`, but reading the game is an error.

A press of the Start Button of Project Settings takes one tick and goes to its scene, without kept objects. `host.ui.start()` does the same, but not while the game is paused.

A test takes at most 36,000 ticks and 60 seconds; one that is done later does not pass. The code between two waits has the instructions of one editor script run.

## Profiling callbacks

The editor's [Profiler Scripts view](guide/play-and-build.md#find-a-slow-lua-callback)
reports callback self time and calls for a captured Play tick. An event listener,
scheduled coroutine resume or function run by `Script:call` has its own row,
charged to the script that runs it. The enclosing callback's self time
excludes the time spent in those nested rows.
