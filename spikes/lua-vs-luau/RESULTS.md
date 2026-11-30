# Rot scripting runtime comparison

## Recommendation

Keep Lua 5.4.9 as Rot’s shipping runtime. The optimized Luau native build
is a credible option for compute-heavy and allocation-heavy workloads.
Lua still has the broader operating envelope in these experiments.
Current Lua handles packed updates and individual Rust/Lua callbacks
with lower step latency, and its example process has much more memory
headroom. LuaLS also passed the tested typed authoring workflow with
Rot’s existing import format after an explicit module annotation.

The next work justified by the results is stricter pose-vector validation
at the existing Lua hot-path budget, along with generated LuaLS definitions
for the current host API and script properties. Keep the optimized Luau
prototype available for workload-specific tests. A future switch should
address per-object callback cost, memory, debugger parity, deterministic
limits and exported project compatibility before replacing the default.

The experiment compares Lua 5.4.9 with Luau 0.740 using the same vendored mlua 0.12.2 and mlua-sys 0.13.0. Luau 0.740 was the newest non-yanked source compatible with that binding constraint. Lua and Luau have separate, locked release binaries. A third Luau build enables optional native code generation. Linux x86-64 tests used Rust 1.99.1, GCC/G++ 16.2.1 and the same pinned i9-13900H performance core. Native code can fall back on a per-function basis.

Each timed case used 30 warmup frames and 300 samples. The reported p95 is the median of each run’s p95 in balanced order. Every timed result had to match an independent oracle and the other builds’ work counts. The raw records contain p50, p95, p99, peak memory, hashes and clock samples.

## Embedding control

Six balanced trials per backend used identical Rust and portable scripts. This measures gameplay logic, the host boundary and GC independently of Rot's scene internals. Work inside the sample includes staging, validation and commit when the fixture uses host calls. Values below are **p95 milliseconds per frame**.

| Workload | Objects | Lua 5.4 | Luau | Luau native |
| --- | ---: | ---: | ---: | ---: |
| VM-only logic | 10,000 | 0.608 | 0.836 | 0.289 |
| One callback per object | 10,000 | 1.493 | 1.984 | 1.847 |
| Packed Rust/Lua dispatch | 10,000 | 1.275 | 1.734 | 1.510 |
| Table churn | 10,000 | 4.217 | 2.449 | 1.649 |
| Modules and coroutines | 10,000 | 1.092 | 0.850 | 0.854 |

[Embedding measurements and all scales](<../../../Rot Engine/target/tmp/lua-vs-luau/Embedding Release Trials/summary.json>) · [Runner](compare-release.py)

## Rot’s actual simulation step

Ten balanced rounds per build ran Rot's real `Engine::step` transaction at 100, 1,000, and 10,000 objects. Individual callbacks use two active attachments per object to exercise the fallback path. The remaining cases use one attachment each. Warm measurements cover the step. Setup and reset are measured separately. The pack fixtures primarily exercise pose reads from the VM during the steady-state samples. Reset and conformance tests exercise resynchronization writes.

| Build | VM | Pose accessor | Guard |
| --- | --- | --- | --- |
| A | Lua 5.4 | Shipping specialized | Shipping instruction limits |
| B | Lua 5.4 | Generic raw table bridge | Shipping instruction limits |
| C | Lua 5.4 | Generic raw table bridge | Experiment watchdog |
| D | Luau | Generic raw table bridge | Experiment watchdog |
| E | Luau native enabled | Generic raw table bridge | Experiment watchdog |

All builds retain the shipping memory ceiling and transaction semantics. The watchdog supports cooperative cancellation. Timing leaves its cancellation flag unset. C and D compare the VMs with equivalent guard contracts and bridge source. A and B show the cost of replacing Rot’s existing specialization. Values below are **p95 milliseconds per simulation step**.

| Workload | Objects | A | B | C | D | E |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Math | 1,000 | 0.892 | 1.688 | 1.693 | 1.378 | 1.131 |
| Packed transforms | 1,000 | 0.191 | 1.015 | 1.003 | 0.876 | 0.844 |
| Individual callbacks | 1,000 | 2.196 | 2.161 | 2.179 | 3.312 | 3.418 |
| Rust host calls | 1,000 | 0.496 | 1.302 | 1.301 | 1.217 | 1.168 |
| Allocations | 1,000 | 0.783 | 1.589 | 1.578 | 1.156 | 1.084 |
| Math | 10,000 | 8.940 | 16.814 | 16.809 | 13.742 | 11.305 |
| Packed transforms | 10,000 | 1.895 | 9.993 | 9.909 | 8.760 | 8.467 |
| Individual callbacks | 10,000 | 22.385 | 21.962 | 22.208 | 34.322 | 35.389 |
| Rust host calls | 10,000 | 5.010 | 12.911 | 12.939 | 12.444 | 11.785 |
| Allocations | 10,000 | 8.346 | 16.363 | 16.263 | 12.803 | 12.049 |

| Memory metric | A | B | C | D | E |
| --- | ---: | ---: | ---: | ---: | ---: |
| Peak process RSS across the suite, MiB | 70.4 | 70.4 | 70.4 | 108.1 | 112.0 |

