# Screen reflections

Open `screen-reflections.scene.json` and press **Play**. The floor of the room
is wet: it mirrors the lit signs, the walls, a thin rail and a steel ball. The
green cart rolls from side to side and its reflection goes with it.

Choose **Edit → Scene Display**. Under **Post-Processing**:

- **Screen Reflections** is on. Untick it to see the floor with only what the
  **Reflection Probe** gives it: the signs' light, but not the cart.
- **Mirror Distance** is how far a mirrored thing may be from the floor.
- **Roughness Limit** is the roughest surface that still mirrors. Select
  **Wet Floor**, open its **Material** and raise the **Roughness** to see the
  mirror soften and go.
- **Thickness** is how deep things are taken to be. At its most, the reflection
  of the wall behind **Rail** smears.

Where the picture does not show what a surface mirrors, such as the wall behind
the camera in **Steel Ball**, the probe's picture `Assets/room.hdr` stays.

`Assets/cart.lua` rolls the cart. The drawing needs no script.

`make_sample.py` writes the scene and the probe's picture. The guide is
[Lighting and appearance](../../../docs/guide/look.md#screen-reflections).
