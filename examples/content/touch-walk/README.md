# Touch Walk

Open [walk.scene.json](walk.scene.json) and press **Play**. Drag the stick at
the bottom left to walk and hold or tap **Jump** at the bottom right, with
fingers on a touch screen or with the mouse. W A S D, the arrow keys, Space and
a gamepad work too: all of them feed the same two actions, `move` and `jump`.

In the Game view, open **Aspect Ratio or Resolution** and choose **Phone,
Notch** in either direction. The red hearts, the stick and the button keep clear
of the notch because **Safe Area** is on in the **Canvas**. Turn it off to see
the hearts go under it.

On a phone size, hold Ctrl and drag in Play for two fingers. The line at the top
counts the fingers `host.touches()` gives `Assets/walker.lua`.

Rot does not build for phones, and the sample has not been tried on a real touch
screen. The guide page [Set up input](../../../docs/guide/input.md#touch) lists
what touch does and does not do.
