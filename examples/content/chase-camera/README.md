# Chase Camera cart course

Open [Cart Course](cart-course.scene.json) and select **Play**. The Timeline
drives the orange cart around the wall and into its right turn.

The enabled Camera uses **Third Person Follow** with Cart as the target. In
stopped Game and Camera Preview it shows its 4.5-unit arm. In Play the sphere
probe pulls the camera forward while the wall crosses its view. The arm
returns at up to 3 units per second after the cart clears the wall. The
camera follows the cart's turn on the final stretch.

Move the mouse or the right stick to look around the cart. **Look X** and
**Look Y** are the camera's **Player Look** actions, and
[look.lua](Assets/look.lua) locks the cursor when Play starts. Up and
down stop at the pitch limits. Two seconds after you let go, the view
swings back behind the cart. The table below is the course without look
input.

| Fixed tick at 60 Hz | Arm distance | Expected view |
| --- | ---: | --- |
| 60 | 4.50 | Clear, looking along −Z |
| 120 | 1.73 | Obstructed, eye on the cart side of the wall |
| 165 | 3.26 | Recovering |
| 240 | 4.50 | Back at full arm |
| 330 | 4.50 | Looking along +X after the turn |
