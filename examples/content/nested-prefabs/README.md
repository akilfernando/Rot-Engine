# Nested Prefabs

Open `market.scene.json` as a project. Two **Market Stall** prefabs stand
on the square, and each holds a linked **Lantern** prefab. A third Lantern
stands on its own.

Double-click `Lantern.prefab` in **Assets** to open it in Prefab Mode.
Select **Flame**, change its scale or its Mesh Renderer tint, and choose
**Save Prefab**. Choose **Back to Scene**: all three lanterns show the
change, including the two inside the stalls. **Edit → Undo** restores the
Lantern file and the scene together.

Open `Market Stall.prefab` and drag `Lantern.prefab` from **Assets** into
the Hierarchy to give the stall a second lantern. It goes under the stall's
root and stays linked to the Lantern prefab.
