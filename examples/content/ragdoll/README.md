# Ragdoll

Open [Swinging Log](swinging-log.scene.json) and press **Play**. The runner
runs down the track into a log swinging across it. When the log hits it, it
goes limp, falls and comes to rest on the track.

The ragdoll was made with **Component → Create Ragdoll** on **Runner**, the
object with the Animator. Select **Hips**, **LeftUpLeg** or **LeftLeg** under
it to see what that made: a **Kinematic** Rigid Body, a Collider from the
bone to the next one, and, below the hips, a Joint to the bone above: a
Ball for the spine, head, upper arms and upper legs, a Hinge for the lower
arms and legs. While the bodies are Kinematic the Run clip moves them.

`Assets/log_swing.lua` swings the log on its own Kinematic Rigid Body. Two
Kinematic bodies pass through each other, but scripts hear them meet:
`Assets/log_hit.lua` is on **Log**, which has the Collider, and its
`on_collision_enter` emits `log hit`. `Assets/runner_limp.lua` moves the
runner along the track and listens for that. It then switches the Animator
off and every bone's Rigid Body to `dynamic` in one tick, so the bones keep
the speed they were running at.
**Reset** brings the running character back.

## Get Up

Open [Get Up](get-up.scene.json) and press **Play**. The runner runs up and
down the track. Each time the log knocks it over it lies still for half a
second, gets up from its front or its back and runs on.

`Assets/runner_get_up.lua` gets it up in one tick. It asks
`animator:body_pose()` where the body lies and on which side, moves Runner
there, sets the bones back to `kinematic` and calls
`animator:play_from_pose` with the clip for that side. The bones are drawn
as they lay once more and blend into the clip over half a second.

Select **Runner** and open **Window → Animator** to see the two get-up
states in one group, **Getting Up**. Double-click it to open it. One
transition from the group leads back to Run.

`make_sample.py` writes the clips Get Up Front and Get Up Back into
`Runner.glb`, from a few poses given as joint angles, and the scene.

The runner comes from the [Runner Wave sample](../runner-wave/README.md):
Kenney's [Animated Characters 1](https://opengameart.org/content/animated-characters-1),
released under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
