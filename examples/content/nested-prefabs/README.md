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
root at the stall's origin, inside the counter, and stays linked to the
Lantern prefab. Set its **Position** to -1.5, 0, 0.6 in the Inspector so it
stands at the other front corner, then choose **Save Prefab**.

In the scene, the stalls and lanterns are marked **Prefab** in the
Hierarchy. Move the lone Lantern's Flame and select it: the Inspector's
**Overrides** list shows `Flame · Position` with **Apply** and **Revert**.
Right-click `Lantern.prefab` in **Assets** and choose **Find Uses** to see
all three lanterns, including the two that come with the stalls.

**Blue Stall** at the back of the square is a Prefab Variant of Market
Stall: it keeps everything from the stall except its blue awning and pale
flame. Open `Blue Stall.prefab`: its root reads **Variant of Market Stall**
and the Overrides list shows `Awning · Tint` and `Flame · Tint`. Change the
Lantern's Flame scale and save: the Blue Stall's flame grows too and stays
pale. To make your own, right-click `Lantern.prefab` in **Assets** and
choose **Create Prefab Variant…**.
