# Large worlds in parts

Package P5B-297. What was built and why.

**Placed in one tick, and that tick made cheap.** Spreading a part over ticks
was measured first. Each slice pays again for everything as large as the
world: the scene check, the physics world, the lookup and the draw plan. A
tenth of a part cost two thirds of a whole one, ten times.
`bench_place_a_part` (`world_part_cost_tests.rs`), the tick that places the
part, unoptimised, load average 6 to 9 on 20 threads:

| Live, arriving, other parts in the game | Before | After |
|---|---|---|
| 5,000 objects, 1,000 arriving | 274 ms | 230 ms |
| 5,000 objects, 100 arriving (one of ten slices) | 159 ms | 149 ms |
| 1,000 objects, 1,000 arriving | 120 ms | 106 ms |
| the same with 20 other parts baked in | 292 ms | 108 ms |
| the same with a terrain in both, none other | 2,949 ms | 1,664 ms |

Optimised, on a quiet machine on 2026-12-31, the rows without a terrain take
45, 32, 15 and 14 ms, and the last 131 ms.

`bench_large_world_walk` walks the sample in real time, optimised:

| Walk | Median tick | 99% | Longest as a part comes | Most objects |
| --- | --- | --- | --- | --- |
| All parts in one scene | 1.1 ms | 2.1 ms | | 474 |
| Streamed | 0.8 ms | 1.7 ms | 6.4 ms | 168 |
| Streamed, a path asked for each tick | 1.1 ms | 1.9 ms | 7.0 ms | 168 |

A baked part is now checked once, not at each spawn of the game, and a
collision shape is cooked once for a mesh, a scale and a kind.

**The tick is chosen beforehand.** A part found near on tick T is made ready
on another thread and placed on tick T + 60. That tick waits for the thread,
or does the work itself, so no result depends on a clock. A second is what a
walker needs to cross a few metres of Load Distance, and what the work has.

**A part that left starts again as its file.** Only the objects of the last
`host.save.objects` or `host.save.restore` come back as saved: a game says
what it keeps, as it does for its levels. An object belongs to the part it
came with, wherever a script moves it; `host.keep` takes it out for good.

**A part's assets come with it, in a build.** Meshes, textures, sounds and
clips that only World Parts use are read on the part's thread. A tick reads
meshes and clips, so the runtime takes them in before the placing tick; how
long every sound is, a tick knows from the start. What an object that stayed
names is kept. `PartAssets` is where P5B-307 can add assets by address.
