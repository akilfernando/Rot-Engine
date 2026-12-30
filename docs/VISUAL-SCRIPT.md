# Visual Script format

A `.vscript` file under Assets is a Script: attach it with a Script component (`source_kind: "asset"`) like a `.lua` file. It is JSON:

```json
{
  "variables": [{ "name": "speed", "value": 90 }, { "name": "door", "type": "object" }],
  "events": [{ "on": "update", "actions": [{ "do": "rotate", "by": [0, { "var": "speed" }, 0] }] }]
}
```

Unknown keys are refused with the path to the key, and the asset is Invalid until fixed.

## Variables

`{ "name", "value" }` declares a number, Boolean, text or `[x, y, z]` variable with a default. `{ "name", "type" }` with `object`, `sound` or `prefab` declares an empty reference. Names are letters, digits and `_`. Variables appear in the Script Inspector, where each object can override them. `set` and `add` change this object's copy during Play.

## Functions

`functions`, between `variables` and `events`, lists actions to run from several places:

```json
"functions": [{ "name": "show_presses", "inputs": [{ "name": "count", "type": "number" }],
  "actions": [{ "do": "log", "message": { "input": "count" } }] }]
```

`run_function` runs one and the event goes on when it ends. Each input is `{ "name", "type" }` with `number`, `boolean`, `text` or `vector`; a call gives every input a value of its type, and `{ "input": name }` reads it inside that function only. Each run has its own inputs. Names follow the variable name rule. A file has at most 32 functions, each with at most 8 inputs. A function cannot run itself, directly or through another function. There are no return values: a function changes variables. A function that waits makes the event that runs it a coroutine. Loop steps count towards the limit of the event that runs the function; in a file with functions, only the first loop to reach the limit warns. Warnings name the place as `Function show_presses › ...`. An editor from before functions refuses a file that has them.

## Game Variables

Game Variables belong to the project (Project Settings › Game Variables, or `project_game_variables_set`), not to one script: every Visual Script and Lua script (`host.vars`) reads and sets the same values. Each has a name, a type (`number`, `boolean` or `text`) and a default. They keep their values across scene loads and return to their defaults when Play starts. Read one with `{ "game": name, "type": "number" | "boolean" | "text" }` wherever a value goes; set it with `set_game_variable` or `add_game_variable`; react with the `game_variable_changed` event. The file does not hold the project's list, so the name and type are checked when the script runs: an unknown name or a different type stops the script with an error naming the variable.

## Values and conditions

A value is a JSON number, Boolean, string or `[x, y, z]` (each item a number value); `{ "var": name }`; `{ "game": name, "type" }`; or `{ "get": "dt" | "time" | "axis" | "button", "name" }` (`axis` and `button` need an Input action `name`; `button` is true while held), or `{ "get": "index" }` inside a `repeat`: the innermost Repeat's run, counting from 1; or `{ "input": name }` inside a function: that run's value for the input; or `{ "component", "field", "target" }`, a component's property (see Component properties). A condition is `{ "left", "op": "==" | "!=" | "<" | "<=" | ">" | ">=", "right" }` or a Boolean value.

## Events

Each event is `{ "on", "actions": [...] }`. An event with a `wait` runs its actions as a coroutine.

