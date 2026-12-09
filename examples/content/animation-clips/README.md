# Animation Clips

Open `clips.scene.json` as a project and choose **Play**.

Three clip files in **Assets** move seven objects, each from where it
stands:

- **Spin** turns the two coins once every two seconds. A third coin, from
  `Coin.prefab`, appears in front of door A once it is open and spins too.
- **Bob** lifts the two platforms 1.5 and lowers them again. The second
  plays at Speed 1.5. The red ball rides the first platform.
- **Open** slides a door up 2.6 once. Door B opens on start at half speed.
  Door A waits for the blue ball to land on the yellow pad: `Pad.lua` calls
  `play()` on the door's Animation Player.

Select a coin to see its **Animation Player** card with the Spin clip's dope
sheet. Choose **Preview** to play the clip in the Scene view. A key edit
there changes `Spin.anim.json`, and both coins and the prefab's coin
follow it. **Edit → Undo** restores the file.

Right-click `Spin.anim.json` in **Assets** and choose **Find Uses** to list
the scene and the prefab that play it.
