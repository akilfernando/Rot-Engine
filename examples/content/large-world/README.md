# Large World

Open `world.scene.json` and press **Play**. The walker goes along a road
through twelve scenes, 480 metres in all, and turns round at the end. Four or
fewer of the scenes are in the game at a time: each comes before the walker
reaches it and leaves behind him.

`world.scene.json` holds the walker, the camera, the light and one object for
each part. Select **Meadow** and look at its **World Part** component: its
**Scene File**, the box around it, and the **Load Distance** and **Unload
Distance** drawn as rings in the Scene view. **Open Beside** shows the scene
of a part. To start somewhere else, move the Scene view there and choose
**Edit → Play From Scene View**.

Each part has a coin with the tag `coin`. `Assets/walk.lua` calls
`host.save.objects("coins", "coin")` when one is taken, so a part that comes
back does not have its coin again.

`make_large_world.py` writes the scenes, five terrains and twelve ground
pictures. It needs no download.
