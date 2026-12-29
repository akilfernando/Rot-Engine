# Generated LODs

Open [Generated LODs](auto-lod.scene.json). Two copies of the same rock
stand in front of the camera: one close, one 60 m away.

Select `Assets/Rock.glb` in **Assets**. Its **LOD Count** is 2, with
**LOD 1 Triangles** at 50% and **LOD 2 Triangles** at 25%, so the editor
made two lower-detail meshes when it imported the rock. Mesh pickers list
them as **Rock.glb · Rock · LOD 1** and **Rock.glb · Rock · LOD 2**.

Select **Near Rock** or **Far Rock** and open **Level of Detail** in its
**Mesh Renderer**: LOD 1 starts at a Screen Height of 30% and LOD 2 at
15%. The near rock fills more of the view and draws the full mesh; the
far rock is below 15% and draws LOD 2. Switch the Scene view to
**Wireframe** and move closer to the far rock to see it change.

Both rocks have **Cross-Fade** on, so in Play they fade between levels
over 0.3 s. To see it, press **Play**, select **Camera** and drag its
Position **Z** slowly from 6 to 12 and back while you watch **Near Rock**
in the Game view. The levels look much alike; to see the fade clearly, set
the **Geometry** of LOD 1 to **Cube** first.

`make_sample.py` builds `Assets/Rock.glb`, its sidecar and the scene with
the Python standard library. Change the rock or the scene there and run
it again.
