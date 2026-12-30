# Large worlds in parts

Package P5B-297. What was built and why.

**Placed in one tick, and that tick made cheap.** Spreading a part over ticks
was measured first. Each slice pays again for everything that is as large as
the world: the scene is checked, the physics world, lookup and draw plan are
built anew. So a tenth of a part cost two thirds of a whole one, ten times.

`bench_place_a_part` in `world_part_cost_tests.rs`, the tick that places the
part, unoptimised build, load average 6 to 9 on 20 threads:

| Live, arriving, other parts in the game | Before | After |
|---|---|---|
| 5,000 objects, 1,000 arriving | 274 ms | 230 ms |
| 5,000 objects, 100 arriving (one of ten slices) | 159 ms | 149 ms |
| 1,000 objects, 1,000 arriving | 120 ms | 106 ms |
| the same with 20 other parts baked in | 292 ms | 108 ms |
| the same with a terrain in both, none other | 2,949 ms | 1,664 ms |

An optimised build took 50 ms for the first row in P5B-108, a fifth of the
unoptimised time. What changed in every row:

- A baked part is checked once, not each time an object comes or goes. Before,
  the cost of a spawn grew with every part and prefab of the whole game.
- A collision shape is cooked once for a mesh, a scale and a kind, and taken
  over by the next population. Before, one spawned object cooked every terrain
  in the scene again.

`host.load_additive`, `host.spawn` and package contents are otherwise as they
were.