| Name | Runs / does | Keys | Example |
| --- | --- | --- | --- |
| `on: start` | Once, when Play starts or the object is spawned. | `actions`: List of actions to run in order. | `{ "on": "start", "actions": [{ "do": "log", "message": "Hello" }] }` |
| `on: update` | Every simulation tick. | `actions`: List of actions to run in order. | `{ "on": "update", "actions": [{ "do": "rotate", "by": [0, 90, 0] }] }` |
| `on: enable` | When the object becomes active. | `actions`: List of actions to run in order. | `{ "on": "enable", "actions": [{ "do": "log", "message": "On" }] }` |
| `on: disable` | When the object stops being active. | `actions`: List of actions to run in order. | `{ "on": "disable", "actions": [{ "do": "log", "message": "Off" }] }` |
| `on: trigger_enter` | When another collider enters this sensor. `other` is that object. | `actions`: List of actions to run in order. | `{ "on": "trigger_enter", "actions": [{ "do": "destroy", "target": "other" }] }` |
| `on: trigger_exit` | When another collider leaves this sensor. | `actions`: List of actions to run in order. | `{ "on": "trigger_exit", "actions": [{ "do": "log", "message": "Left" }] }` |
| `on: collision_enter` | When solid contact with `other` begins. | `actions`: List of actions to run in order. | `{ "on": "collision_enter", "actions": [{ "do": "play_sound", "sound": "hit" }] }` |
| `on: click` | When a player activates the Canvas Button this script is on. | `actions`: List of actions to run in order. | `{ "on": "click", "actions": [{ "do": "load_scene", "scene": "Level 1" }] }` |
| `on: value_changed` | When a player changes this Canvas Slider or Input Field. | `actions`: List of actions to run in order. | `{ "on": "value_changed", "actions": [{ "do": "log", "message": "Changed" }] }` |
| `on: animation_event` | When Animator or Timeline playback on this object crosses the named event. | `name`: Event marker name.<br>`actions`: List of actions to run in order. | `{ "on": "animation_event", "name": "step", "actions": [{ "do": "play_sound", "sound": "hit" }] }` |
| `on: event` | When any script emits the named event (`emit`, or `host.emit` in Lua). | `name`: Event name.<br>`actions`: List of actions to run in order. | `{ "on": "event", "name": "open", "actions": [{ "do": "set_enabled", "value": false }] }` |
| `on: button_pressed` | Once, on the tick an Input action's button goes down. Keyboard, mouse and gamepad alike. | `action`: Name of a button Input action, as in Project Settings › Input Actions.<br>`actions`: List of actions to run in order. | `{ "on": "button_pressed", "action": "jump", "actions": [{ "do": "add", "var": "count", "value": 1 }] }` |
| `on: button_released` | Once, on the tick an Input action's button goes up. | `action`: Name of a button Input action, as in Project Settings › Input Actions.<br>`actions`: List of actions to run in order. | `{ "on": "button_released", "action": "jump", "actions": [{ "do": "log", "message": "Up" }] }` |
| `on: button_triggered` | Once, on the tick an Input action's Hold, Tap or Double Tap completes; at the press for a plain button. | `action`: Name of a button Input action, as in Project Settings › Input Actions.<br>`actions`: List of actions to run in order. | `{ "on": "button_triggered", "action": "charge", "actions": [{ "do": "log", "message": "Charged" }] }` |
| `on: game_variable_changed` | Once, on the tick after any script changed the Game Variable's value. | `game`: Name of a Game Variable, as in Project Settings › Game Variables.<br>`actions`: List of actions to run in order. | `{ "on": "game_variable_changed", "game": "presses", "actions": [{ "do": "log", "message": { "game": "presses", "type": "number" } }] }` |

`button_pressed`, `button_released` and `button_triggered` read the same recorded input as Lua's `host.button(action).pressed`, `.released` and `.triggered`, so a replay or Play Check runs them the same way. A button in a control set that is off does not fire. `action` must name a button Input action; an unknown name stops the script with an error naming it.

`game_variable_changed` runs once on the tick after a script's change to the value took effect. Several changes in one tick run it once; setting the value it already has does not run it.

## Calculations

A value can be `{ "calc": operation, "args": [ ... ] }`: an operation on number or vector values, which can be calculations too, at most 8 inside one another. Each operand must be the type the operation takes there; a mismatch is refused with the path to the operand, such as `events[0].actions[0].value.args[1]: Scale takes a number here, found an [x, y, z] vector`. The editor reads a calculation out, such as `speed × 2 + 1`.

When a result is not a finite number (division or remainder by zero, an overflow, normalizing a zero vector) it is 0, or `[0, 0, 0]` for a vector, and the Console shows one warning for that place, such as `On Update › Set Variable (events[0].actions[0].value): division by zero; using 0`. `random` uses the game's seeded random numbers, so a replay gives the same values.

