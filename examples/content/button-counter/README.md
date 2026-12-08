# Button Counter

Open [Button Counter](counter.scene.json) and press **Play**. Press Space,
click, or press the gamepad's bottom face button. Each press logs the count
in the **Console** and makes the blue counter wider. On the third press the
door rises 2.5 units over half a second, and a second later the Tally scene
loads. It logs `Presses carried over` and the count, and its cube is as wide
as the counter was. Stop and press **Play** again to start from zero.

The count is the `presses` Game Variable, listed in **Edit › Project
Settings… › Game Variables** with a default of 0. Every script in the
project shares it, and it keeps its value when a scene loads another.

Open **Counter.vscript** in **Assets**. Its **On Button Pressed** event
reads the scene's `press` Input action. It adds 1 to `presses` with **Add to
Game Variable**, sets the counter's scale with a calculation, `presses ×
0.25 + 0.5`, and, when `presses` is 3, runs a **Repeat** ten times that
moves the door up by `lift ÷ 10` and waits 0.05 seconds, then waits a
second and loads `tally.scene.json`. **Tally.vscript** reads `presses` in
its **On Start** event.
