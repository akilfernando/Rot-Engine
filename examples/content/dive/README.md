# Dive

Open `dive.scene.json` and press **Play**. Every sixteen seconds the camera
goes down through the surface of **Lagoon** and comes back up. On the way up it
rests at the surface for four seconds, where a line crosses the view as the
waves cut it. Under the surface the view fades to the water's colour with
distance, and the surface shows from below.

Select **Lagoon**. In its **Water** component:

- **Depth** is how far down the water goes.
- **Underwater** is on. **Fog Color** and **Visibility** set what the view
  fades to and how soon, and **Distortion** how much it wavers.

`Assets/dive.lua` moves the camera and shows which side of the waves it is on
with `Water:contains(x, y, z)`. The drawing needs no script.

`make_dive.py` writes the scene.
