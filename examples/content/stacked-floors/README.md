# Stacked Floors

Open [Stacked Floors](stacked-floors.scene.json) and press **Play**. The
orange walker goes back and forth along the path that runs under the
bridge. The blue climber walks up the south ramp to the middle of the
bridge, comes down the north ramp and climbs the east ramp to the upper
floor, where it stops on the green marker.

About four seconds in, the two agents pass each other at the bridge, one
above and one below, without stepping aside: they are more than 2 units
apart in height. The
ground under the bridge deck and under the upper floor has 2.8 units of
clear height, so it is walkable.

Each stop's height chooses the floor. In `Assets/tour.lua`, `{0, 3, 0}` is
the middle of the bridge deck; `{0, 0, 0}` would be the path below it.

To see the ground on both levels, open **View Presets → Physics
Diagnostics** in the Scene view and tick **Walkable Ground**.

The scene has a saved Play Check (**Window → Play Checks…**) that runs
20 seconds and checks where both agents are at the end.
