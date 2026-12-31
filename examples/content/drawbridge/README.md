# Drawbridge

Open [Drawbridge](drawbridge.scene.json) and press **Play**. The walker wants
to cross to the yellow marker, but the bridge is up. After three seconds the
bridge comes down and the walker sets off by itself. Next it wants to reach
the blue marker behind the wall. At thirteen seconds the wall falls over, and
the walker goes across it. Then it walks home, and the bridge and the wall go
back up.

`Assets/castle.lua` only turns the two hinges. The deck and the wall have a
**Collider** and no Rigid Body, so they are ground and walls to a **Nav
Agent**, and the ground follows them wherever they are. Nothing tells the
walker: an agent that found no way sets off when one opens.

`Assets/walker.lua` asks for each place once. The line at the top shows
`host.nav.up_to_date()` and how often `on_nav_changed` ran.

To see the ground change, open **View Presets → Physics Diagnostics** in the
Scene view and tick **Walkable Ground** while the game plays.

`make_drawbridge.py` writes the scene.
