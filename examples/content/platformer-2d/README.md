# 2D platformer

Open [Platformer](platformer.scene.json) as a project and select **Play**.
Move with A and D or the arrow keys, jump with Space and drop through the
ledge with S or the down arrow.

The runner starts on a one-way ledge whose switch removes the **Gate**'s
tiles. The level runs 36 units to the right, past two more platforms, to
the **Back Room** under a roof at the right end.

**Level**'s Tilemap has three layers. **Ground** has Collision on and holds
the floor and platforms. **Decoration**, a stone wall behind the start with a
torch on each side, draws at Order Offset -1 and does not collide. The
torch is an **Animated Tile**: tile 25 plays tiles 25 to 28 at 8 frames a
second, so both torches flicker in step in Play. **Foreground**, a stone
pillar before the Back Room, draws at Order Offset 1, over the runner,
which passes behind it. **Ramp** is a sprite with a Polygon Collider of
three points that rises 3 units over 6, from the floor at x 7 to the top
of the second platform; the runner walks up it.

**Runner**'s **Sprite Renderer** has two **Clips** on its 4 by 2 sheet:
**idle**, frames 0-3 in **Ping Pong** at 4 a second, is the **Default
Clip**, and **run**, frames 4-7 in **Loop** at 12 a second. `runner.lua`
plays run while the runner moves and idle when it stands still. Select
**Runner** while the scene is stopped and use **Preview** at the bottom of
the Scene view to watch either clip.

**2D Camera** is a 16:9 orthographic camera whose **Follow Target** is
**Runner**. It holds still while the runner moves inside a 1.5 by 1.5
**Dead Zone**, keeps up over a quarter of a second across and half a
second up, leads by a quarter second of the runner's speed and looks 1
unit above it. Its **Level Bounds** keep the whole view inside x -9 to 27
and y -3.5 to 6.5, so the view stops at both ends of the level.

The project's **Pixel Size** is 455 × 256, one game pixel to each pixel of
the tile sheet, shown in whole-number steps with bars at any window size.
**2D Camera** has **Snap to Pixels** on, so the level moves in whole game
pixels while the camera follows.

**Back Room** has a **Camera Area** over the room with **Room Camera** as
its camera and **Runner** as its target. Walking in blends to the closer
fixed view of the room over half a second; walking out blends back to the
following camera.

Checks: `platformer_2d_camera_follows_inside_the_level_bounds_and_the_back_room_shows_its_camera`
in `rot-player` runs the runner to the room and back, checks the active
camera, its blend and the camera pose every tick, and replays the same
input in editor Play's engine.
`platformer_2d_runner_stands_idle_and_runs_moving_the_same_in_the_player_and_editor_play`
checks the runner's clip and frame each tick while it stands, runs and
stands again, in the player and in editor Play.
`platformer_2d_runner_climbs_the_ramp_and_passes_behind_the_foreground_the_same_in_editor_play`
checks the runner's height along the ramp and that the Foreground layer
draws over it at the pillar, in the player and in editor Play. The guide is
[Make a 2D game](../../../docs/guide/2d.md).
