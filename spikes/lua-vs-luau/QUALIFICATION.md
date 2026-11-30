# Rot scripting runtime qualification

The decision covers the runtime Rot should develop for new games. Existing
project conversion, change size and familiarity with the current backend
carry no weight. The first comparison is historical evidence and provides
controls for checking the new experiments.

## Candidates

- Reference Lua 5.4.9 remains the shipping control. Evaluate Lua 5.5.1 with
  the best verified garbage collection strategy and host bridge available
  to PUC Lua. Keep Lua 5.4 eligible if it performs better under the contract.
- Evaluate Luau 0.748 with its interpreter and supported native code. Verify
  which functions run natively. Retain a working interpreter fallback.
- Record the runtime, dependencies, target, compiler, settings and binary
  hashes. Build comparable release profiles and allow backend-specific
  optimizations that pass the same observable contract.

Sources are [Lua upstream](https://www.lua.org/versions.html) and
[Luau 0.748 upstream](https://github.com/luau-lang/luau/releases/tag/0.748).

## Common requirements

- Start, update, stop and reload scripts through Rot's real editor and
  player. Preserve stable host API semantics, object identity, transactional
  effects and deterministic replay. Check repeatable random sequences,
  project modules, properties, events and coroutines. A runtime's version
  string and diagnostic wording are descriptive.
- Enforce the shipped source and heap limits, bound runaway execution,
  interrupt active work and roll back its world and saved state. Report
  both behavior and overhead for the execution guards that would ship.
  Distinguish deterministic work quotas from timed cancellation and report
  any capability gap. Compare clean release and debugger-armed performance
  separately. Verify breakpoints, stepping, locals, cancellation and reload.
- Validate every raw transform component, including malformed key sets and
  nonfinite values. Check alias identity on resynchronization, staged
  mutations and rejected ticks. Preserve the same safety and validation
  when testing a faster bridge.
- Check usable diagnostics and navigation for the real host and modules.
  Build and exercise the relocated player, including a Windows build if
  eligible for a cross-platform decision. Use Canopy as an optional general
  compatibility fixture.

## Measurements and decision

Measure the same portable scripts and representative scene workloads first.
Include the documented logic and transform fixtures at 10,000 updates, a
host-heavy mixed scene, packed state transfer, allocation and module/event/
coroutine work. Multiple scales reveal costs hidden by 10,000-script
stress. An idiomatic comparison may use either language's native facilities
when outputs, work and project constraints are equivalent. Report it
separately from the portable measurements.

Check each candidate against an independent result oracle and accepted
callback and revision counts. Compare optimized binaries in balanced trial
order on the same pinned CPU and machine. Run compilation outside the
timed interval, report p50/p95/p99, peak VM and process memory, startup
and reset, and soak long enough to see retained memory and GC tail costs.
Capture raw samples and per-candidate failed runs as well as the results.

Tune against development runs. Freeze the finalists before the balanced
ranking. Judge eligibility by behavior and Rot's published budgets,
including the 2 ms p50 fixture budget. For eligible candidates, rank the
held-out mixed workload p95 at medium and large sizes and show the numbers
for each workload family. Treat differences inside the larger of 5 percent,
0.1 ms or repeated same-binary timing jitter as equivalent. Use p99, peak
memory, platform coverage and authoring outcomes to resolve a close timing
result. Attribute any common pre-existing memory overage with the script-free
control. Report material regressions and uncertainty alongside the ranking.
