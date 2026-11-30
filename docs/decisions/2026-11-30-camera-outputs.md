# Camera outputs

2026-11-30. Agent decision for P5A-16, reviewed by Astra.

- An absent Camera output uses the existing gameplay selection and full
  drawable. An explicit viewport can participate in that selection or
  render independently. Its normalized rectangle starts at the bottom
  left. Convert shared edges to physical pixels with the same rounding
  rule. Order opaque regions by authored order and stable camera ID.
- The gameplay camera still supplies Lua's active camera and its blend.
  Resolve the active destination's output rectangle for each frame.
  Simulation, audio, and gameplay input each advance once. Keep Canvas
  and HUD tied to the presentation and primary gameplay region.
- A camera can instead produce one named RGBA8 sRGB render texture at a
  fixed pixel size. A material can use that texture for Base Color.
  Scene validation checks producers, readers, exclusions, and dependency
  cycles before publishing changes. A texture camera can exclude exact
  objects and all of their draw and shadow work so a monitor can display
  that camera's view without feeding its own image back into the pass.
- Derive texture order from authored materials and exclusions, including
  disabled objects that runtime scripts can re-enable. Camera motion
  changes view data without rebuilding that order. Missing runtime
  producers, including disabled cameras, use a visible fallback.
- Keep the public Scene, Game, and Camera Preview view identities.
  Prepare assets once for a presentation and encode its texture producers
  before the screen consumers. Keep independent per-camera culling, LOD,
  uniforms, and targets. Scope temporary targets and their sampled
  material bindings to the presentation and release them on resize,
  removal, or scene change.
- Old scenes retain a direct single-camera render path. Verify both
  outputs through the same presenter used by Game and the built player.
