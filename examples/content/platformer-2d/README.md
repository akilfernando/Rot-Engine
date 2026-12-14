# 2D platformer

Open [Platformer](platformer.scene.json) as a project and select **Play**.
Move with A and D or the arrow keys, jump with Space and drop through the
ledge with S or the down arrow.

The runner starts on a one-way ledge whose switch removes the **Gate**'s
tiles. The level runs 36 units to the right, past two more platforms, to
the **Back Room** under a roof at the right end.

**2D Camera** is a 16:9 orthographic camera whose **Follow Target** is
**Runner**. It holds still while the runner moves inside a 1.5 by 1.5
**Dead Zone**, keeps up over a quarter of a second across and half a
second up, leads by a quarter second of the runner's speed and looks 1
unit above it. Its **Level Bounds** keep the whole view inside x -9 to 27
and y -3.5 to 6.5, so the view stops at both ends of the level.

**Back Room** has a **Camera Area** over the room with **Room Camera** as
its camera and **Runner** as its target. Walking in blends to the closer
fixed view of the room over half a second; walking out blends back to the
following camera.

Checks: `platformer_2d_camera_follows_inside_the_level_bounds_and_the_back_room_shows_its_camera`
in `rot-player` runs the runner to the room and back, checks the active
camera, its blend and the camera pose every tick, and replays the same
input in editor Play's engine. The guide is
[Make a 2D game](../../../docs/guide/2d.md).
