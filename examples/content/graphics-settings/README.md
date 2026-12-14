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

The second row changes the window in a built game. **Smaller** and
**Larger** step through the sizes that fit the display, **Window Mode**
switches between Windowed and Borderless, and **Vertical Sync** turns it
on or off. The line under the row shows the window now. In editor Play
the buttons only show the request on the Game view's toolbar. The script
[window_menu.lua](Assets/window_menu.lua) uses `host.window`; the choice
is saved and used at the next launch, and F11 still works.

The **Anti-Aliasing** button at the bottom steps through the scene's
anti-aliasing choices: MSAA 4x, MSAA 2x, FXAA, TAA and Off. Its label
names the one the game draws with now. Watch the posts' edges: TAA
smooths them over a few frames while the camera holds still. The script
[anti_aliasing_menu.lua](Assets/anti_aliasing_menu.lua) uses
`host.post.set`; the choice lasts until Play stops and is not saved. The
samples in the first status line limit MSAA only.