| Operation | Takes | Gives | Result | Example |
| --- | --- | --- | --- | --- |
| `add` | number, number (or vector, vector, giving a vector) | number | Two numbers or two vectors added. | `{ "calc": "add", "args": [{ "var": "speed" }, 2] }` |
| `subtract` | number, number (or vector, vector, giving a vector) | number | The second number or vector taken from the first. | `{ "calc": "subtract", "args": [{ "var": "speed" }, 2] }` |
| `multiply` | number, number | number | Two numbers multiplied. | `{ "calc": "multiply", "args": [{ "var": "speed" }, 2] }` |
| `divide` | number, number | number | The first number divided by the second. By zero: 0 and a warning. | `{ "calc": "divide", "args": [{ "var": "speed" }, 2] }` |
| `remainder` | number, number | number | What is left after dividing; it has the sign of the second number. By zero: 0. | `{ "calc": "remainder", "args": [{ "var": "speed" }, 2] }` |
| `min` | number, number | number | The smaller of two numbers. | `{ "calc": "min", "args": [{ "var": "speed" }, 2] }` |
| `max` | number, number | number | The larger of two numbers. | `{ "calc": "max", "args": [{ "var": "speed" }, 2] }` |
| `abs` | number | number | The number without its sign. | `{ "calc": "abs", "args": [{ "var": "speed" }] }` |
| `round` | number | number | The nearest whole number; halves round away from zero. | `{ "calc": "round", "args": [{ "var": "speed" }] }` |
| `floor` | number | number | The whole number at or below. | `{ "calc": "floor", "args": [{ "var": "speed" }] }` |
| `ceil` | number | number | The whole number at or above. | `{ "calc": "ceil", "args": [{ "var": "speed" }] }` |
| `clamp` | number, number, number | number | The number kept between a minimum and a maximum. | `{ "calc": "clamp", "args": [{ "var": "speed" }, 2, 3] }` |
| `random` | number, number | number | A number from the first up to the second, from the game's seeded random. | `{ "calc": "random", "args": [{ "var": "speed" }, 2] }` |
| `scale` | vector, number | vector | A vector multiplied by a number. | `{ "calc": "scale", "args": [{ "var": "aim" }, 2] }` |
| `length` | vector | number | A vector's length. | `{ "calc": "length", "args": [{ "var": "aim" }] }` |
| `distance` | vector, vector | number | The distance between two points. | `{ "calc": "distance", "args": [{ "var": "aim" }, [0, 1, 0]] }` |
| `normalize` | vector | vector | A vector in the same direction with length 1. A zero vector gives zero. | `{ "calc": "normalize", "args": [{ "var": "aim" }] }` |
| `dot` | vector, vector | number | The dot product of two vectors. | `{ "calc": "dot", "args": [{ "var": "aim" }, [0, 1, 0]] }` |

## Component properties

A value can be `{ "component": type, "field": name, "target": ... }`: a property of a component on the target (`target` is optional; the script's own object by default, and the same choices as an action's `target`). `set_component_property` changes one. Only these are available; any other component or field is refused with the path to it. A read gives the value at the start of the tick, and a set shows on the next tick. A number is held to the range below, so a set never fails, and a whole number is rounded; saving a script refuses a number written in the file outside the range. Text takes any value as text, as `log` does. A colour is an `[r, g, b]` vector; setting a colour keeps its alpha. When the target has no such component, a read gives 0, false, empty text or `[0, 0, 0]`, a set does nothing, and the Console shows one warning per script and component, such as `On Update › Set Component Property (events[0].actions[0]): Crate has no Light component`. A Sprite Renderer's frame past its last, a Slider's value outside its own range and an Input Field's text past its length follow the Lua setter's rules.

