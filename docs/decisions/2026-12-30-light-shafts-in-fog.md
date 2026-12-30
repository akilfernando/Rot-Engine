# Light shafts in fog

Package P5B-291. What was built and why.

**Method.** `rot-render/src/light_shafts.wgsl` steps along each pixel's ray to
the opaque surface at a half or a quarter of the view's size, blurs the result
over a 5 by 5 square and adds it to the resolved HDR picture. It runs after
the view under water and before TAA. A grid of fog cells would also light
glass and particles by their own depth, but it needs a storage texture, a
second copy of the fog in the surface shader and memory while off, and that
shader is at its limit of textures and storage buffers.

**The sum.** Fog fades the picture by a share F and adds its own colour, in the
surface shader, as before. The shafts add `Strength × ∫ light × phase ×
visibility dF`, so no metre of fog fades twice, and an open sun adds exactly
`F × light × phase`. The sun's steps each hold an equal part of F. A lamp's
steps crowd where the ray passes nearest it. Phase is Henyey-Greenstein, 1 at
Scattering 0. Probes hold the picture to 4000 steps on the CPU.

**One copy of the shadow code.** The shader is put together from parts of
`surface.wgsl`, `sun_shadow.wgsl`, `light_cookies.wgsl` and `underwater.wgsl`,
which did not change. Off, there is no pass, picture, shader or buffer.

**No bands.** Steps start at a 4 by 4 pattern of offsets, and the blur averages
that pattern exactly, so a still picture without TAA is even. With TAA the
pattern moves each frame.

**Under water the water wins.** A view wholly in water makes no shafts. At the
waterline they are cut to the part above.

**Glass, particles, sprites, water and world UI** write no depth, so the light
of the whole ray is added over them. A light without a shadow glows through
walls.

**Cost** at 1920 × 1080, Intel Iris Xe, debug build, load about 9, median of 12
rounds, at Low, Medium and High: the sun 1.2, 4.4 and 7.9 ms; 8 lights 1.5, 5.7
and 9.8 ms; both 2.1, 8.8 and 15.2 ms. With 4 samples Low takes 1 ms more, and
keeping the scene's depth about 1.5 ms. Two pictures take 8.3 MB (Low 2.1).
