# Height maps and clear coats

Package P5B-292. What was built and why.

## Where the room came from

The surface shader's fragment stage reads 16 sampled textures and 8 storage
buffers, and its vertex stage as many as before. Both counts are the same
after this package, and no limit was raised.

- The height map is at material binding 9, terrain layer 3's. The coat's two
  maps are at 7 and 8, which hold a shader's `texture_a` and `texture_b` or
  terrain layers 1 and 2.
- Height, Coat and Coat Roughness are in the fifth material parameter
  vector, which held only the terrain layers' tiling.
- So a material with Terrain Layers has neither feature, and one with shader
  textures has no coat maps. The scene form refuses both with one sentence,
  and the Inspector shows the same sentence in place of the rows. A height
  map or a plain Coat works beside shader textures.

All three maps use the Linear Data role. A role of their own, stored in one
channel, would take a quarter of the memory but would add a choice to
every import list.

## Materials without either

A material that uses a feature gets its own form of the surface shader, made
from the shared text and compiled by the worker that compiles material
shaders. The flags are part of a source's closing comment, which is the
pipeline's key. Every other material keeps the shared text, key, pipelines
and batches, and its file has no new field.

Values a script changes on one renderer do not recompile, except where Coat
goes from 0 to above 0 or back.

## The height map

White is the mesh's surface and black is Height metres under it. The slide
along the view is worked out in world space and carried to the texture by
the pixel's own derivatives, so mirrored UVs, uneven scale, skinned meshes and
meshes without tangents need nothing more.

- One step for each texel of the drawn mip the slide crosses, 2 to 48. A
  slant crosses more texels, distance picks a coarser mip and so fewer. When
  more than 48 would be crossed, a coarser mip of the height map is read.
  The last two steps are joined by a straight line.
- Under half a pixel of slide there is no shift.
- The view is taken to face the surface by at least 0.2 (78 degrees off).
  Past that the surface flattens instead of smearing.
- Every map is read with the gradients of the UV before the shift, so mips
  have no seams where the shift jumps.
- The outline, depth, shadows, collisions and picking stay those of the
  mesh. A Mask material's holes shift and their shadow does not.

## The coat

The coat is the engine's own nonmetallic response with no colour: GGX and
Schlick's curve from 0.04, on the mesh's normal, with its own roughness of at
least 0.08. The model is `KHR_materials_clearcoat`'s, with one change: the
layer under it loses `1 - c F(N·V)` on the way out and `1 - c F(N·L)` on the
way in, where the extension takes the first only. That keeps a full coat at
or under the light that came in for every angle tested.

Even light from the sky and Light Probes loses the average of Schlick's curve
on the way in, 0.0857. The coat reflects the sky and Reflection Probes at its
own roughness. An Area Light is not one direction, so the way in uses the
direction to its middle, raised by half its size.

Left out: a normal map, colour or thickness of its own, refraction, and the
change of the base's reflectance under a coat.

Energy is measured on the CPU, with the formula the GPU probes check, by adding
up the response to a light from every side of a white surface
(`coat_gives_back_no_more_light_than_came_in`). In the cases tested the most a
full coat gives back is 0.93 of what came in. The same surface without a coat
gave back up to 1.35 at 80 degrees, as its diffuse part kept what its
reflection takes. Since P5B-316 the diffuse part loses a share that grows with
the slant (`rot_diffuse_share`), fitted so that white gives back about what
came in (`a_white_surface_gives_back_about_what_came_in`); seen straight on
nothing changes. A half coat gives back no more than the uncoated surface or
what came in, whichever is larger.

## Cost

Scene pass GPU time, 1920 by 1080, a floor filling the image under a sun and a
sky (`surface_layers_cost_timing`), Intel Iris Xe (RPL-P), Vulkan, a debug test
build, with other work on the machine (load average 6.5). Each figure is the middle of six runs' medians, twelve frames a
run; the runs spread widely, so read the differences as rough:

| Milliseconds | Neither | Height | Coat | Both | All runs |
| --- | --- | --- | --- | --- | --- |
| Seen from above | 3.11 | 3.98 | 3.68 | 4.57 | 2.39 to 5.91 |
| 70 degrees off | 2.72 | 4.82 | 3.20 | 6.11 | 2.26 to 7.99 |
| From above, 8 point lights | 7.28 | not timed | 8.02 | not timed | 6.61 to 8.82 |

A coat with both maps, 70 degrees off, took 3.82 ms (2.50 to 6.19).

The cases run in turn, in the opposite order every other run. Three earlier
sets always ran them in one order and showed a coat under eight lights as
cheaper than none, so they are not used.

A material with neither keeps its shader text and its pipeline key
(`a_material_with_neither_keeps_its_source_and_its_key`), so its cost was not
compared with the build before.
