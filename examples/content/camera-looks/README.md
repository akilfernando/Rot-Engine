# Camera Looks

Open [Split](split.scene.json) as a project. The Game view is split in two:
**Left Camera** draws the left half and **Right Camera** the right half,
both looking at a red, a green and a blue block.

Select **Right Camera**. Its Camera's **Post-Processing** is **Own**, with
**Saturation** ticked and set to 0, so the right half is drawn in grey
while the left half keeps the scene's own settings from
**Edit → Scene Display → Post-Processing**. Set it to **Scene** and both
halves match; set it to **Off** and the right half is drawn without the
scene's grading and vignette.

The green block is on the **Marker** layer, and **Right Camera** has
Marker unticked under **Culling Layers**, so only the left half draws the
green block and its shadow. Tick Marker again and both halves show it. The
**Scene** view always shows every layer.

**Rim Light** is a spot light behind and left of the green block. Its Spot
Light has only **Marker** ticked under **Affects Layers**, so it lights the
block's shaded left side and leaves the floor and the other blocks alone.
Tick **Default** and a pool of its light appears on the floor.
