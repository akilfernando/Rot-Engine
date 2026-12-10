# Two Players

Open [players.scene.json](players.scene.json), connect two gamepads and
press **Play**. Each pad moves its own player with the left stick, and the
bottom face button makes it hop. The first pad to connect is Player 1 and
the second is Player 2. When a pad disconnects, its player stands still at
half height and keeps its place; the next pad to connect takes that empty
slot.

Both players use `Assets/player.lua` with a different **Slot** property.
The script reads its pad with `host.gamepad(slot)`. W A S D and Space move
neither player: the keyboard reaches only `host.button` and the other
existing calls.

The Play Check `players.scene.play-check.json` replays recorded input for
two pads, including Player 2's pad leaving and coming back. Run it from
**Window → Play Checks…**.

The guide page [Set up input](../../../docs/guide/input.md#several-gamepads)
explains slots.
