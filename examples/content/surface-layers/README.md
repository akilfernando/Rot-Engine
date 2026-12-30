# Surface layers

Open [Layers](layers.scene.json) as a project. The left half uses the two
features and the right half is the same without them:

- **Left Wall** has a **Height Map** (`bricks-height.png`) with **Height**
  0.03, so its mortar sinks 3 centimetres behind the bricks. **Right Wall**
  has the same colour and normal map on a flat face.
- **Left Car Body** and **Left Car Cabin** are metallic paint with a
  **Coat** of 1 and a **Coat Roughness** of 0.08: a sharp sky and sun over
  a softer red.
- **Left Table Top** is oak under varnish. `varnish.png` is both its
  **Coat Map** (red) and its **Coat Rough Map** (green): the varnish is
  worn through in a ring.

Press **Play**: the camera walks along the walls. Edit **Bricks with
Height** and drag **Height** to 0 to compare, or drag **Coat** on **Coated
Car Paint**.

The pictures and the scene are made by `make_sample.py` in this folder. The
guide is [Set the look](../../../docs/guide/look.md#give-a-surface-depth-with-a-height-map).
