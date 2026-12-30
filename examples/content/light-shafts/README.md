# Light shafts

Open `light-shafts.scene.json` and press **Play**. The room is full of mist.
Sunlight comes through the window in three beams, cut by the window's posts and
by the pillar, and through a door that slides open and shut every twelve
seconds: the beam behind it narrows and widens with it.

The Scene view opens outside the room, where nothing blocks the sun and all of
the fog is bright. The Game view looks into it.

Choose **Edit → Scene Display**. Under **Fog**:

- **Light Shafts** is on. Untick it to see the room without the beams.
- **Shaft Strength** multiplies the light, and **Scattering** is how far it
  leans towards whoever looks into it.
- **Shaft Quality** is how finely the beams are drawn.

Select **Torch**, a **Point Light**, or **Lamp**, a **Spot Light**. Each has
its own **Light Shafts** tick. **Lamp** casts shadows, so the table under it
cuts its glow; **Torch** casts none.

`Assets/door.lua` moves the door. The drawing needs no script.

`make_sample.py` writes the scene. The guide is
[Lighting and appearance](../../../docs/guide/look.md#light-shafts-in-fog).
