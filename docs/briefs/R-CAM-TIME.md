# Advance time-driven material shaders in secondary cameras and render textures

**Outcome.** A time-driven material shader advances identically in the main viewport, a secondary Game camera and a camera render texture.

**Facts at `2aafab5e`.** [render_draw_scene](../../crates/rot-render/src/lib.rs) sets the material shader clock with `material_shader::set_time(&mut lighting, &groups, material_shader::view_time(navigation.shader_time, draw.shader_time))`. [camera_presentation::scene_packet](../../crates/rot-render/src/camera_presentation.rs) builds `SceneCallback` for both secondary Game cameras and [camera_texture.rs](../../crates/rot-render/src/camera_texture.rs), but omits `material_shader::set_time`, leaving `time` frozen at `0.0`.

1. Share the lighting-packet / material-shader time setup between `render_draw_scene` and `camera_presentation::scene_packet` so main viewports, secondary Game cameras and camera render textures receive the same shader clock. Keep broader `SceneCallback` or composite resource unification out of this fix.
2. Add a regression check that fails on the original code: test the same time-driven material at two distinct times in the main viewport, a secondary Game camera and a camera render texture (packet unit test plus offscreen GPU readback probe).
3. Run `python3 scripts/check.py --base main` and `python3 scripts/check.py --gpu`. Coordinate with `work/P5B-88` if it touches [lib.rs](../../crates/rot-render/src/lib.rs).

**Sample.** Use a minimal time-driven `surface(...)` shader (as in [material_shader_probe.rs](../../crates/rot-render/src/material_shader_probe.rs)) rendered across all three camera paths.
