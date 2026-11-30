# Lua vs Luau for Rot Engine

Choose **Lua 5.4.9** as Rot's general-purpose runtime. The comparison gives
zero weight to migration effort and bases the choice on measured engine
work, memory and runtime guarantees. Lua had the stronger mixed-workload
and host-call results, used less process memory and preserved deterministic
work limits. Luau led the arithmetic, script-array and allocation tests.
The workload suite uses synthetic
engine scenes, including a mixed trading outpost with per-object updates,
properties, module imports, event listeners, coroutines and host queries.

## Matched release measurements

Results below are medians of the per-process frame percentiles, in
milliseconds. The three binaries use the same Rot source at `2771738b`,
the same strict transform contract and tuned VM settings. They all enforce
the same monotonic deadline. A separate run measures Lua with its
deterministic instruction quota. Each trial checks an independent pose
digest, committed revisions and callback counts. The logic-only fixture's
accumulator is private. That fixture checks dispatch, commits and poses.

| Workload | Metric | Lua 5.4.9 | Lua 5.5.1 | Luau 0.748 native |
|---|---|---:|---:|---:|
| 10,000 logic updates | p50 | 1.221 | 1.230 | 1.479 |
| 10,000 transform writes | p50 | 1.450 | 1.481 | 1.511 |
| Mixed, 1,000 objects | p95 | 0.625 | 0.655 | 0.734 |
| Mixed, 10,000 objects | p95 | 6.746 | 7.204 | 7.877 |
| 10,000 script arrays | p95 | 2.375 | 2.709 | 2.008 |
| 10,000 packed pose writes | p95 | 1.423 | 1.481 | 1.552 |
| 10,000 objects, two separately dispatched callbacks each | p95 | 22.316 | 22.860 | 35.130 |
| 10,000 host-call-heavy scripts | p95 | 4.689 | 4.822 | 5.542 |
| 10,000 allocating scripts | p95 | 8.118 | 7.355 | 4.094 |
| 10,000 arithmetic-heavy scripts | p95 | 8.575 | 8.510 | 7.113 |

The main suite ran 12 fresh processes per candidate in balanced order. The
mixed rows above each repeated the workload in nine fresh processes per
candidate to get isolated memory readings. Lua 5.4's 1,000-object p95 led
Luau in all 12 whole-suite pairs and all nine isolated pairs. The whole-suite
10,000-object p95 was 8.939 ms for Lua 5.4, 8.481 ms for Lua 5.5 and 9.083 ms
for Luau. The separate 10,000-object runs favored Lua 5.4 in seven of nine
pairs against Luau and showed a larger median gap. Same-binary A/A p95
differences had a median of 0.093 ms and a maximum of 1.449 ms at this size.
Treat the 10,000-object timing gap as sensitive to run conditions.

| Peak process RSS in isolated mixed scene | Lua 5.4.9 | Lua 5.5.1 | Luau 0.748 native |
|---|---:|---:|---:|
| 1,000 objects | 13.3 MiB | 14.3 MiB | 20.0 MiB |
| 10,000 objects | 68.9 MiB | 69.8 MiB | 80.7 MiB |

The interpreted Luau fallback reached 8.482 ms p95 with 10,000 mixed
objects, compared with 7.854 ms for native Luau and 6.787 ms for Lua 5.4 in
the same eight-round repeat. Script and callback outputs matched.

The 10,000-object mixed reset medians were 121.9, 136.6 and 141.4 ms
respectively. Its sampled VM heap peaks were 25.1, 23.0 and 31.9 MiB.
The process RSS includes runtime code and native allocations outside the
script-heap counter.

The 2 ms median budget applies to the two 10,000-update shipping fixtures.
All three candidates passed. Lua 5.4 also passed on its production quota,
with 1.209 ms logic and 1.419 ms transform medians. In the same repeat its
deadline-control medians were 1.203 and 1.418 ms. The independently dispatched stress case
exercises a different path than that shipping budget. It attaches two
scripts per object and disables the packed single-script path.

## Optimization and controls

