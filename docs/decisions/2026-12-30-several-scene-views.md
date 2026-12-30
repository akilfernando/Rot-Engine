# Several Scene views, and Simulate

Package P5B-298. What was built and why.

**One view in use.** `SceneView` holds what belongs to one view: camera,
projection, 2D, draw mode, overlays, aspect. `ComponentWorkspace::view` is the
view in use and the other open ones are parked; while a view draws it takes
that place. So the code that draws, picks and edits is the same for each, and
commands, agents and saved views need not know that others exist.

**Which view.** A press, a wheel turn, a chosen tab or a shortcut over a view
puts it in use, and it stays in use when the pointer leaves. The pointer tools
follow the pointer, and stay with a drag until it ends. With one view open
both are always that view. A view that closes, or moves to another window,
ends its drag without an edit.

**Layouts.** An older editor cannot read a tree with a pane kind it does not
know and would load the default layout. So `layout.json` keeps its layouts
without the extra views, and those that have some again, whole, under `views`.
An older editor that rewrites the file drops only `views`.

**Cost.** Each view has a renderer slot, freed when it is hidden. A view not in
use keeps its last image while a digest of its frame is the same, but its draw
list is still built. With 5,000 objects in a debug build under load, one, two
and four views took 24, 27 and 61 ms a frame in the renderer (Intel Iris Xe,
1600x1000 in all), or 23, 35 and 92 ms while an object moved, and 23, 38 and
65 ms in the interface. One view took the same before.

**Simulate is Play with a flag**, read by the same worker: input claims are
refused, clicks for the game's Canvas are dropped, no gamepad is reported and
no network session is made. A script that hosts or joins gets the answer of a
failed attempt and goes on. Sound and saves are as in Play.

**Keeping changes** is **Apply to Scene**, which Play Values had for one
object. A second feature would do nearly the same, so this one took several
objects, one Undo step and a command. It works while the game runs: after Stop
there is no run to copy from. It copies the transform within the parent.

**Left out.** A second Game view, and gizmos while Simulate runs.
