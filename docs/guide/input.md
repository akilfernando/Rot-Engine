# Set up input

An input action is a name, such as `jump` or `move`, that a script reads
instead of a particular key. You choose which keys, mouse buttons, mouse
movement and gamepad controls drive each action, and a player can change
them while the game runs. The full list of script functions is in the
[Lua input API](../LUA-API.md#input-objects-and-audio); this page shows how
to use them.

## Look at the Input Modes sample

Open `walk.scene.json` from the
[Input Modes sample](../../examples/content/input-modes/walk.scene.json).
The project's actions, saved in its `.rot-project.json`, are `move` (a 2D Axis on W A S D, the arrow keys and the left
stick), `jump` (Space or South), `dash` (E or West, a Hold of half a
second) and `confirm` (Space or Enter, for a menu). `walker.lua` in the
sample reads them. Open **Edit → Input Actions…** to see how each is set up.
The line at the bottom of its Game view names the controls of the device in
use, with no script.

## Add an action and bind controls

1. Choose **Edit → Input Actions…**, or **Edit → Project Settings…** and the
   **Input Actions** page. Stop Play first; the page cannot be edited
   while the game runs.
2. Choose **Add Button** for something that is down or up, such as a jump.
   Choose **Add Axis** for one value from -1 to 1, such as a throttle or the
   scroll wheel. Choose **Add 2D Axis** for movement.
3. Leave **Stable ID** as it is or type a short name. A script uses this ID.
   It cannot change once the action is applied. **Label (optional)** is the
   name shown in the list.
4. For a **Button**, press **Add Key** under **Button keys**, then choose a
   key from its menu or press **Capture** and press the key. Tick **Left
   Mouse**, **Right Mouse** or **Middle Mouse** under **Mouse Buttons**, and
   choose **Gamepad Buttons**. Left and right Shift, Ctrl and Alt are
   separate key choices. South is the lower face button. The page
   warns when F11 is chosen, because F11 toggles fullscreen in the Linux
   player, and when another action that can be on at the same time uses the
   same key.
5. Choose **Apply Action**. **Cancel** drops the draft. Applying is one
   step in the project's Undo history.

An action row in the list has **Edit**, **Clear Inputs** (remove every
binding and keep the action) and **Delete**. Deleting an action does not
change scripts that name it.

## Read an action from Lua

```lua
local jump = host.button("jump")
if jump.pressed then ... end

local throttle = host.axis("throttle")
local x, y = host.axis2d("move")
```

`host.button(id)` gives `held`, `pressed`, `released`, `triggered` and
`progress` for the current tick. `host.axis(id)` gives a number and
`host.axis2d(id)` gives `x, y`. An unknown ID raises an error that stops the
script. Mouse movement between ticks is added up and consumed once per tick.

To read a key that no action binds, use `host.key_down(name)`,
`host.key_pressed(name)` and `host.key_released(name)`. The name is the
key's ID, such as `"w"`, `"space"`, `"arrow_up"` or `"left_shift"`; an
unknown name stops the script with an error. Raw keys are recorded with the
rest of the input, so a replay reads them the same way. Keys typed into a
game Input Field are not raw keys. Ctrl and Alt reach scripts only when an
action in the project binds them.

`host.gamepad_connected()` tells whether a gamepad is connected.

## Several gamepads

A game for two to four players on one machine reads each player's gamepad
on its own. `host.button`, `host.axis`, `host.axis2d` and
`host.gamepad_connected` read the keyboard, the mouse and the first
connected gamepad only, so read every player through `host.gamepad(n)`:

```lua
local pad = host.gamepad(2)
if pad.connected then
    local x, y = pad:axis2d("move")
    if pad:button("jump").pressed then
        -- player 2 jumps
    end
end
```

There are four slots, numbered 1 to 4. A pad takes the lowest free slot
when it connects and keeps it until it disconnects. If the pad in slot 1
disconnects, the pad in slot 2 stays in slot 2, and the next pad to
connect takes slot 1. `host.gamepad_count()` returns how many slots hold a
pad, and `pad.changed` is true on the tick a pad connects to or disconnects
from the slot.

Each slot reads the same Input Actions from that pad's buttons, axes and
sticks alone: keys and the mouse never reach a slot. Dead zones, Invert and
Scale, control sets, and Hold, Tap and Double Tap work as they do for the
other calls, and each slot waits on its own Hold. An empty slot reads every
action at rest. All pads share the same bindings.

