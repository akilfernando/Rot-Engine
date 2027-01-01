# Walkable ground that follows the level

Package P5B-302. What was built and why. The choices are the helper's.

- **The colliders are compared, not the event.** Physics counts a version when
  a fixed collider may have changed, and the next tick compares the solids. A
  spawn without one leaves the very same grids. Idle levels compare one number.
- **One survey for all sizes.** Each collider is read by itself, so a cell no
  change reaches keeps what it had and an update equals a whole bake bit for
  bit. Each size makes its grid from it. New bounds on X or Z are a new bake.
- **The tick follows from the level.** One worker makes the ground. It is used
  2 to 30 ticks after the change was found, from a count of cells and
  colliders, never a clock. A late worker is waited for: a longer tick, not
  another game. Paused ticks do not count, later changes join the next update.
- **Paths use the old ground meanwhile,** so a wall far away stops nobody.
- **Only agents the change concerns plan again,** 16 a tick. One with no floor
  within 2 units stops; it does not fall, as agents have no gravity.
- **An agent keeps its height when its place changes,** in every state. Inside
  a new block it walks out by the nearest ground it could step to, never up.
- **`up_to_date` is about colliders,** and false while one keeps moving. It is
  for changes that end; `on_nav_changed` and obstacles are for the others.
- **Saves hold no ground.** It follows the objects a restore puts back.
- **Areas, obstacles and links** are put in place as each tick ends, so all of
  the next one uses them: only colliders have something to bake.

## Before

Unoptimised test build, load average 11 to 15.

| `bench_ground_updates` | 1 agent size | 4 agent sizes |
| --- | --- | --- |
| Bake 100 by 100 cells | 32 ms | 118 to 316 ms |
| Bake 512 by 512 cells | 1,313 to 3,287 ms | 7,184 to 8,450 ms |

| Longest tick, 20 agents walking | 250 by 250 | 512 by 512 |
| --- | --- | --- |
| One moved wall, ground stays wrong | 2.9 ms | 4.9 ms |
| 100 spawns with colliders | 293 ms | 1,301 ms |
| 100 spawns without colliders | 663 ms | 1,290 ms |

## After

2026-12-31, load average 3 to 5, ticks paced at 60 a second. The machine was
quieter than for the figures before, so only large differences count.

| `bench_ground_updates` | Unoptimised | Optimised |
| --- | --- | --- |
| Bake 512 by 512 cells, 1 agent size | 400 ms | 49 ms |
| The same, 4 agent sizes | 1,088 ms | 111 ms |

| Longest tick, 20 agents walking | 250 by 250 | 512 by 512 | 512 by 512, optimised |
| --- | --- | --- | --- |
| Nothing changes | 3.0 ms | 5.1 ms | 0.8 ms |
| One moved wall, ground follows | 22 ms | 135 ms | 2.0 ms |
| 100 spawns with colliders | 32 ms | 182 ms | 16 ms |
| 100 spawns without colliders | 14 ms | 22 ms | 6.6 ms |

The long tick comes three ticks after the change: it waits for a worker that
is not done. In an optimised build a moved wall is ready in time.
