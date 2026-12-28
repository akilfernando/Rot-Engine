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
| Handbrake | Left Shift | East |

The buggy is one object with a Dynamic **Rigid Body** (900 kg, Linear
Damping 0.05), a box **Collider**, an **Audio Source** with a looping
engine sound and a **Vehicle** with four wheels and an **Engine**. The
front pair steers up to 28° and the rear pair drives. The engine makes
80 to 100 N·m up to 6,500 rpm through four gears (6.0, 3.8, 2.7 and 2.0)
and a 4.3 final drive; it shifts up at 5,800 rpm and down at 2,500, and
tops out at about 30 m/s in fourth. Each wheel shows on a child cylinder
that rides its spring, steers and spins; the white bar on each hub makes
the spin visible. [drive.lua](Assets/drive.lua) reads the five actions
into the Vehicle's `throttle`, `steer`, `brake` and `handbrake`, and
sets the engine sound's pitch from `rpm`.
[finish.lua](Assets/finish.lua) raises the banner from the finish line's
sensor. The **Chase Camera** follows the buggy with **Third Person
Follow**.

Turn on **View Presets → Physics Diagnostics → Wheels** in the Scene view
during Play to see each wheel's spring and where its tyre touches.

The sample's reference test holds the throttle for the whole run with the
wheels straight: the buggy crosses the bumps, climbs the ramp and reaches
the finish box within 12 seconds.
