# Ragdoll

Open [Swinging Log](swinging-log.scene.json) and press **Play**. The runner
runs down the track into a log swinging across it. As it reaches the log it
goes limp, falls and comes to rest on the track.

The ragdoll was made with **Component → Create Ragdoll** on **Runner**, the
object with the Animator. Select **Hips**, **LeftUpLeg** or **LeftLeg** under
it to see what that made: a **Kinematic** Rigid Body, a Collider from the
bone to the next one, and, below the hips, a Joint to the bone above: a
Ball for the spine, head, upper arms and upper legs, a Hinge for the lower
arms and legs. While the bodies are Kinematic the Run clip moves them.

`Assets/runner_limp.lua` moves the runner along the track. When it reaches
the log it switches the Animator off and every bone's Rigid Body to
`dynamic` in one tick, so the bones keep the speed they were running at.
`Assets/log_swing.lua` swings the log on its own Kinematic Rigid Body.
**Reset** brings the running character back.

The runner comes from the [Runner Wave sample](../runner-wave/README.md):
Kenney's [Animated Characters 1](https://opengameart.org/content/animated-characters-1),
released under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
