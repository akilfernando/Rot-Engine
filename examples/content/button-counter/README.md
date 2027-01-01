# Button Counter

Open [Button Counter](counter.scene.json) and press **Play**. Press Space,
click, or press the gamepad's bottom face button. Each press logs the count
in the **Console**, makes the blue counter wider and greener and makes the
Sun brighter. On the third press the
door rises 2.5 units over half a second, and a second later the Tally scene
loads. It logs `Presses carried over` and the count, and its cube is as wide
as the counter was. The yellow Marker rises half a unit with each press.
It has a **Keep Across Scenes** component, so it goes into the Tally
scene at the height it reached and logs `Marker kept at 2.00 after 3
rises`. Stop and press **Play** again to start from zero.

[Tests/counter.lua](Tests/counter.lua) plays all of this. Choose **Window →
Run All Play Checks** to run it: one test presses twice and finds the door
shut, the other presses three times and follows the game into Tally.

The count is the `presses` Game Variable, listed in **Edit › Project
Settings… › Game Variables** with a default of 0. Every script in the
project shares it, and it keeps its value when a scene loads another.

Open **Counter.vscript** in **Assets**. Its `show_presses` function, under
**Functions**, takes a `count` input. It sets the counter's scale with a
calculation, `count × 0.25 + 0.5`, and sets its Mesh Renderer's **Tint** and
the Sun's Light **Intensity** with **Set Component Property**. **On Start**
runs it with `presses`, which is 0 when Play starts. The **On Button
Pressed** event reads the scene's `press` Input action. It adds 1 to
`presses` with **Add to Game Variable**, runs `show_presses` with the new
count, and, when `presses` is 3, runs a **Repeat** ten times that
moves the door up by `lift ÷ 10` and waits 0.05 seconds, then waits a
second and loads `tally.scene.json`. **Tally.vscript** reads `presses` in
its **On Start** event. **Marker.lua** counts its rises. Its `on_carry` returns the count when
Tally loads, and in Tally its `on_start` reads it back as `host.carried`,
which is nil in the first scene. Its `rise` property is a group of two
fields, `step` and `most`; select the Marker to see them in a foldout
under **Script**. It reads the Press action inside `pcall`, which returns
false in Tally, where there is no Press action.
