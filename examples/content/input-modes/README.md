# Input Modes

Open [walk.scene.json](walk.scene.json) and press **Play**. Walk with W A S D,
the arrow keys or the left stick, jump with Space or the gamepad's bottom
face button, and hold E (or the gamepad's West button) for half a second to
dash. Press M to open a menu; Space or Enter then confirms and closes it
without a jump.

Open **Edit → Input Actions…** to see the four actions: `move` (a 2D Axis),
`jump`, `dash` (a Hold) and `confirm`. `move`, `jump` and `dash` are in the
`walk` control set and `confirm` is in `menu`; `Assets/walker.lua` switches
between them.

The guide page [Set up input](../../../docs/guide/input.md) explains each
setting used here.
