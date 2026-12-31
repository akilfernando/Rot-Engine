# Particles on the graphics card

Package P5B-306. The choices are the helper's.
## Who knows what
- The game counts births and ends by its own clock and never learns where a
  particle is. A particle is held until the longest lifetime it could have
  has passed, so the numbers held are one range and nothing is read back.
- Each fixed tick is written down once: settings, pose, gravity, noise, wind
  and the numbers born. A renderer runs the steps it has not run yet, so
  frames, views and pauses do not matter. One with no particles, or some
  from another history, runs the log from its oldest step. That covers a
  lost device, a rollback, a restart and a scene change with one path.
- The log is kept while a particle born in it may live, at most 4,096 steps.
- A window being resized may drop its encoded commands. wgpu drops a
  callback with them, so the renderer goes back to the state before that
  frame, with no replay. Whether a view painted would not tell: one out of
  sight is submitted too.

## The rule
`particles/gpu_rule.rs` in rot-scene is the rule on the CPU, and
`particles_gpu.wgsl` follows it line by line. Random values are whole-number
arithmetic on the seed and number, ages whole 65,536ths of a second, sines a
polynomial (WGSL lets a card's own be off by 2^-11). Rounding may still move
a position, so no script can read one. The graphics tests allow 0.0005 of
1 + distance, and 0.05 for 2 in 100. They passed on
Intel Iris Xe on 2026-12-31, 0.0003 off at most.

## Drawing

One compute pass writes 48 bytes of state and the 32-byte billboard (8 more
for looks) that the existing particle pipelines read, so fog, HDR and sheets
need no second shader. Catching up shares one allowance a frame.

## Limits relied on

wgpu's defaults, as the app raises none: compute shaders, 5 of 8 storage
buffers a stage, 128 MiB a binding (1,048,576 particles take 48 MiB) and
65,535 workgroups (16,384 used). Light clusters need compute already. A
smaller binding keeps the youngest particles that fit. With no memory left
the system is not drawn and the log says so.

## Cost

Optimised, Intel Iris Xe, 1920 by 1080 without MSAA, load average 3 to 9,
2026-12-31. "Moving" is the compute pass, "scene" the drawing.

| Particles | Way | Tick | Prepare | Moving | Scene | Whole frame |
| --- | --- | --- | --- | --- | --- | --- |
| 100,000 | on the GPU | 0.001 ms | 0.10 ms | 0.19 ms | 0.66 ms | 1.8 ms |
| 100,000 | on the CPU | 2.0 ms | 0.93 ms | | 0.67 ms | 2.8 ms |
| 1,000,000 | on the GPU | 0.001 ms | 0.22 ms | 3.6 ms | 6.0 ms | 11.1 ms |
| 1,000,000 | on the CPU | 21.7 ms | 14.0 ms | | 7.6 ms | 24.6 ms |

The whole frame leaves out the tick. Catching up after a rollback took 0.31 s
for one system and 2.0 s for eight, with frames of 45 ms at most.
