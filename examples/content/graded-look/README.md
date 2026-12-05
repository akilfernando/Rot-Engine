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
