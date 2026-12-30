# Particles on the graphics card

Package P5B-306. What was built and why. The choices are the helper's.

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
  A server keeps the same counts and log and draws nothing.

## The rule

`particles/gpu_rule.rs` in rot-scene is the rule on the CPU;
`particles_gpu.wgsl` follows it line by line, and tests compare the two.
Random values are whole-number arithmetic on the seed and number, ages whole
65,536ths of a second, sines a polynomial (WGSL lets a card's own be off by
2^-11). Positions may still differ by rounding, 0.002 of 1 + distance at
most in the tests, so nothing a script can read comes from them.

## Drawing

One compute pass writes 48 bytes of state and the 32-byte billboard (8 more
for looks) the existing particle pipelines read as vertex streams, so fog, HDR
and sheets need no second shader. Draws are direct, as the count is known.

## Limits relied on

wgpu's defaults, as the app raises none: compute shaders, 5 of 8 storage
buffers a stage, 128 MiB a binding (1,048,576 particles take 48 MiB) and
65,535 workgroups (16,384 used). Light clusters already need compute, so no
adapter runs the renderer without it. A smaller binding keeps the youngest
particles that fit. With no memory left the system is not drawn and the log
says so. A long catch-up runs 32 million particle steps a frame.