- Both PUC Lua releases tried default, incremental and generational GC.
  Luau tried interpreted and native O1/O2, native inlining, and three GC
  presets. The close allocation and memory results informed the finalist
  settings described in the reproduction guide.
- Both runtimes gained a proven direct read for regular numeric transform
  tables. Alternative layouts and malformed tables use the strict reader.
  In training this moved Lua 5.4 from 2.97/3.27 ms to 1.22/1.47 ms on logic
  and transform medians. An ordered public-API reader passed the same
  contract. The canonical check was quicker.
- Luau's optimized interrupt path preserves every eligible polling point
  and enters the protected callback when it sees a stop. Training against
  the reference interrupt reduced the guarded logic and transform medians
  by 0.18 and 0.19 ms. The cancel-only diagnostic showed around 0.5 ms of
  clock-check cost in those dense runs. The ranking uses deadline-controlled
  timings.
- The untimed mixed-scene probe observed 160 sampled host-call frames. All
  160 were running natively in the native build. All 160 were interpreted
  in the interpreter build. Both produced the same independent digest.
  The timed builds omit the probe wrappers.

In a 1,500-measured-frame allocation soak, native Luau sustained 4.092 ms
p95 and 74.2 MiB peak RSS. Lua 5.4 reached 8.122 ms p95 and 55.5 MiB.
Lua 5.5 reached 7.244 ms p95 and 55.4 MiB. The sampled script heaps peaked
at 30.4, 13.8 and 14.2 MiB respectively in that order. A second sweep of
all three GC modes per runtime on the allocating fixture confirmed the
selected presets. Lua 5.4's default and incremental mode were effectively
tied at 8.100 and 8.138 ms p95. Lua 5.5's generational mode led its other
modes on p95 at 7.461 ms. Luau's tight preset led its other modes on p95
at 4.035 ms and used substantially less memory than its relaxed preset.

## Behavior and portability

Linux exported a scratch project through the editor and ran each relocated
release player twice from a separate current directory. Both runtimes
loaded the required project module and produced the exact expected object
position on both launches. Focused native Luau tests also verified
breakpoints, steps, locals and source navigation. Debugger-armed Luau
runs use an interpreter compiler mode that keeps locals inspectable.

Lua 5.4 and 5.5 passed their complete active behavior suites. The final
Luau native suite had five unit failures. Two are observable metadata and
formatting differences. The remaining failures concern binary64 rounding
before typed state validation, RNG semantics and a 512 KiB bootstrap cap.
Luau's builtin also ignores the documented second random seed. Rot could
own the RNG implementation. Lua's distinct integer representation preserves
large integer inputs long enough for Rot to validate them.

The Luau candidate supports automatic timed cancellation and transactional
rollback. Its tested default is 250 ms for fixed steps and 2 s outside
steps. The deadline polls at safepoints and remains parked during debugger
pauses. Lua additionally supports Rot's deterministic instruction quota
per binding and per tick. That is a runtime capability for new games.

The private fast transform reader and Luau's exact bytecode-step helper
are verified on x86-64 GNU/Linux. Other platforms use the public pose
fallback. The native hosted Windows jobs passed the portable result oracles and both
relocated project replays. The table reports Linux performance.
[Windows qualification run](https://github.com/akilfernando/Ruster/actions/runs/46418495249).

The repeated authoring exercise verified typed host diagnostics and
cross-file navigation using LuaLS with annotations and luau-lsp with an
explicit asset alias and typed host module. Both worked with engine-aware
configuration. The tested LuaLS configuration resolved the current
runtime module spelling.

The raw timed data, verification reports, flags and binary hashes are in
`target/tmp/lua-vs-luau/Qualification` in the original Rot checkout.
The main release data is in `Optimized Matched` and the isolated memory
and latency samples are in `Optimized Isolated Mixed 1000` and
`Optimized Isolated Mixed 10000`.

See [the qualification contract](QUALIFICATION.md) and
[build commands and runtime settings](QUALIFICATION-REPRODUCE.md).
