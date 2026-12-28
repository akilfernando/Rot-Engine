# Guard Senses

Open [Guard Senses](guard-senses.scene.json) and press **Play**. The
guard's **Can See** has a cone of 140 degrees and an eye height. A loose red tile east of the wall clatters after six seconds and
every fourteen after that: [Clatter.lua](Assets/Clatter.lua) calls
`host.ai.noise`, and the guard's **Heard Noise** branch sends it to look.
An orange debug sphere shows how far the noise carries. It makes no sound.

The visitor uses **Find Spot** to stand where the wall hides it from the
guard, and moves when the guard comes round. At about nine seconds the
guard sees it, chases it, and loses it behind the wall again.

1. Select **Guard** before you press Play to see its cone in the Scene
   view, and in Play in both views.
2. Select **Visitor** in Play to see the places it scored. The green
   mark is where it goes; faint dots are places the wall does not hide.
3. Stop, set the guard's **Can See** **Angle** to 90 and play again: the
   guard walks to the tile without seeing the visitor.
