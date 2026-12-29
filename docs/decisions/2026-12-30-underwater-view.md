# The view under water

Package P5B-285. What was built and why.

**What is under water.** `rot-scene/src/water_volume.rs` holds the one rule: a
point inside the Water's Size and above its Depth, in the object's own space,
and lower than the surface at rest plus `height_at` at its world x and z.
`Water:contains` asks it. Where several waters hold a point the highest
surface counts, as for buoyancy. Water turned on its side holds nothing.

**The pass.** `rot-render/src/underwater.wgsl` runs over the resolved HDR
picture before every other effect, so temporal anti-aliasing smooths the
waterline, and exposure and bloom see the finished water. The CPU tests the
near plane against each Water first. A view that is in none makes nothing.

- A ray starts at the near plane, not the eye, as the drawn surface is clipped
  there. It ends at the water's side, bottom or waves, found with steps the
  steepest wave cannot cross, and may go on into two more waters.
- The line is cut from the flat triangles the surface is drawn with. Cut from
  the waves themselves it was a centimetre off, a tenth of the picture at a
  near plane of 10 cm, and bare ground showed in the gap.
- Light is lost as `exp(-3 d / Visibility)`. Scene fog over the same metres is
  taken back out, or the two would add up.
- With 4 samples the loss is averaged over a pixel's four depths. Ambient
  occlusion is applied in the pass, or corners would show through the fog.

It reads three textures, one uniform and one sampler, and no storage buffer. A
view under water keeps one more HDR picture of its size. The surface shader's
16 textures and 8 storage buffers did not change.

**The surface from below.** Water with Underwater on is two-sided, by a shader
that differs only where the camera is below it. Other water keeps its shader.

**Left out.** Things that write no depth take the water of what is behind them;
fogging each in its own shader needs another input in shaders at their limit.

**Cost** at 1920 × 1080, Intel Iris Xe, debug build, load about 10, 1 and 4
samples: the pass 4.9 and 4.3 ms under, 3.6 and 3.3 ms half under. All passes
11.0 and 13.3 ms under; above, 7.5 and 13.1 with it on, 7.2 and 12.4 off.