| `component` | `field` | Type | Range | Lua |
| --- | --- | --- | --- | --- |
| `light` (Light) | `color` (Color) | [r, g, b] vector | 0..1 | `Light.color`, `:set_color(value)` |
| `light` (Light) | `enabled` (Enabled) | Boolean | — | `Light.enabled`, `:set_enabled(value)` |
| `light` (Light) | `intensity` (Intensity) | number | 0..16 | `Light.intensity`, `:set_intensity(value)` |
| `light` (Light) | `kind.range` (Range) | number | 0.1..10000 | `Light.range`, `:set_range(value)` |
| `light` (Light) | `kind.outer_degrees` (Spot Angle) | number | 1..90 | `Light.spot_angle`, `:set_spot_angle(value)` |
| `light` (Light) | `kind.shape.width` (Width) | number | 0.01..1000 | `Light.width`, `:set_width(value)` |
| `light` (Light) | `kind.shape.height` (Height) | number | 0.01..1000 | `Light.height`, `:set_height(value)` |
| `light` (Light) | `kind.shape.radius` (Radius) | number | 0.01..500 | `Light.radius`, `:set_radius(value)` |
| `light` (Light) | `light_shafts` (Light Shafts) | Boolean | — | `Light.light_shafts`, `:set_light_shafts(value)` |
| `lens_flare` (Lens Flare) | `enabled` (Enabled) | Boolean | — | `LensFlare.enabled`, `:set_enabled(value)` |
| `lens_flare` (Lens Flare) | `intensity` (Intensity) | number | 0..100 | `LensFlare.intensity`, `:set_intensity(value)` |
| `light_2d` (Light 2D) | `color` (Color) | [r, g, b] vector | 0..1 | `Light2D.color`, `:set_color(value)` |
| `light_2d` (Light 2D) | `enabled` (Enabled) | Boolean | — | `Light2D.enabled`, `:set_enabled(value)` |
| `light_2d` (Light 2D) | `intensity` (Intensity) | number | 0..100 | `Light2D.intensity`, `:set_intensity(value)` |
| `light_2d` (Light 2D) | `outer_radius` (Outer Radius) | number | 0.01..10000 | `Light2D.outer_radius`, `:set_outer_radius(value)` |
| `mesh_renderer` (Mesh Renderer) | `enabled` (Enabled) | Boolean | — | `MeshRenderer.enabled`, `:set_enabled(value)` |
| `mesh_renderer` (Mesh Renderer) | `tint` (Tint) | [r, g, b] vector | 0..1 | `MeshRenderer.tint`, `:set_tint(value)` |
| `audio_source` (Audio Source) | `doppler` (Doppler) | number | 0..5 | `AudioSource.doppler`, `:set_doppler(value)` |
| `audio_source` (Audio Source) | `looping` (Loop) | Boolean | — | `AudioSource.looping`, `:set_looping(value)` |
| `audio_source` (Audio Source) | `occlusion` (Occlusion) | number | 0..1 | `AudioSource.occlusion`, `:set_occlusion(value)` |
| `audio_source` (Audio Source) | `pitch` (Pitch) | number | 0.1..3 | `AudioSource.pitch`, `:set_pitch(value)` |
| `audio_source` (Audio Source) | `volume` (Volume) | number | 0..1 | `AudioSource.volume`, `:set_volume(value)` |
| `ui_image` (Image) | `color` (Color) | [r, g, b] vector | 0..1 | `UiImage.color`, `:set_color(value)` |
| `ui_image` (Image) | `fill` (Fill) | number | 0..1 | `UiImage.fill`, `:set_fill(value)` |
| `ui_text` (Text) | `color` (Color) | [r, g, b] vector | 0..1 | `UiText.color`, `:set_color(value)` |
| `ui_text` (Text) | `rich_text` (Rich Text) | Boolean | — | `UiText.rich_text`, `:set_rich_text(value)` |
| `ui_text` (Text) | `text` (Text) | text | — | `UiText.text`, `:set_text(value)` |
| `camera` (Camera) | `enabled` (Enabled) | Boolean | — | `Camera.enabled`, `:set_enabled(value)` |
| `camera` (Camera) | `priority` (Priority) | whole number | — | `Camera.priority`, `:set_priority(value)` |
| `camera` (Camera) | `view.vertical_fov_degrees` (Field of View) | number | 10..120 | `Camera.fov`, `:set_fov(value)` |
| `camera` (Camera) | `view.clip.near` (Near Clip) | number | 0.01..1000 | `Camera.near_clip`, `:set_near_clip(value)` |
| `camera` (Camera) | `view.clip.far` (Far Clip) | number | 0.1..1000000 | `Camera.far_clip`, `:set_far_clip(value)` |
| `camera` (Camera) | `view.vertical_size` (Orthographic Size) | number | 0.01..10000 | `Camera.orthographic_size`, `:set_orthographic_size(value)` |
| `camera` (Camera) | `view.path.position` (Path Position) | number | -1000000..1000000 | `Camera.path_position`, `:set_path_position(value)` |
| `sprite_renderer` (Sprite Renderer) | `frame` (Frame) | whole number | — | `SpriteRenderer.frame`, `:set_frame(value)` |
| `trail_renderer` (Trail Renderer) | `emitting` (Emitting) | Boolean | — | `TrailRenderer.emitting`, `:set_emitting(value)` |
| `ui_button` (Button) | `interactable` (Interactable) | Boolean | — | `UiButton.interactable`, `:set_interactable(value)` |
| `ui_slider` (Slider) | `interactable` (Interactable) | Boolean | — | `UiSlider.interactable`, `:set_interactable(value)` |
| `ui_slider` (Slider) | `value` (Value) | number | — | `UiSlider.value`, `:set_value(value)` |
| `ui_toggle` (Toggle) | `interactable` (Interactable) | Boolean | — | `UiToggle.interactable`, `:set_interactable(value)` |
| `ui_toggle` (Toggle) | `is_on` (Is On) | Boolean | — | `UiToggle.is_on`, `:set_on(value)` |
| `ui_input_field` (Input Field) | `interactable` (Interactable) | Boolean | — | `UiInputField.interactable`, `:set_interactable(value)` |
| `ui_input_field` (Input Field) | `text` (Text) | text | — | `UiInputField.text`, `:set_text(value)` |
| `ui_dropdown` (Dropdown) | `interactable` (Interactable) | Boolean | — | `UiDropdown.interactable`, `:set_interactable(value)` |
| `ui_rect` (Rect Transform) | `clip_children` (Clip Children) | Boolean | — | `UiRect.clip_children`, `:set_clip_children(value)` |
| `ui_rect` (Rect Transform) | `opacity` (Opacity) | number | 0..1 | `UiRect.opacity`, `:set_opacity(value)` |
| `ui_rect` (Rect Transform) | `position.x` (Position X) | number | -1000000..1000000 | `UiRect.x`, `:set_x(value)` |
| `ui_rect` (Rect Transform) | `position.y` (Position Y) | number | -1000000..1000000 | `UiRect.y`, `:set_y(value)` |
| `ui_rect` (Rect Transform) | `size.x` (Width) | number | -1000000..1000000 | `UiRect.width`, `:set_width(value)` |
| `ui_rect` (Rect Transform) | `size.y` (Height) | number | -1000000..1000000 | `UiRect.height`, `:set_height(value)` |
| `nav_agent` (Nav Agent) | `speed` (Speed) | number | 0..1000 | `NavAgent.speed`, `:set_speed(value)` |
| `nav_area` (Navigation Area) | `blocked` (Blocked) | Boolean | — | `NavArea.blocked`, `:set_blocked(value)` |
| `nav_area` (Navigation Area) | `cost` (Cost) | number | 0.1..100 | `NavArea.cost`, `:set_cost(value)` |
| `nav_area` (Navigation Area) | `enabled` (Enabled) | Boolean | — | `NavArea.enabled`, `:set_enabled(value)` |
| `nav_obstacle` (Navigation Obstacle) | `enabled` (Enabled) | Boolean | — | `NavObstacle.enabled`, `:set_enabled(value)` |
| `timeline` (Timeline) | `speed` (Speed) | number | 0..100 | `Timeline.speed`, `:set_speed(value)` |
| `animation_player` (Animation Player) | `speed` (Speed) | number | 0..100 | `AnimationPlayer.speed`, `:set_speed(value)` |
| `animator` (Animator) | `enabled` (Enabled) | Boolean | — | `Animator.enabled`, `.enabled = value` |
| `two_bone_ik` (Two Bone IK) | `weight` (Weight) | number | 0..1 | `TwoBoneIk.weight`, `.weight = value` |
| `look_at` (Look At) | `weight` (Weight) | number | 0..1 | `LookAt.weight`, `.weight = value` |

