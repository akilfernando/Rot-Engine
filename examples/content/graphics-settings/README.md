# Graphics Settings

Open [Settings](settings.scene.json) and enter Play. The menu at the top
has **Low**, **Medium** and **High** buttons and a **Render Scale** slider.
The line under them shows what the game draws with now: the level, the
render scale, anti-aliasing samples, the largest Sun shadow map and the LOD
bias. The thin fence posts and their shadows show each change: at Low the
posts are softer and their shadows coarser. The menu text stays sharp at
every scale.

The project starts at High (**Edit → Project Settings… → Player →
Quality**). Each level's values are under **Low Quality**, **Medium
Quality** and **High Quality** on the same page. The script
[graphics_menu.lua](Assets/graphics_menu.lua) uses `host.quality.set` and
`host.quality.set_render_scale`; the player's choice is saved with the
game's settings and used again at the next launch.
