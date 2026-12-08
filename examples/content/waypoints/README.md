# Waypoints

Open `patrol.scene.json` and press Play. The orange walker goes to the North,
East, South and West posts in that order, turning to face each one, and then
starts again from North. It moves two metres a second: the three metres to
North take a second and a half and each diagonal between posts about 2.1
seconds. Console shows "Reached North Post" and so on as it arrives.

`Assets/patrol.lua` declares `stops = { "object" }`, a list of object
references. Select **Walker** and look at its **Script** section: `stops`
has one row per post. Drag another object from **Hierarchy** onto a row, use
**Add Entry** for another stop, or reorder the rows with **Move Up** and
**Move Down**. An empty row is skipped. The script moves with
`vec3.move_towards` and turns with `euler.look`.

`speed = { 2, min = 0.5, max = 8 }` is a number with a range: the Inspector
shows a slider from 0.5 to 8 with the number beside it.
`after_last = { "loop", options = { "loop", "stop" } }` is a dropdown: choose
`stop` and the walker stays at the last post instead of starting again.
