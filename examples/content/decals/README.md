# Decals

Open [Decals](decals.scene.json) as a project. **Arrow Low** and
**Arrow High** project an arrow up the ramp; where they overlap, Arrow
High's higher **Sorting Order** draws on top. **Scorch** lays a burn mark
across the floor and the crate standing on it.

Open [Crack and Puddle](crack-and-puddle.scene.json) for decals that
change how the surface is lit. Select **Dented Crack**: its Decal has a
**Normal Map** (`crack-normal.png`, imported as **Linear data**) with
**Normal Strength** 1.5, so the crack's walls catch the sun on one side
and fall into shade on the other. Set **Normal Strength** to 0 and the
crack looks printed on. Select **Wet Patch**: its **Roughness** is 0.1,
so it shows the sun's highlight; set it to 0.9 and the patch looks like
dull paint.

A decal paints its own colour over the surface; it cannot read the
surface's. Decals show with the **Surface HDR** display.
