# Vehicle buggy course

Open [Buggy Course](buggy-course.scene.json) and select **Play**. Drive the
orange buggy over three bumps and up a 15° ramp to the finish line on the
platform. The green banner goes up when the buggy crosses it.

| Control | Keys | Gamepad |
| --- | --- | --- |
| Throttle | W or Up | Right Trigger |
| Reverse | S or Down | Left Trigger |
| Steer | A and D, or Left and Right | Left Stick X |
| Brake | Space | South |

The buggy is one object with a Dynamic **Rigid Body** (900 kg, Linear
Damping 0.45), a box **Collider** and a **Vehicle** with four wheels. The
front pair steers up to 28° and the rear pair drives with 6,500 N in all.
Each wheel shows on a child cylinder that rides its spring, steers and
spins; the white bar on each hub makes the spin visible.
[drive.lua](Assets/drive.lua) reads the four actions into the Vehicle's
`throttle`, `steer` and `brake`, and [finish.lua](Assets/finish.lua) raises
the banner from the finish line's sensor. The **Chase Camera** follows the
buggy with **Third Person Follow**.

Turn on **View Presets → Physics Diagnostics → Wheels** in the Scene view
during Play to see each wheel's spring and where its tyre touches.

The sample's reference test holds the throttle for the whole run with the
wheels straight: the buggy crosses the bumps, climbs the ramp and reaches
the finish box within 12 seconds.