Recorded input and Play Checks keep each slot, so a run with two players
replays the same. The [Two Players](../../examples/content/two-players/README.md)
sample moves two objects with two pads.

## React in a Visual Script

A Visual Script can use the **On Button Pressed**, **On Button Released** and
**On Button Triggered** events. Set **Input Action** to a Button action; the
⌄ menu beside the field lists the project's buttons. They read the
same recorded input as `host.button`, so a Play Check or replay runs them
the same way, and a button in a control set that is off does not fire. See
[Script without code](visual-scripts.md#count-button-presses-repeat-and-calculate).

## Use axes and 2D axes

An **Axis** has **Negative keys (−1)** and **Positive keys (+1)**, a
**Gamepad Axis** (a stick direction or a trigger), and a **Mouse Axis**
(**Mouse X**, **Mouse Y** or **Scroll Wheel**). **Sensitivity** scales the
mouse value, and a negative value reverses it. The keys, the gamepad value
and the mouse add together, and the keys plus the gamepad are limited to
-1 to 1.

A **2D Axis** has **Up keys**, **Down keys**, **Left keys** and **Right
keys**, a **Gamepad Stick** and optional **Mouse Motion**. A script reads it
as `x, y` with up as positive y for keys, the stick and the mouse alike. A
diagonal from two keys is as long as a straight push, and the stick's dead
zone is a circle, so keys and the stick together are never longer than 1.
**Mouse Motion** adds this tick's movement times **Sensitivity** on top.

Left and right stick Y read negative when pushed up in a 1D **Gamepad Axis**,
as Mouse Y does. Triggers run from 0 at rest to 1 fully pressed.

## Reshape an axis

Under an Axis or 2D Axis, these settings change the value that scripts read:

- **Invert** flips it. A 2D Axis has **Invert X** and **Invert Y**.
- **Scale** multiplies it, mouse movement included.
- **Dead Zone** ignores small stick or trigger values. Tick **Override** to
  use this action's own value in place of the project's. **Override**
  starts at 0.15.

**Gamepad Dead Zone**, at the top of the **Input Actions** page, is the
project's dead zone. It applies to every action without an override and is
included in builds. The default is 0.15.

Recorded input and Play Checks keep the values the devices gave. The shaping
applies when the game reads them.

## Use Hold, Tap and Double Tap

A Button's **Interaction** decides when scripts see it trigger: **Press** (the
default), **Hold**, **Tap** or **Double Tap**. Each of the last three has a
time, **Hold Time**, **Tap Time** or **Double Tap Time**, from 0.05 to 10
seconds. A new Hold starts at 0.4, a Tap at 0.2 and a Double Tap at 0.3.

- A Hold triggers once the button has been down for its time.
- A Tap triggers at a release within its time of the press.
- A Double Tap triggers at a second press within its time of the first.

Read it with `host.button(id).triggered`, which is true for one tick, or the
**On Button Triggered** event. `host.button(id).progress` runs from 0 to 1
while a Hold charges. The times count real ticks, so a Hold also completes
at time scale 0. A hold cut off by Pause, a loss of focus or its control set
turning off never triggers. `held`, `pressed` and `released` are the same
with or without an interaction.

## Switch control sets for menus

To use the same key for different things, such as Space to jump while walking
and to confirm in a menu, give each action a **Control Set (optional)** name,
such as `walk` or `menu`. A script switches sets with
`host.disable_control_set(name)`, `host.enable_control_set(name)` and
`host.use_only_control_set(name)`, and reads one with
`host.control_set_enabled(name)`.

- An action in a set that is off reads as at rest.
- A button already held when its set comes back on stays at rest until it is
  released, so switching never makes a press or a release that did not happen.
- Actions in no set are always on. Every scene starts with all sets on.
- Set changes take effect on the next tick and are refused outside a tick,
  so `on_start` cannot switch sets.

The sample's `walker.lua` calls `host.use_only_control_set("walk")` on its
first update and `"menu"` when the player presses M, so the Space that
closes the menu is not a jump.

## Show the control for the device in use