## Actions

Each action is `{ "do", ... }`.

| Name | Runs / does | Keys | Example |
| --- | --- | --- | --- |
| `do: move` | Adds a vector to the target's position, relative to its parent. | `by`: Vector in units.<br>`per_second` (optional): Multiply by the tick length. Default `true`.<br>`target` (optional): `"self"` (default), `"other"` in trigger and collision events, `"$current"` in a tag loop, or an object variable. | `{ "do": "move", "by": [0, 0, 2], "per_second": true, "target": "self" }` |
| `do: rotate` | Adds degrees to the target's X, Y and Z rotation. | `by`: Vector in degrees.<br>`per_second` (optional): Multiply by the tick length. Default `true`.<br>`target` (optional): `"self"` (default), `"other"` in trigger and collision events, `"$current"` in a tag loop, or an object variable. | `{ "do": "rotate", "by": [0, 90, 0], "per_second": true, "target": "self" }` |
| `do: set_position` | Sets the target's position, relative to its parent. | `value`: Vector.<br>`target` (optional): `"self"` (default), `"other"` in trigger and collision events, `"$current"` in a tag loop, or an object variable. | `{ "do": "set_position", "value": [0, 1, 0], "target": "self" }` |
| `do: set_scale` | Sets the target's scale. | `value`: Vector.<br>`target` (optional): `"self"` (default), `"other"` in trigger and collision events, `"$current"` in a tag loop, or an object variable. | `{ "do": "set_scale", "value": [2, 2, 2], "target": "self" }` |
| `do: set_enabled` | Turns the target object on or off. | `value`: Boolean.<br>`target` (optional): `"self"` (default), `"other"` in trigger and collision events, `"$current"` in a tag loop, or an object variable. | `{ "do": "set_enabled", "value": false, "target": "door" }` |
| `do: destroy` | Removes the target and its children for this Play session. | `target` (optional): `"self"` (default), `"other"` in trigger and collision events, `"$current"` in a tag loop, or an object variable. | `{ "do": "destroy", "target": "other" }` |
| `do: spawn` | Creates an instance of a prefab variable. | `prefab`: Name of a prefab variable.<br>`position` (optional): Vector. Default: the target's world position.<br>`target` (optional): `"self"` (default), `"other"` in trigger and collision events, `"$current"` in a tag loop, or an object variable. | `{ "do": "spawn", "prefab": "coin", "position": [0, 1, 0], "target": "self" }` |
| `do: play_sound` | Plays the sound assigned to a sound variable. | `sound`: Name of a sound variable. | `{ "do": "play_sound", "sound": "hit" }` |
| `do: load_scene` | Loads a scene from Scenes in Build after this tick. | `scene`: Scene name or file. | `{ "do": "load_scene", "scene": "Level 1" }` |
| `do: log` | Writes a line to the Console. | `message`: Any value. | `{ "do": "log", "message": { "var": "count" } }` |
| `do: wait` | Pauses this event's remaining actions. Other events keep running. | `seconds`: Number of scaled seconds. | `{ "do": "wait", "seconds": 2 }` |
| `do: set` | Sets a variable for this object. | `var`: Variable name.<br>`value`: Value of the variable's type. | `{ "do": "set", "var": "count", "value": 0 }` |
| `do: add` | Adds to a number or vector variable for this object. | `var`: Variable name.<br>`value`: Number or vector. | `{ "do": "add", "var": "count", "value": 1 }` |
| `do: set_game_variable` | Sets a Game Variable, shared by every script and kept across scene loads. | `game`: Name of a Game Variable, as in Project Settings › Game Variables.<br>`value`: Number, Boolean or text of the Game Variable's type. | `{ "do": "set_game_variable", "game": "door_open", "value": true }` |
| `do: add_game_variable` | Adds to a number Game Variable. | `game`: Name of a Game Variable, as in Project Settings › Game Variables.<br>`value`: Number. | `{ "do": "add_game_variable", "game": "presses", "value": 1 }` |
| `do: set_component_property` | Sets a property of a component on the target, such as a Light's intensity. | `component`: Component type from the Component properties list, such as `"light"`.<br>`field`: Field of that component, such as `"intensity"`.<br>`value`: Value of the property's type; held to its range. Text takes any value.<br>`target` (optional): `"self"` (default), `"other"` in trigger and collision events, `"$current"` in a tag loop, or an object variable. | `{ "do": "set_component_property", "component": "light", "field": "intensity", "value": 2, "target": "self" }` |
| `do: emit` | Sends a named event to every script listening for it. | `event`: Event name.<br>`payload` (optional): Any value. | `{ "do": "emit", "event": "open", "payload": 1 }` |
| `do: if` | Runs `then` when the condition holds, otherwise `else`. | `condition`: A condition.<br>`then`: Actions.<br>`else` (optional): Actions. | `{ "do": "if", "condition": { "left": { "var": "count" }, "op": ">=", "right": 3 }, "then": [{ "do": "log", "message": "Three" }], "else": [] }` |
| `do: for_each_tagged` | Runs the actions once for each object with the tag, in scene order. | `tag`: Text value matched exactly.<br>`actions`: Actions for each match. | `{ "do": "for_each_tagged", "tag": "gate", "actions": [{ "do": "move", "target": "$current", "by": [0, 2, 0], "per_second": false }] }` |
| `do: repeat` | Runs the actions a number of times. Index counts from 1. | `times`: Number of times. A fraction is rounded down; 0 or less runs nothing.<br>`actions`: Actions to repeat. | `{ "do": "repeat", "times": 3, "actions": [{ "do": "log", "message": { "get": "index" } }] }` |
| `do: while` | Runs the actions again and again while the condition holds. | `condition`: Checked before each run.<br>`actions`: Actions to repeat. | `{ "do": "while", "condition": { "left": { "var": "count" }, "op": "<", "right": 3 }, "actions": [{ "do": "add", "var": "count", "value": 1 }] }` |
| `do: run_function` | Runs one of this file's functions, then goes on when it ends. | `function`: Name of a function in `functions`.<br>`inputs` (optional): One `{ "name", "value" }` per input of the function, each value of the input's type. | `{ "do": "run_function", "function": "show_presses", "inputs": [{ "name": "count", "value": 3 }] }` |
| `do: call_script_function` | Calls a function a Lua script on the target offers in its `functions` table, then goes on. | `target` (optional): `"self"` (default), `"other"` in trigger and collision events, `"$current"` in a tag loop, or an object variable.<br>`function`: Name of the function, 1 to 128 bytes, exact and case-sensitive.<br>`args` (optional): List of at most 8 values: numbers, Booleans, text, vectors or object variables. The function receives them after `properties` and `host`.<br>`result` (optional): Variable to keep the function's first result in: a number, Boolean, text, vector or object variable. | `{ "do": "call_script_function", "target": "door", "function": "take_damage", "args": [10], "result": "count" }` |

