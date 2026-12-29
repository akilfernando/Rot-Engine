# Torch cellar

Open [Cellar](cellar.scene.json) as a project and select **Play**. Move
with A and D or the arrow keys.

Every sprite and the **Walls** Tilemap have **Lit** ticked, except the two
torches, which show their own colors. **Moonlight** is a Global **Light
2D** at a low Intensity. Each torch holds a Point light, and the
**Keeper** carries a **Lamp** with an **Angle** of 70, a cone that
`keeper.lua` turns to the way the keeper faces.

`Assets/Cellar.atlas` packs the seven pictures of the folder into one
page, so all the sprites and the Tilemap share a texture. Select it to see
the page and how full it is.

`make_cellar.py` draws the pictures and writes the scene.
