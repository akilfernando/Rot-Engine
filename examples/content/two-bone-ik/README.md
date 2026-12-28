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

## Look and stand

Open [Look and Stand](look-and-stand.scene.json) and press **Play**. The
runner stands with the left foot on **Step** and the right foot on
**Ramp**, and the head follows **Ball** as `Assets/ball.lua` moves it from
side to side.

Select **Head** under **Runner** and look at its **Look At**: **Target** is
**Ball**, and **Parent Share** 0.3 makes **Neck** take part of the turn. At
the far ends of the ball's path the head stops at **Left/Right Limit**.
Selecting **Head** draws the limits in the Scene view.

Select **LeftFoot** or **RightFoot**: each has a **Two Bone IK** with
**Stick to Ground** and **Match Rotation** on, and **Hips** set to **Hips**.
The left foot steps up onto **Step**, the hips go down so the right foot
reaches the ramp, and the right foot tilts to the ramp's slope. Untick
**Stick to Ground** to see the authored pose, with both feet at the same
height. The stopped scene shows that authored pose; the head and the feet
move in Play.

The runner comes from the [Runner Wave sample](../runner-wave/README.md):
Kenney's [Animated Characters 1](https://opengameart.org/content/animated-characters-1),
released under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
