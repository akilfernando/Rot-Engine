# Breakables

Open [Crates and Sign](crates-and-sign.scene.json) and select **Play**.

- Press **F** to throw the red **Ball**, 8 kg at 20 units a second, at the
  wall of twelve 4 kg crates. Each crate has a **Breakable** with Strength
  12: the ones the ball hits hard enough turn into the eight pieces of
  [Crate Pieces](Assets/Crate%20Pieces.prefab), and the ball flies on. The
  Console says how hard each hit was, from [crate.lua](Assets/crate.lua).
  The pieces go after 10 seconds.
- Press **G** to throw the blue **Small Ball** at the **Sign**. The sign
  hangs from the **Beam** on a Hinge Joint with a **Break Force** of 60 N;
  its own 2 kg pull with about 20 N. The hit pulls it off, and
  [sign.lua](Assets/sign.lua) says how hard the pull was.
- Select **Stop** to put everything back.

The pieces were made with **Component → Create Pieces** on one crate, with
8 pieces and seed 1.

`breakables_sample_ball_breaks_crates_and_the_small_ball_drops_the_sign`
(`rot-player`) checks the sample.
