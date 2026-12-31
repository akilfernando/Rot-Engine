# Model Gallery

Open `gallery.scene.json` and press **Play**. A stand shows twenty landscapes
one after another, each for a second and a half, and two of them are in
memory at a time.

Each landscape is a prefab with its own mesh and picture. Select
`Assets/atoll.prefab` and look at **Address** in the Inspector:
`models/atoll`. The scene does not name the prefabs. `Assets/gallery.lua`
asks for the addresses that begin with `models/`, loads the next one while
the last is shown, places it when it is ready, and releases the last.

To see the difference, choose **Window → Profiler**, open **Memory** and take
a snapshot while the game plays: the **By Address** rows name what is loaded.
Then select **Stand**, turn on **Load Everything** and play again.

The editor has the whole project in memory, so there the rows show what a
build would hold. Build the game to see the memory itself come back.

`make_model_gallery.py` writes the scene, the prefabs, the terrains and the
pictures. It needs no download.
