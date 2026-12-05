# Button Counter

Open [Button Counter](counter.scene.json) and press **Play**. Press Space,
click, or press the gamepad's bottom face button. Each press logs the count
in the **Console** and makes the blue counter wider. On the third press the
door rises 2.5 units over half a second. Stop and press **Play** again to
start from zero.

Open **Counter.vscript** in **Assets**. Its **On Button Pressed** event
reads the scene's `press` Input action. It adds 1 to `presses`, sets the
counter's scale with a calculation, `presses × 0.25 + 0.5`, and, when
`presses` is 3, runs a **Repeat** ten times that moves the door up by
`lift ÷ 10` and waits 0.05 seconds.
