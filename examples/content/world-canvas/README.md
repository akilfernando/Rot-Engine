# World Canvas

Open [World Canvas](world-canvas.scene.json) and select **Play**.

- The red **Guard** walks from side to side. **Guard Bar**, its name and
  health, is a **Canvas** with **Space** set to **World**, a child of the
  guard, with **Face Camera** set to **Full**. It passes behind the **Wall**
  with the guard. Its **Reach** is 0, as it has nothing to press.
- Click **Open** on the **Door Panel** beside the door: the door rises and
  the panel's text changes. Click **Shut** to lower it. The panel turns with
  its object, so it is drawn at a slant.
- Select **Stop**, select **Door Panel** and choose **Edit Canvas** in the
  Game view to arrange the panel flat.
- [guard.lua](Assets/guard.lua) moves the guard and sets the bar's **Fill**.
  [door-button.lua](Assets/door-button.lua) runs on the button's click.

`world_canvas_sample_door_opens_from_its_panel` (`rot-player`) checks the
sample.