`for_each_tagged` takes one snapshot of matching objects when the loop begins. Its body runs in scene order and skips an empty result. Use `"$current"` as a `target` within that body. A nested loop uses its own Current Object until it ends. Waits pause the event's sequence and keep the original membership. Actions targeting a removed Current Object are skipped.

`repeat` and `while` share one limit: their actions run at most 10000 times in all each time an event runs, in one tick. At the limit the loop stops, the event goes on after it, and the Console shows one warning for that loop, such as `On Update › While (events[0].actions[1]): stopped after 10000 loop steps in one tick`. A `wait` inside starts the count again. Loops can be inside one another at most 8 deep; a file with more is refused with the path to the ninth.

The generated Lua starts with a `-- Generated from` comment and marks each action with `-- events[E].actions[N]`, so a Console error line can be traced back to the file.

`call_script_function` calls a function another script offers, as `Script:call` does in Lua. Only Lua scripts offer functions: `return { functions = { take_damage = function(properties, host, amount) ... end } }`. On an object with several scripts, the first enabled one that offers the function runs, in component order. The function runs at once, as its own script, and its changes stay in the tick; the call goes nowhere over the network. When the call cannot be made, the Console shows one warning for that action and script, such as `On Click › Call Script Function (events[0].actions[0]): no script on "Door" offers a function "take_damage"`, and the event goes on with the next action. That covers an unset or destroyed target, a missing or disabled script, a missing function, an error in the function, an argument that is not finite or is text over 4096 bytes, and calls more than 8 deep. An instruction, time or memory limit still stops the game. The function cannot wait: `host.wait` in it is such an error, but it can start a coroutine. An object the function destroys is gone from the next tick.

`result` keeps only what the variable holds exactly: a number, Boolean, text, a table of exactly three numbers for a vector, or an object. No result clears an object variable. Anything else warns once and leaves the variable as it was.
