# Area lights and cookies

Package P5B-280. What was built and why.

## Method

A matte surface takes the exact light of the shape. Lambert's edge formula
gives the share of the hemisphere's cosine a polygon covers, clipped where
the shape passes under the surface. A disc is a sixteen-sided polygon with
the disc's area.

The highlight uses linearly transformed cosines: Heitz, Dupuy, Hill and
Neubelt, "Real-Time Polygonal-Light Shading with Linearly Transformed
Cosines", ACM Transactions on Graphics 35(4), 2016, with the advice in Hill
and Heitz's SIGGRAPH 2016 course notes on evaluating the edges and storing
the matrix. For each roughness and view angle a matrix turns the surface's
highlight into a plain cosine, and the same edge formula then gives the
light. The highlight stretches as the shape does, which a single
representative point cannot do for a long rectangle at a low angle.

The authors publish code and tables under a BSD licence that asks for the
paper to be cited. None of it is copied: `scripts/make_area_light_table.py`
fits our own GGX response and writes
`crates/rot-render/assets/area-light-table.bin` (64 KiB). Run it again if
`direct_response` in `surface.wgsl` changes.

One step is our own. A transformed cosine has no long tail, as GGX has, so a
half-rough floor under a far light was up to 31% off. The shader multiplies
the result by the surface's real response toward the middle of the visible
shape over the fitted one there, and fades to the table's total as the shape
fills the highlight. A small or far light is then exact.

## Error

`area_lights_match_many_points_gpu_probe` compares the picture with 14,400
small points of the shape summed in 64-bit, over floor pixels within 30 m,
on Intel Iris Xe. Mean is the summed difference over the summed light;
largest is over the brightest pixel.

| Floor | Far, mean | Tilted, mean | Nearly touching, mean | Largest |
| --- | --- | --- | --- | --- |
| Matte | 0.04% | 0.04% | 0.03% | 0.1% |
| Roughness 1 | 0.04% | 0.09% | 0.4% | 1.3% |
| Roughness 0.5 | 0.07% | 1.8% | 4.6% | 7.0% |
| Roughness 0.15 | 0.2% | 0.9% | 1.5% | 3.9% |
| Metal, roughness 0.6 | 0.2% | 4.4% | 9.8% | 14.8% |
| Metal, roughness 0.3 | 0.9% | 4.0% | 5.9% | 6.0% |

A 12 m by 2 cm strip is 5.3% off on a floor of roughness 0.3.

## Units, range and shape

Intensity is what a Point Light's is straight ahead at a distance, so a
shape's size does not change its Intensity's meaning. The surface gives
colour times intensity over its area in every direction. A Point Light
divides by one more than the squared distance; an Area Light does not, as
its own size already bounds it, so a small one nearer than a metre or so is
brighter than a point. Range is measured from the nearest point of the
shape, and culling uses a sphere around the shape's reach.

An object's scale does not change the size, as it does not change a Spot's
cone, so a negative or uneven scale cannot turn a shape inside out. A size
is at least 1 cm. A point in the shape's own plane gets no light.

## Shadow

A one-sided light keeps one shadow tile from the middle of the shape, 150
degrees wide, the same cost as a Spot Light; a two-sided one keeps six, as a
Point Light does. Softness widens the edge as it does for them. The shadow
is a point's: it does not widen with distance. Outside the 150 degrees
nothing is shaded; at that angle the light is a quarter of the light ahead
or less. Real-time shadows by shape are left out.

A texel of a tile that wide is 6 cm across at 4 metres, and the bias a Spot
Light starts with left stripes on every wall beside the light. So a surface
steps off itself by the two texels the filter reads, scaled by how far it
turns from the map, before the light's own bias. The price is that a shadow
starts up to that far from what casts it. A two-sided light has the six maps
of a Point Light and since P5B-316 reads them as one does, without the step:
each texel is compared with the depth the surface's own plane has there.
`an_area_light_leaves_open_ground_clean_gpu_probe` draws a floor with the
shadow on and off and wants the same picture.

## Bake

A bake takes the same edge formula and sends four shadow rays, spread over
the shape and turned at each point, so a half-covered window gives half its
light. `an_area_light_in_a_bake_matches_many_small_points` holds it within
1% of a sum of 160,000 points, and
`small_thin_and_baked_area_lights_agree_with_the_picture_gpu_probe` within
1% of the picture.

## Cookies

A Spot fits its picture to its outer half-angle, or to 80 degrees if that
is wider, and the sun repeats it by the metre, for Unity and Unreal do the
same and a creator can count on it. Both are read in the surface shader
where the light falls, with the pixel's own footprint, so a far pattern
blurs and does not shimmer.

The pictures are drawn once onto pages of 512 by 512 with their mips, in the
array the shape tables are on. There are at most 16 pages, made as they are
needed (1, 2, 4, 8 or 16) and shared by every view; a new picture takes the
page unused the longest. 512 is enough for a cone's edge at a few metres;
16 pages take 45 MB. A light past the sixteenth different picture, or whose
picture is missing, shines without one, which is easier to see and to fix
than a dark light. Each light has a row beside the shapes' rows, and one
sampler was added, the seventh of 16.

A bake reads a copy at most 64 texels wide, as only the bounce is baked.
`a_cookie_falls_where_its_light_points_gpu_probe` holds the picture to that
same reading within 2% for a straight and a tipped, rolled Spot and sun.

Left out: a picture on a Point or Area Light, a render texture as one, and
beams in fog.

## Cost

Scene pass GPU time at 1920 by 1080, one sample, over a floor that fills the
image, on an Intel Iris Xe (RPL-P) with a debug build and a load average of
6 to 11 (`light_shape_cost_timing`, the median of five runs):

| Lights besides the sun | Point or Spot | Rectangle | Disc |
| --- | --- | --- | --- |
| None | 1.0 ms | | |
| 8 that all reach the floor | 5.4 ms | 16.6 ms | 36.6 ms |
| 64 with a Range of 3 m | 5.2 ms | 29.2 ms | not measured |
| 64 that all reach the floor | 19.8 ms | 138 ms | not measured |

Sixteen Spots take 10.5 ms plain and 20.1 ms with a cookie, whether they
share one picture or have sixteen. A disc is drawn as sixteen sides, which is
why it costs twice a rectangle. Range is what keeps many of them cheap.

## Bindings

The scene pass already used all 16 textures and 8 storage buffers a stage
may have, so nothing was added to either. A light's shape or cookie is one more
row in the local light buffer after the lights. The tables are on a page of the
array that the sky's own table is bound as; that binding became an array
with one layer. A scene with an Area Light or a
cookie, on or off, draws with a variant
of the surface shader. Every other scene keeps its shader text but for that
one binding, its light packing and its files.

Legacy SDR has no room for a shape in its fixed packet: it draws a one-sided
light as a 180-degree spot and a two-sided one as a point.
