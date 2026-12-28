# Retarget

Open `retarget.scene.json` and press Play. Two characters run side by side:
the skinned Runner on the left and a Mannequin of boxes on the right. Both
play Run, and their arms and legs point the same way on every frame.

The Mannequin has no clips of its own. Select `Mannequin.glb` in **Assets**:
**Humanoid** lists the node each standard bone maps to, and **Take Clips
From** names Runner. Import gives the Mannequin a copy of each Runner clip,
"Run (Runner)" and "Wave (Runner)", baked onto its own bones. Its Animator
plays "Run (Runner)". Set **Take Clips From** to None and the copies go.

The Mannequin differs from the Runner on purpose. Its bones have Unreal
names (`pelvis`, `spine_01`, `upperarm_l`, `thigh_l`), each bone's axes
point along the bone instead of the Runner's, it has a fourth spine bone the
Runner lacks, its legs are 1.3 times as long, its torso 0.9 times and its
forearms 1.2 times. Its hips travel in proportion to its taller hips.

Each hand has a thumb and an index finger (`thumb_01_l`, `index_03_r`).
Under **Humanoid**, **Left Fingers** and **Right Fingers** show them mapped
to the thumb and index bones; the Run copy curls them as the Runner's do.
Pick another node for a bone to change the map: the copies are baked again,
and Edit → Undo or **Reset to Automatic** puts the map back.

`make_sample.py` generates `Mannequin.glb`, its sidecar and the scene from
the Runner's rest pose. The Runner and its Run clip come from Kenney's
[Animated Characters 1](https://opengameart.org/content/animated-characters-1),
released under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/),
via the [Runner Wave sample](../runner-wave/README.md), which also authored
the Wave clip.
