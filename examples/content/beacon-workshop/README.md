# Beacon Workshop

Open [Workshop](workshop.scene.json), enter Play and use A/D or the arrow
keys to roll the chrome beacon from the daylight yard into the kiln room.
Look for the amber furnace window and turquoise service lamp in the globe.

In Edit mode select **Workshop Reflection Probe** to inspect the influence
radius and its inward fade. Enable **Panel Shutter** and choose **Bake from
Scene** on the probe. The covered furnace disappears from the reflection.
Undo restores the previous panorama. The shutter and the cart are ordinary
scene objects that you can move, save and build into your own game.

The **Kiln Light Probe Volume** holds the room's baked diffuse light at 36
probes. Inside the doorway the trolley loses the open sky's blue fill,
takes the furnace's amber light by the window and dims again toward the
east wall. The small **Kiln Light Probe** in front of the furnace wins
inside its radius. Enable the shutter and choose **Tools → Bake All Light
Probes** to capture the room without the furnace; Undo restores the stored
light.

The room's walls, floor and fittings have **Static** ticked, and their sky
and bounce light is baked at each vertex. Faces against the floor or
another piece go dark, and the window divider, the service lamp and the
east track stop pick up the furnace window's amber. The walls are single
boxes with a vertex only at each corner, so they show little of the glow.
Enable **Panel Shutter** and the Scene view shows *Baked lighting: Out of
date*. Choose **Tools → Bake Lighting** to bake the room without the
furnace's glow, then **Tools → Bake All Light Probes** so the cart matches
it. Undo restores the stored lighting.
