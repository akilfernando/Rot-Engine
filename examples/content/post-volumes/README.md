# Post Volumes

Open [Courtyard](courtyard.scene.json) as a project and enter Play. The
camera stands in a sunlit courtyard, then the script
[walk.lua](Assets/walk.lua) walks it into the hall. The object **Hall Look**
has a **Post Process Volume** the size of the hall. It overrides
**Saturation**, **Vignette** and **Bloom**, so the hall is drawn almost
grey, darker at the edges and with a glow round the lamp. Over the volume's
**Blend Distance** of 3 units outside the hall the look fades in as the
camera approaches, and the courtyard keeps the scene's own settings from
**Edit → Scene Display → Post-Processing**.

Select **Hall Look** to see its box in the Scene view and its overrides in
the Inspector. Move the Scene view camera inside the box to see the hall's
look while editing.
