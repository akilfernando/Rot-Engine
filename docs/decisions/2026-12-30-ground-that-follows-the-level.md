# Walkable ground that follows the level

Package P5B-302. What was built and why. The choices are the helper's.

## Before

`bench_ground_updates`, unoptimised test build, load average 11 to 15.

| Level | Agent sizes | The tick that bakes |
| --- | --- | --- |
| 100 by 100 cells, 9 crates | 1 | 32 ms |
| 100 by 100 cells, 9 crates | 4 | 118 to 316 ms |
| 512 by 512 cells, 400 crates | 1 | 1,313 to 3,287 ms |
| 512 by 512 cells, 400 crates | 4 | 7,184 to 8,450 ms |

With 20 agents walking and a script asking for ground each tick, the longest
tick after an event:

| Event | 250 by 250 cells | 512 by 512 cells |
| --- | --- | --- |
| Nothing | 1.1 ms | 1.8 ms |
| One wall moved by a script | 2.9 ms, and the ground stays wrong | 4.9 ms, the same |
| 100 spawns with colliders | 293 ms | 1,301 ms |
| 100 spawns without colliders | 663 ms | 1,290 ms |
