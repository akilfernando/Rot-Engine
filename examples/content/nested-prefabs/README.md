# Nested Prefabs

Open `market.scene.json` as a project. Each of the two red **Market Stall**
prefabs and the **Blue Stall** variant holds a linked **Lantern** prefab.
A fourth lantern stands on its own. In front, a **Brazier** stands beside
its **Fire Brazier** variant.

## Find all four lanterns

Right-click `Lantern.prefab` in **Assets** and choose **Find Uses**.
Under **Open scene**, choose **Select All Instances**. Look for three
lanterns under stalls and one at the top level of the Hierarchy.

To try moving the file, start with an empty `Assets/Lights` folder in a
copy of the project. On Linux or Windows, right-click `Lantern.prefab`, choose
**Move to Folder…**, select **Assets/Lights** and choose **Move**.
Run **Find Uses** again on the moved file. The same four lanterns should
appear. Use **Move to Folder…** to put it back in **Assets**. Scene Undo
doesn't move files.

## Change the shared flame

Double-click `Lantern.prefab` to open it in **Prefab Mode**. Select
**Flame**, change its scale, choose **Save Prefab**, then **Back to Scene**.
All four flames change size. The blue stall keeps its pale flame because
the variant overrides the tint. Use **Edit → Undo** to restore the file
and the scene together.

Try moving the lone lantern’s **Flame** in the scene. The Inspector’s
**Overrides** list shows `Flame · Position` with **Apply** and **Revert**.
Choose **Revert** to put the flame back.

## Explore the variant

Open `Blue Stall.prefab`. Its root reads **Variant of Market Stall**.
Look for `Awning · Tint` and `Flame · Tint` in **Overrides**. Return to
the scene. To make your own variant, right-click `Lantern.prefab` in
**Assets** and choose **Create Prefab Variant…**.

## Change any field, add and remove components

Open `Fire Brazier.prefab`. Its root reads **Variant of Brazier**. Select
**Fire**: its Light's **Range** is 8 where the Brazier's is 3, it has a
**Particle System** the Brazier lacks, and the Brazier's solid flame
**Mesh Renderer** is gone. **Overrides** lists them as
`Fire · Point Light Range 3 → 8`, `Fire · Particle System · Added` and
`Fire · Mesh Renderer · Removed`; **Revert** puts one back. Back in the
scene, select the placed **Fire Brazier** and change its Bowl's
**Mesh Renderer** cast shadows, or add an **Audio Source**: the same
kinds of rows appear on the placed copy. Adding a child object to it is
still refused.

Open `Brazier.prefab`, set the Fire Light's **Intensity** to 4 and choose
**Save Prefab**. Both braziers grow brighter; the variant keeps its range.

## Add another lantern to each stall

Open `Market Stall.prefab` and drag `Lantern.prefab` from **Assets** into
the Hierarchy. The new lantern starts at the stall’s origin, inside the
counter, and stays linked to the Lantern prefab. Set its **Position** to
`-1.5, 0, 0.6` in the Inspector so it stands at the other front corner.
Choose **Save Prefab** and **Back to Scene**.
