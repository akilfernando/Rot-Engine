# Light shapes

Open [Light Shapes](light-shapes.scene.json) as a project for a room with
three lights:

- **Window Light** is an **Area Light**: a rectangle of 2 by 1.3 metres in
  the wall's opening. The daylight softens across the floor and its
  reflection on the polished floor is as wide as the window.
- **Patterned Lamp** is a **Spot Light** with `window.png` as its
  **Cookie**, so it throws a paned window on the back wall.
- **Round Panel** is an **Area Light** with the **Disc** shape under the
  ceiling.

Select **Window Light** and drag a square on its edge to resize it, or tick
**Two-Sided**. Choose **Bake Lighting** in the **Tools** menu to add the
light that bounces off the floor and walls; press **Undo** to compare.

Open [Leaf Shade](leaf-shade.scene.json) for a yard under a tree. **Sun** is
a **Directional Light** with `leaves.png` as its **Cookie**, repeated every
5 metres. Change **Cookie Size**, or move **Sun** to slide the shade.

Both pictures are made by `python3 scripts/make_light_cookies.py window FILE`
and `python3 scripts/make_light_cookies.py leaves FILE`. The guide is
[Lighting and appearance](../../../docs/guide/look.md).
