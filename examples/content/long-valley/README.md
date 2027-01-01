# Long Valley

Open [Long Valley](long-valley.scene.json) and select **Play**. The walker
follows the painted path over two terrains, 1024 metres end to end, and
turns round near each end.

- **West** and **East** are terrains of 513 by 257 samples, one sample a
  metre. They stand edge to edge at X 0. Their shared edge has the same
  heights and paint, and the ground goes straight through it, so no line
  shows where they meet.
- Both are drawn in chunks. From the camera's first place about a quarter of
  their 524,288 triangles are left at a height of 1080 pixels. The path
  keeps its shape for as long as it can be seen.
- Select **East** and choose the Scene view's **Tools → Terrain Settings…**.
  **Match All Edges** says that the edges meet already. Sculpt **East** at that
  edge, then choose it again: its ground meets **West** once more.

[walk.lua](Assets/walk.lua) has the numbers of the path that
`make_long_valley.py` paints. That script writes the scene, both terrains and
the four ground pictures, and needs no download. It replaces changes made by
hand.

These tests check the sample:

- `long_valley_sample_has_two_terrains_that_meet` and
  `long_valley_sample_walker_keeps_to_the_path_over_both_terrains_and_back`
  (`rot-player`)
- `the_long_valley_sample_draws_a_share_of_its_triangles` (`rot-render`)
- `the_long_valley_sample_opens_as_neighbors_that_meet_already`
  (`rot-editor`)
