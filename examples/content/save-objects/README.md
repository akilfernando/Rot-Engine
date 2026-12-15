# Save Objects

Open `crates.scene.json` as a project and choose **Play**.

Six crates stand in a stack. **Throw** sends the red ball into it and
leaves a yellow Marker where the ball started. **Save** saves every object
with the `level` tag (the crates, the ball and each Marker) under the key
`crates`. **Load** puts them back: the crates return to where they lay,
Markers thrown since the save go, and a Marker the save holds comes back.

Stop Play, start it again and choose **Load**: the stack is knocked over
again, as it was saved. Editor Play keeps its saves under
`.rot-cache/play-saves`; a built game keeps them in the player's data
folder.

The scripts in **Assets**:

- `SaveButton.lua` calls `host.save.objects("crates", "level")`.
- `LoadButton.lua` calls `host.save.restore("crates")`, which returns
  `false` before anything is saved.
- `Ball.lua` counts its throws. Its `on_save` returns the count and its
  `on_load` gets it back after a Load.

See [Save the objects in a level](../../../docs/guide/play-and-build.md#save-the-objects-in-a-level)
for what a save holds.
