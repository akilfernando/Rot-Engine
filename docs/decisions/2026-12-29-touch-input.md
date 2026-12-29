# Touch input

Package P5B-293. What was built and why.

## Where a finger comes from

The window toolkit (`egui-winit`) sends every finger as a touch event. For
the first finger down it also sends mouse events, right after the touch.
`rot-app/src/native_touch.rs` reads both and tells the finger's mouse events
from a real mouse's by their order and place. No third-party code changed.

What each window system sends was read in the source of `winit`, not tried:

| System | Begin, move, lift | Taken away |
| --- | --- | --- |
| Wayland | yes | yes |
| X11 | yes; the mouse also jumps to the first finger | never sent |
| Windows | yes; a pen arrives as a finger too | never sent |
| Others | not looked at | not looked at |

Where the system never says that it took a finger away, the game still hears
`cancelled` when the window loses the focus.

## One state a tick

A tick can come after many window events or none. Each finger therefore has
one phase a tick: a tap within one tick is `began` and then `ended` on the
next, and the movement of a finger adds up to what it really moved. The
frame carries them under `$touches`, only while there is one, so frames,
recordings and Play Checks of games without touch keep their bytes. The
runtime checks the promises again for frames made by hand.

IDs are 1 to 10 and are used again, as script authors expect small numbers
they can index by. The window's own numbers can be anything.

## The first finger is a mouse once

A script would otherwise see a click and a touch for one tap, and a Canvas
button would be pressed by both. The rules:

- A finger that goes down on a Canvas control belongs to the control. It is
  marked `ui` and is never the game's mouse.
- Any other first finger is the mouse too, and is marked `mouse`.
- A later finger never becomes the mouse, also after the first is lifted,
  though the window toolkit would move the pointer to it.
- **Touch as Mouse**, a project setting that starts on, turns the second rule
  off.

Focus loss, a pause and a scene change cancel fingers. A finger that stays on
the screen afterwards says nothing until it is put down again, as a held key
does.

## On-Screen Controls

One component with a kind, not two: a stick and a button share everything but
the shape of their value. It feeds an action by ID, as a source beside the
action's bindings, so scripts, control sets, processors, interactions,
recordings and network games need no change. Nothing about the control itself
is recorded, only the action it moved.

Sources add as a gamepad's stick and keys already did: a button is held while
any source holds it, and an axis sums and is limited to 1.

A control is held by one finger or by the mouse until that lets go, wherever
it slides. Letting go is decided by absence: a held control that is not in a
frame's list is released. That covers a disabled or destroyed object, a scene
change and a closed Canvas without a rule for each.

A Canvas in the world gets the pointer through a ray, one at a time, and does
not take several fingers. A control there would seem to work and lose its
finger, so it does nothing and the Inspector says so.

## Phone sizes

A phone in the size menu is its resolution and nothing else: the preferences
store a width and height as for any fixed size, and the view finds the phone by
its pixels. The
preferences reader refuses a whole file for a value it does not know, so a new
value would have cost an older editor all its settings. An older editor reads
the size as a custom resolution. A custom size typed with a phone's exact
pixels shows that phone.

The three shapes are a round hole, a notch and a pill, each upright and on its
side. The numbers are rounded from published screen layouts as remembered, and
not measured on a phone.

Corners and cut-out are painted by the editor over the picture. Captures for
tools do not have them, as they would hide what the game draws; the Canvas in a
capture is placed in the safe area as the view shows it.

Ctrl and the mouse stand for two fingers because phone emulators use the same
key. It works on phone sizes only, so Ctrl-click in other sizes is what it was.

## Safe area

The switch moves the anchors of the elements directly on the Canvas, in the
plan the frame is drawn from, before anything reads it. Painting, input, fitted
Texts, Follow and Edit Canvas therefore agree without a change of their own,
and nothing is written to the scene. The alternative, a smaller Canvas
rectangle, would have changed the scale from Reference Height as well.

`host.screen()` returns edges as places, not widths to keep clear, so
`safe.right - safe.left` is the room there is.