Type `{action:jump}` in a Canvas **Text** to show what the player presses for
`jump`. `Press {action:jump} to jump` reads `Press Space to jump` on the
keyboard and mouse and `Press South to jump` on a gamepad, and changes in the
frame the player switches. The [Build game UI](ui.md#show-the-button-to-press)
page has the details, and the Input Modes sample has a line of them.

The device in use starts as the keyboard and mouse. It changes to:

- the gamepad, when the player presses any button of the first gamepad, or
  pushes a stick or trigger past **Gamepad Dead Zone** (never less than 0.15);
- the keyboard and mouse, when they press any key or mouse button, move the
  mouse 24 pixels within half a second, or turn the wheel half a notch;
- touch, when they put a finger on a touch screen. Prompts then name the
  keyboard's and mouse's controls.

Connecting a gamepad, a stick that drifts inside the dead zone and a bumped
mouse change nothing.

**Gamepad Labels**, under **Gamepad Dead Zone** at the top of the **Input
Actions** page, chooses how gamepad buttons are named: **Neutral** (South,
Left Shoulder), **Xbox** (A, LB), **PlayStation** (Cross, L1) or **Nintendo**
(B, L). Names go by the button's position. It is one choice for the project,
is included in builds, and does not follow the gamepad that is plugged in.
The Lua reference lists [every name](../LUA-API.md#prompt-names).

To translate a name, add a string for it in **Localization**, such as
`input.key.space` or `input.gamepad.south`.

A script reads the device with `host.input_device()`, which returns
`"keyboard"`, `"gamepad"` or `"touch"`, reads a prompt with `host.binding_prompt("jump")`,
and can act on a switch:

```lua
return {
  on_input_device_changed = function(transform, properties, device, host)
    host.set_cursor_visible(device == "keyboard")
  end,
}
```

The device is part of each tick's recorded input, so a Play Check replays the
same switches. In a game for several gamepads it is that of the player with
the keyboard, the mouse and the first gamepad; `host.input_device(2)` tells
whether anyone holds slot 2.

## Touch

The [Touch Walk sample](../../examples/content/touch-walk/README.md) has a stick,
a button and a script that counts fingers.

A game reads fingers on a touch screen in two ways:

- As the mouse, with nothing to set up. The first finger moves the mouse
  and holds its left button, so a game made for a mouse can be tapped and
  dragged.
- Each finger on its own, with `host.touches()`:

```lua
return {
  on_update = function(transform, properties, dt, host)
    for _, touch in ipairs(host.touches()) do
      if not touch.ui and touch.phase == "moved" then
        transform.translation[1] = transform.translation[1] + touch.dx * 0.01
      end
    end
  end,
}
```

Each finger has an `id` from 1 to 10, a `phase` (`"began"`, `"moved"`,
`"ended"` or `"cancelled"`), a place in the same pixels as the mouse, and how
far it moved. The [Lua reference](../LUA-API.md#touch) lists every field and
what a script can rely on.

Two fields keep one tap from counting twice:

- `touch.ui` is true for a finger that went down on a Canvas control. The
  control has it, and Input Actions do not see a click.
- `touch.mouse` is true for the finger that is also the mouse. A script that
  reads both touches and the mouse can skip one of them.

Any finger can press a Canvas control while another is on the game. To keep
touch and the mouse apart, turn off **Touch as Mouse** at the top of the
**Input Actions** page. It is one choice for the project and is included in
builds. Canvas controls take a finger either way.

A game that pauses, loses the window's focus or changes scene cancels its
fingers. They say nothing more until they are lifted and put down again.

### Sticks and buttons on the screen

A Canvas can hold an **On-Screen Control**: a stick or a button that feeds an
Input Action. [Build game UI](ui.md#put-a-stick-or-a-button-on-the-screen)
shows how to add one.

- It is one more control of the action, beside its keys, mouse and
  gamepad. A button action is held while any of them holds it. A stick adds
  to a gamepad's stick, and the sum is never longer than 1. It goes through
  the action's dead zone, its processors, its interaction and its control set
  as a gamepad's stick does.
- A finger on a control counts as touch. The mouse on one
  counts as keyboard and mouse.
- It lets go when the finger is lifted or taken away, when its object is
  disabled or destroyed, and when the game pauses, changes scene or loses the
  window's focus. After that, put the finger down again.
- In split screen it is the main player's, as the keyboard is.
  Extra players in Play each have their own window and their own controls. A
  network game reads it on the player's own computer and sends the action.
- The finger is in `host.touches()` with `ui = true`. The mouse on a control
  does not press the action bound to its left button, but its movement still
  counts for a Mouse axis.

## Show a binding and let the player rebind

`host.bindings(action)` returns the current sources, and
`host.binding_names(action)` returns a name for each one to show, such as
`Space`, `Left Mouse` or `Gamepad South`, in the same order. The names are
English only. To let the player change a control:

1. Show the names from `host.binding_names(action)` and a button for each.
2. When the player presses it, call `host.capture_binding(action, slot)`.
   `slot` counts from 1; use the number after the last slot to add a source.
   Escape, Tab and F11 cannot be captured.
3. The next accepted key, mouse button, mouse motion or gamepad control
   replaces that slot. A script can listen with
   `host.on("binding_changed", callback)`, which gets `{action, slot, source}`.
4. `host.reset_bindings()` restores the authored controls.

Which sources a slot accepts depends on the action: a Button accepts a key,
mouse button or gamepad button; an Axis accepts a key, mouse motion or wheel,
or a gamepad axis.

### What is saved

An accepted rebinding is saved with the game's settings, so the next launch
starts with it. `host.reset_bindings()` also removes the saved choices. In
the editor, **Edit → Clear Play Save Data…** clears what Play saved.

A saved rebinding applies only while the action is exactly as it was authored
when the player changed it. If you change the action in the editor, whether
its keys, label, control set, interaction or processors, a player's saved
rebinding of that action is dropped and the authored controls return.

## Actions belong to the project

Input actions are saved once for the project, in `.rot-project.json` beside
the scenes, under `actions`. Every scene in the project uses them: a binding
changed on the Input Actions page works in every scene, after
`host.load_scene` and with an additive scene, in Play and in a build. Each
change is one step in **Edit → Undo** and does not mark the scene as
changed. **File → New Scene** makes a scene that uses the same actions.

A scene that has never been saved has no project, so the page asks you to
save it first. A scene file that still holds its own `actions`, from before
actions moved to the project, does not open; move its `actions` into
`.rot-project.json`. Control sets still start all on in every scene.

Changing any action marks every Play Check in the project as out of date,
with the input map named as the reason; capture them again.

## Test with Play Checks

**Play Checks** can save and replay input frames, including the fractional
mouse values, each gamepad slot and each finger. See [Play and build](play-and-build.md#run-every-play-check).

## Work with an AI app

An AI app can list the project's actions with `behavior_inspect`, read one
with `behavior_action`, create or replace one with `behavior_action_set` and
delete one with `behavior_action_remove`, all through `rot_tools`. Each change
edits the project's map as one Undo step and leaves the scene unchanged. `behavior_action_set` takes up to four keys, and a
key of F11 is saved with a warning. See [Work with an AI app](ai.md) for
connecting an app.

## Limits

- Several gamepads: rumble and Canvas menus use the first connected pad
  only, and the other pads' buttons still reach `host.gamepad(n)` while a
  menu has focus. There is no join screen, no keyboard player slot and no
  binding for one pad only. Several pads have been tested with recorded
  input only, not with real controllers.
- Rumble: `host.gamepad_rumble(low, high, seconds)` runs in built games and
  `rot-player` windows, not in the editor's Play view. It has not been tried
  on a real controller.
- Response curves are not available; Invert, Scale and Dead Zone are the
  only shaping.
- Prompts and `host.binding_names` give names only: there are no pictures of
  buttons. Rot does not detect the make of a gamepad. Nobody has yet switched
  between a real keyboard and a real gamepad to watch a prompt change.
- Rot does not build for phones or tablets. Touch works in the desktop game
  and in the editor's Game view, on a computer with a touch screen.
- Nobody has tried touch on a real touch screen: it has been tested with
  events sent by tests only. What the window system sends was read from its
  source for Windows, X11 and Wayland. A pen may arrive as a finger on
  Windows. On X11 the mouse also jumps to the first finger, whatever **Touch
  as Mouse** says.
- With split screen, touches are read in the main view only.
- An editor from before touch does not open a project with **Touch as Mouse**
  turned off, or a Play Check or recording that holds a finger or the touch
  device.
- The Input Actions list does not show an action's interaction or processors;
  open **Edit** to see them.
- An off control set still lets a Chase Camera's look action take mouse
  motion.
