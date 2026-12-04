# Two Bone IK

Open [Lever](lever.scene.json) and press **Play**. The runner keeps running
on the spot while a script swings the lever beside it, and the right hand
stays on the red grip the whole time; the elbow bends back, toward
**Elbow Hint**.

Select **RightHand** under **Runner** and look at its **Two Bone IK**:
**Target** is **Lever Grip** and **Pole** is **Elbow Hint**. In each tick the
Run clip poses the arm, `Assets/lever.lua` turns **Lever**, and then the
component bends **RightArm** and **RightForeArm** so the hand reaches the
grip. Lower **Weight** to let the clip's arm swing show through, or move
**Elbow Hint** to the front to see the elbow bend the other way. The Scene
view shows the clip's pose; the bend shows in Play.

The runner comes from the [Runner Wave sample](../runner-wave/README.md):
Kenney's [Animated Characters 1](https://opengameart.org/content/animated-characters-1),
released under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
