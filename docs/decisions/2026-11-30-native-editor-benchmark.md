# Native editor benchmark

P5A-23 measured the release editor on an RTX 4060 Laptop GPU with NVIDIA
620.70.06 and 4× MSAA. A focused private KWin 6.8.3 output ran at
1920×1080 and 119.877 Hz at scale 1. Scene, Hierarchy, and Inspector were
visible and the Scene target was 1039×716. The laptop was on AC power
with the `powersave` CPU governor.

Generate the stock scene with `rot-render --write-scene PATH --objects
50000`. The fixture has 600,000 authored triangles. The mixed fixture
uses the indoor divider layout with three opaque walls, spheres,
cylinders and a low-poly imported mesh. It has 50,000 objects, 3,713,204
base triangles, and 2,407 meshes with authored LODs. The mixed route
starts from a zoomed Front view. An app-scoped secondary drag moves each
camera continuously during the cut.

After five seconds of warmup, count completed compositor pageflips
matched to fresh application buffer commits in a 30-second cut.
Missed refreshes count unused 119.877 Hz slots between matched frames.

| Fixture | Elapsed | Matched presents per run | Presented fps | Present interval p50 / p95 | Missed refreshes |
| --- | --- | --- | --- | --- | --- |
| Stock 50,000 | 30 s each | 2,713 / 2,970 / 2,886 | 90.43 / 99.00 / 96.20 | 8.34 / 16.68 ms | 883 / 626 / 710 |
| Mixed 50,000 | 30 s each | 1,810 / 1,948 / 1,869 | 60.33 / 64.93 / 62.30 | 16.68 / 25.03 ms | 1,786 / 1,646 / 1,726 |
| 5,000 · 1,008,000 triangles | 30 s | 3,594 | 119.80 | 8.34 / 8.34 ms | 3 |

Separate release observer runs measured native redraw through the later
of native paint and full editor GPU submission completion. The native
CPU column uses eframe's frame timer with swap stages removed. Scene
GPU uses the renderer's existing scene-pass timestamps.

| Fixture | Native CPU p50 / p95 | Scene GPU p50 / p95 | Whole-frame work p50 / p95 |
| --- | --- | --- | --- |
| Stock 50,000 | 6.32 / 10.25 ms | 1.64 / 2.71 ms | 10.64 / 15.07 ms |
| Mixed 50,000 | 9.27 / 14.04 ms | 3.67–3.82 / 4.16–4.38 ms | 15.58 / 20.37 ms |

The stock observer paired 2,471 of 2,512 frames with GPU completion.
Treating each unpaired frame as slower gives a p95 of 15.57 ms.
The mixed observer paired 1,775 of 1,801 frames. The same calculation
gives 20.76 ms. The stock scene met the 16.67 ms work target, and the
mixed scene exceeded it.

Camera motion in the stock scene submitted between 49,089 and 50,000
objects, or 589,068 to 600,000 color triangles. The mixed scene kept
50,000 objects inside the frustum. Its LODs removed 552,040 triangles.
Conservative occlusion omitted a further 1,904 to 2,048 objects and
submitted 1,195,084 to 1,333,324 color triangles. In an interleaved
12-second enabled, disabled, enabled comparison, matched presentation
averaged 72.00, 61.33 and 70.67 fps. The occlusion stage cost at most
0.59 ms at p95 across the two enabled runs. Scene GPU p95 was
4.16–4.38 ms with occlusion enabled and 6.00 ms with it disabled.

After motion, the viewport picked `object-10386`. Hierarchy search
selected the same ID, F2 and Enter renamed it, and Undo restored the
original name. A disposable copy of Canopy Level 1 reopened with its
assets after the large-scene runs.
