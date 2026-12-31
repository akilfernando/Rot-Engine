# Screen-space reflections

P5B-303: what was built and why. A mirror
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
by keeping two sets. It wins on memory at any sample count, and on time:
`bench_reflection_input`, plain layers at 1920 × 1080 on Intel Iris Xe,
2026-12-31, load average 10:

| | Scene pass alone | More targets | A pass of its own |
| --- | --- | --- | --- |
| 1 sample | 1.75 ms | +2.53 ms | +1.37 ms |
| 4 samples | 2.10 ms | +6.39 ms | +3.68 ms |

Only `screen_reflections/surfaces.rs` makes the picture that the rest reads.

**What the effect costs,** `screen_reflections_cost_timing`, the tests' floor
with two boxes, the same machine:

| Mirror Quality | 1 sample | 4 samples |
| --- | --- | --- |
| Low | 2.96 ms | 5.45 ms |
| Medium | 3.56 ms | 6.31 ms |
| High | 9.09 ms | 13.78 ms |

**What it does with it.** Between the opaque and the blended draws it follows
one ray for each pixel or each four, blurs by roughness and distance, and adds
`weight × seen − baked × sureness` to the scene's colour. No picture is kept
for the next frame, so a cut, a new size or a frame never shown leaves nothing.
A ray that a normal map leans under its mesh's own face is not sent. With
samples, a surface that misses a pixel's middle keeps its baked reflection there.
