# Timeline Files

Open the folder as a project, then open `yard.scene.json` or
`dock.scene.json` and choose **Play**.

Both scenes play one Timeline file, `Assets/Gate.timeline.json`. Its four
slots name what it drives: **Door** rises and falls, **Lamp**'s light
brightens and dims, and the view cuts from **Wide** to **Close** and back.

- In the yard, the **Director**'s Timeline binds Door to the Gate, Lamp to
  the Lamp, Wide to the Wide Camera and Close to the Close Camera.
- In the dock, it binds Door to the Hatch and Close to the Side Camera.
  Lamp is left unbound, so the Console shows one warning and the light
  track is skipped.

Select the **Director** to see the file and a row for each slot in the
Inspector. Pick another object for a slot to bind it.

To change the file, choose **Open in Timeline** on the Director's
Timeline and drag a key in **Window → Timeline**: the release writes
`Gate.timeline.json`, and the other scene plays the new keys. **Undo**
puts the file back.