The same executable also measured per-case VM allocator use. For the 10,000-object allocation fixture, A peaked at 13.2 MiB of sampled VM allocation and D peaked at 47.8 MiB. The example binaries linked the same core system libraries, with the Luau variants also linking `libstdc++.so.6` in this build.

[Whole-step measurements and all scales](<../../../Rot Engine/target/tmp/lua-vs-luau/Final Engine Step Release Trials/summary.json>) · [Runner](compare-engine-release.py)

## Runtime parity observed

All five variants agreed on each owner's final pose, callback count and committed tick and revision. Focused Rot tests interrupted looping scripts in flight, recovered through live reload and rolled late failures back across transforms, globals and on-disk saves. Tests also preserved nested transform aliases across live resynchronization. The Luau interpreter passed the existing Canopy runner animation regression as a compatibility fixture.

The wider Luau suite recorded **134 passed, five failed and seven ignored**. Failures involved number-to-text output, the engine's Lua random sequence and `math.random(0)` contract, rounding of a large integer literal, the Lua-specific version check and construction under a 512 KiB budget. A production Luau implementation would need to preserve or version those behaviors, plus support deterministic execution limits and the debugger’s breakpoints, stepping and locals. The experimental watchdog uses cancellation polls. The Luau debugger explicitly refuses attachment in this experiment.

[Lua 5.4 reference](https://www.lua.org/manual/5.4/manual.html) · [Luau compatibility](https://luau.org/compatibility/) · [Luau embedding](https://luau.org/sandbox/)

## Reproducibility

The local `experiment/lua-vs-luau` worktree contains the [locked benchmark source](README.md). Embedding source is `4e00010a`. The five unoptimized integration controls were rebuilt on `f5bb8ea021bb9c1c4a5f32c32ffc955493d7dd78`. The report records Linux measurements. Cross-platform export and application-level performance need their own runs before a product switch.

## Matched optimized pose access

The final trial uses the same fully validated stack-only pose algorithm for Lua and Luau. All five release builds verified the oracle at all three scales. Five order-balanced rounds timed the 10,000-object fixtures. **p95 milliseconds per step.**

| Workload | Objects | Shipping Lua | Lua watchdog, original bridge | Lua watchdog, new bridge | Luau watchdog, new bridge | Native Luau watchdog, new bridge |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Math | 10,000 | 8.889 | 8.881 | 10.158 | 7.626 | 5.389 |
| Packed transforms | 10,000 | 1.841 | 1.897 | 3.147 | 2.684 | 2.492 |
| Individual callbacks | 10,000 | 22.343 | 21.982 | 22.293 | 34.082 | 34.924 |
| Rust host calls | 10,000 | 4.964 | 4.937 | 6.304 | 6.166 | 5.672 |
| Allocations | 10,000 | 8.347 | 8.371 | 9.774 | 6.011 | 5.303 |

Native Luau led the matched, fully validating Lua accessor in four of five
workloads. The shipping Lua bridge still leads the new Luau bridge in
packed transforms, individual callbacks and the Rust host-call fixture.
Native Luau leads shipping Lua in math and allocation-heavy fixtures.
Median suite peak RSS was 70.3 MiB for shipping Lua, 110.7 MiB for optimized
Luau and 113.6 MiB for optimized native Luau.

The optimized bridge tests found a shipping Lua validation edge. A
hash-backed vector could present an extra key before index 3 and the old
reader skipped it. Both new readers reject it. Their release tests also
covered raw metatable bypass, integer tags, frozen Luau tables, cross-VM
keys, allocation failures, alias preservation and stack recovery.
The optimized binaries were built from `f3ac1f4144f3ce4490e112b4693b63981a3a4512`.

[Optimized measurements and raw trials](<../../../Rot Engine/target/tmp/lua-vs-luau/Optimized Engine Step Release Trials/summary.json>)

## Headless authoring comparison

LuaLS 3.19.2 and luau-lsp 1.70.1 ran against a Lua policy module and two consumers, one nested under Assets. The fixture used the documented callback host parameter, object lookup and optional AudioSource.

| Check | LuaLS | Strict Luau |
| --- | --- | --- |
| Rot's existing asset-root require, both consumers | Both resolved | Nested caller searched relative to its file |
| Producer rename reported in both consumers | Passed with one LuaCATS class annotation | Passed with an explicit asset alias |
| Producer signature error and both missing nil guards | Passed | Passed with the same alias |
| Go to implementation and host declaration | Both passed | Both passed with alias and an explicit tooling host module |

The tests edit the producer while both callers remain unchanged, verify errors at both callers, then repair the callers and verify the diagnostics clear. The strict Luau alias changes the source import spelling. A production integration would need an analyzer adapter or module-resolution changes to keep existing project imports.

[Authoring fixture and transcripts](<../../../Rot Engine/target/tmp/lua-vs-luau/authoring/REPRODUCE.md>) · [LuaLS annotations](https://luals.github.io/wiki/annotations/) · [Luau types](https://luau.org/types/) · [Luau LSP resolver](https://github.com/JohnnyMorganz/luau-lsp/blob/1.70.1/src/platform/LSPPlatform.cpp#L131-L180)
