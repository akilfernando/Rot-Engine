# Curves

Open `lift.scene.json` and press Play. The orange platform rises two metres
in a second and a half, starting and ending gently, until its top is level
with the blue ledge. It waits there for a second, then drops back in a
second and a half, slowly at first and faster at the end. The cycle repeats
every four seconds.

`Assets/lift.lua` declares `lift` as a curve:
`{ curve = { { 0, 0, "smooth" }, { 1.5, 2 }, { 2.5, 2, "ease_in" }, { 4, 0 } } }`.
Each key is a time, a value and an optional ease for the stretch to the next
key. The script reads the height with `properties.lift:evaluate(time)` and
loops the time with `properties.lift.duration`, the last key's time.

Select **Platform** and look at its **Script** section: the `lift` row shows
the curve's shape. Click it to open the curve editor under the row. Drag a key
to change when the platform arrives or how high it goes, double-click the box
to add a key, or pick a shape from **Preset**. Press Play again to see the new
motion.
