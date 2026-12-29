# Graded Look

Open [Graded](graded.scene.json) as a project and enter Play. The hall is
drawn with a warm lookup table, film grain and a light chromatic
aberration towards the edges. After two seconds of Play the script
[fade.lua](Assets/fade.lua) calls `host.post.set` to fade **Saturation**
to 0 over three seconds. The HUD text keeps its colour throughout.

The settings are under **Edit → Scene Display → Post-Processing**:
**Lookup Table**, **Lookup Strength**, **Film Grain**, **Grain Size** and
**Chromatic Aberration**. Pick `neutral-grade.png` as the **Lookup Table**
to see the image without the warm grade. Both strips were written by
`scripts/make_lookup_tables.py` and are imported as Linear Data.

Open [Turn](turn.scene.json) and enter Play to see **Motion Blur**. The
script [turn.lua](Assets/turn.lua) swings the camera from side to side;
the pillars blur as it passes the middle of the hall and are sharp again
as it stops at each end. Motion Blur is set to 1 under **Edit → Scene
Display → Post-Processing**; the Scene view and a paused game stay sharp.

Open [Moving](moving.scene.json) and enter Play to see an object blur
under a still camera. The script [slide.lua](Assets/slide.lua) slides the
block from side to side across the hall; it blurs as it passes the middle
and is sharp again as it stops at each end, while the pillars stay sharp.
