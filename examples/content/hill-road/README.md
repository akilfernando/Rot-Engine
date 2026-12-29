# Hill Road

Open [Hill Road](hill-road.scene.json) and select **Play**.

- The red **Car** drives round the **Road**, a closed Path with a **Path
  Mesh** that follows the ground over the hills. Its **Mesh Collider** is
  what the wheels run on. [drive.lua](Assets/drive.lua) steers for a place
  on the path a little way ahead.
- The red **Hole Ball** falls through the hole in the **Ground** into the
  **Cellar**. The blue **Ground Ball** beside it stays up.
- The orange **Walker** crosses from one side of the hole to the other and
  goes round it, by its Nav Agent.
- Select **Stop**, then move **Point 3** of the Road: the road follows, on
  the ground. Select **Road** and choose **Component → Flatten Along Path**
  to level the ground under it, and **Edit → Undo** to put it back.
- Select **Ground** and choose **Tools → Sculpt Terrain → Hole** to cut
  another hole. Hold **Shift** to fill one.

`hill_road_sample_car_laps_the_road_and_one_ball_falls_through_the_hole`
(`rot-player`) checks the sample, and
`hill_road_builds_with_the_road_and_the_hole_the_editor_shows`
(`rot-editor`) its build.
