# Screen-space reflections

P5B-303: what was built and why. The times are not measured yet. A mirror
needs each pixel's normal, its roughness, how much of a reflection the surface
shows (`k_s × occlusion × fog`) and the baked reflection already added there,
so that it can be taken away. The surface shader knows all four; the finished
picture holds none of them.

**Two ways to get them,** at 1920 × 1080 (2.07 million pixels):

| | More targets in the scene pass | A pass of its own |
| --- | --- | --- |
| Formats | two `Rgba16Float` and one `Rgba8Unorm`, 20 bytes; with the scene colour exactly wgpu's 32-byte limit for one sample | one `Rgba32Uint`, 16 bytes, packed |
| Memory, 1 sample | 41.5 MB | 33.2 MB |
| Memory, 4 samples | 166 MB, and 41.5 MB more if resolved | 33.2 MB |
| Edges with samples | a resolve mixes two surfaces' normals; the shader must read single samples | one surface for each pixel and a mask of its samples |
| Pipelines | every pipeline of the pass a second time: meshes, materials, fades, sky, grid, particles, world UI, lines | meshes and materials only, made when first drawn |
| Glass in front | its draws must leave the new targets alone | opaque draws only, so it cannot disturb them |
| Work | wider writes for every pixel, no second draw | opaque meshes that can mirror are drawn again |

Split screen, the four Scene views and captures each pay either way once for
each view, and both end with that frame.

**Chosen: a pass of its own.** With the effect off the scene pass, its
pipelines and its shaders are untouched, which the first way can only promise
by keeping two sets. It is expected to win on memory at any sample count and on
time with 4 samples.

**What would change that.** `reflection_input_bench` times both on plain
layers. If the pass of its own takes over 2 ms more than the wider scene pass
at 1080p with 1 sample on Intel Iris Xe, the first way is better there. Only
`screen_reflections/surfaces.rs` makes the picture that the rest reads.

**What it does with it.** Between the opaque and the blended draws it follows
one ray for each pixel or each four, blurs by roughness and distance, and adds
`weight × seen − baked × sureness` to the scene's colour. No picture is kept
for the next frame, so a cut, a new size or a frame never shown leaves nothing.
A ray that a normal map leans under its mesh's own face is not sent. With
samples, a surface that misses a pixel's middle keeps its baked reflection there.
