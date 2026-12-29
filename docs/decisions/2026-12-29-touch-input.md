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
