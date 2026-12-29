# 2D lights and sprite atlases

Package P5B-287. What was built and why.

## Lights

Point Light 2Ds are drawn into a texture the size of the view before the
scene, one layer for each set of lights an order can see. A Lit sprite reads
one texel of it in a pipeline of its own. The 3D surface shader is full (16
of 16 textures) and stays as it was. Global lights are a color in the
instance, so sprites with different lights still draw together.

- A view adds up at most 64 Point lights in 8 sets. The lights that cover
  most of the view stay. Past 1280 by 720 the texture is half size.
- 3D lights leave sprites alone and Light 2Ds leave everything else alone:
  one scene can use both without either needing a mask.
- Lights ignore what is in front. The Sorting Orders a light reaches are how
  a creator keeps it off the background.
- Shadows were left out: they need the edges of tiles and colliders each
  tick and a stencil or distance pass for each light.

## Atlases

Pages replace textures where draws are built, not in the scene. Scenes,
clips, prefabs and scripts keep the IDs they have, and removing the `.atlas`
file puts everything back.

- Packing sorts by height, width and ID, places on shelves with whole
  numbers and names the page by a digest of its bytes. A test pins the names.
- Cells start on a multiple of the padding, and of four times it on a page
  with compression blocks, so no texel or block holds two pictures at any
  level a page draws. The sampler stops at the last such level, so a far
  smaller sprite can shimmer.
- A page stands for a picture only while the texture under its ID is the one
  that was packed. A changed picture, or a language's, shows at once.
- A sprite always clamps at its edges, so a texture set to Repeat can be
  packed. A material can repeat one, so what a material uses is left out.
- A build drops a packed picture only when nothing but sprites and Tilemaps
  names it and no script can add a component that would.

Cost at 1920 by 1080, one sample, on an Intel Iris Xe (RPL-P), debug build,
load average 8 to 12, 2,000 sprites (`light_2d_cost_timing`,
`atlas_cost_timing`), frame start to an idle GPU:

| Sprites | Draws | Passes | Frame |
| --- | --- | --- | --- |
| Unlit | 1 | 3.5 ms | 15.5 ms |
| Lit, no light | 1 | 3.8 ms | 16.3 ms |
| Lit, 1 light | 2 | 3.9 ms | 16.5 ms |
| Lit, 16 lights | 2 | 4.4 ms | 17.0 ms |
| Lit, 64 lights | 2 | 5.5 ms | 18.6 ms |
| 40 pictures apart | 2,000 | 2.5 ms | 73.9 ms |
| 40 pictures packed | 1 | 0.7 ms | 15.0 ms |
