# Force Volumes

Open [Fan and Updraft](fan-and-updraft.scene.json) and select **Play**.

- **Fan** blows along +X over the left of the floor. It starts off. Press
  **F** to switch it on: the orange **Crate** slides past the white
  **Mark** and stops on the floor beyond it. Press F again to switch it
  off. [fan.lua](Assets/fan.lua) calls `set_enabled` on the Fan's Force
  Volume.
- **Updraft** pushes up at 14 m/s² over the vent on the right, with
  Falloff 0.5, so its push weakens with height. The blue **Ball** rises
  until the push matches gravity and hovers there; Drag 1.5 stops it
  bobbing.
- **Slow Patch** on the far left has no push, only Drag 4. The red **Drop
  Ball** falls through it at about 2.5 m/s, then speeds up below it.

Select an object with a Force Volume to see its box and an arrow along its
push in the Scene view. In Play, turn on **View Presets → Physics
Diagnostics → Force Volumes** to see them all.

`force_volumes_sample_crate_passes_the_mark_only_with_the_fan_on`
(`rot-player`) checks the sample.
