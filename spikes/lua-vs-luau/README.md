# Lua 5.4 and Luau scripting microbenchmark

This independent Cargo workspace isolates the interpreter and host-boundary
costs of trusted, synthetic gameplay code. Both builds use the same Rust and
portable Lua sources and the same Rot-vendored mlua 0.12.2 from the
`cbb3bcbe` baseline. The lockfile uses mlua-sys 0.13.0, lua-src 551.0.2
(Lua 5.4.9), and luau0-src 0.22.0+luau740, the newest compatible non-yanked
0.22 release at the pinned baseline. The newer luau744 release in that series
was yanked. The next series requires a change to mlua-sys's dependency
constraint. These are development experiment dependencies. Both builds use the same
release profile with thin LTO and one Rust codegen unit.

From the Rot Engine repository root:

```sh
for vm in lua54 luau; do
    cargo +1.99.1 build --locked --release \
        --manifest-path spikes/lua-vs-luau/Cargo.toml \
        --features "$vm" --target-dir "target/lua-vs-luau/$vm" || exit
done
target/lua-vs-luau/lua54/release/rot-lua-vs-luau --verify-only
target/lua-vs-luau/luau/release/rot-lua-vs-luau --verify-only
```

Use the same build command with `vm=luau-jit` to request the optional
Luau native code generator. The JSON metadata reports whether this build
requests native code and whether mlua's platform capability probe succeeds.
The JIT may fall back to interpretation for individual functions. The main
comparison uses `lua54` and `luau` with both code generators disabled.

Run the already-built binaries without options to exercise all five cases
at 100, 1,000 and 10,000 objects, each in a fresh VM, with 30 warmup frames
and 300 measured frames. Use `--case`, `--objects`, `--warmup` and
`--frames` to isolate a case or increase samples. Use `--verify-only` for
the same fixture and oracle without frame timing. To run the focused tests,
replace `build` with `test` in the build command. For repeatable timings
keep compilation outside the run, use equivalent CPU affinity and power
conditions, and alternate the order of fresh executable invocations.

| Case | Work in each frame |
| --- | --- |
| `vm` | One Rust call into Lua. Update the positions and velocities in preallocated Lua tables with a deterministic snapshot of the next object in order. |
| `per_object` | One Rust callback per object. Each calls `host.read(index)` for a tick-start snapshot and `host.stage(index, position, velocity)`. Rust checks index order, value ranges and completeness and commits a preallocated staged buffer. |
| `packed` | The same snapshot, validation and commit. One Rust call dispatches the same object-update function for the entire frame. The two Lua-to-Rust calls per object stay in the timed path. |
| `tables_gc` | The same update arithmetic using a fresh queue and two fresh nested tables per object every frame. The queue is transient and its new state rows replace the old rows. Each VM uses its default automatic GC settings. |
| `module_coroutine` | Load a shared game chunk and an event module once during VM setup. Every frame, a staggered eighth of the objects gets an event. The first event creates and suspends a handler and the second resumes it to completion. A handler's output depends on which event came first. |

Timing covers the outer gameplay call(s) and, where applicable, host
validation and commit. VM setup, chunk loading, checks of reported frame
work, and the independent final-state oracle are outside the sample window.
The shared position and velocity arithmetic uses small exact integers so
the two VMs can be checked row-for-row against Rust. The Rust oracle derives
coroutine event pairs from the staggered schedule. The output digest is
64-bit FNV-1a over the ordered little-endian positions and velocities after
successful equality checks. An oracle mismatch exits nonzero before any
result JSON is emitted.

The executable writes one JSON report. Each case has `workload`, `objects`,
`sample_ns`, `warmup_ns`, `digest`, operation counts for the measured frames,
and VM allocator values sampled outside the timed window. `operations`
counts updates or events. Counts for entering Lua, committing, reading and
staging describe the executed dispatch and validated snapshot boundaries.
The module count is from setup and the coroutine counts are checked against
the independent schedule. The GC table count describes the fixture's
explicit table constructions and excludes implicit allocator calls.
`vm_sampled_peak_bytes` is the largest of samples from setup, every 32nd
frame and both endpoints. Linux `process_peak_rss_bytes` is the process-wide
high-water mark sampled after the last case and includes host and Rust
oracle allocations. Isolate one case per process to compare RSS per case.
Time arrays are empty in verification-only mode.

A migration assessment requires separate evidence from Rot's actual scene
tick, persistence, capability checks, deadlines, editor/player integration,
module reload and the Canopy regression fixture.

## Rot Engine Step comparison

The experiment branch also builds the same trusted component scene fixtures
through the actual `rot_behavior::Engine::step` path. Compare the same row
and owner count between these four binaries.

| Build | Features | Pose transfer | Execution guard |
| --- | --- | --- | --- |
| A | `lua54` | Lua 5.4 specialized | Shipping Lua instruction budgets |
| B | `lua54,generic-pose` | Safe mlua table API | Shipping Lua instruction budgets |
| C | `lua54,generic-pose,watchdog-experiment` | Safe mlua table API | Cancellation polled by the 1,000-instruction Lua hook |
| D | `luau-experiment,watchdog-experiment` | Safe mlua table API | Cancellation polled by Luau's VM interrupt |

These builds isolate rot-behavior because the editor and player dependencies
still select the default Lua 5.4 backend. Keep the separate target directories
and run the already-built executables during quiet measurement.

```sh
build_step() {
    cargo +1.99.1 build --locked --release -p rot-behavior --example compare_step \
        --no-default-features --features "$2" --target-dir "target/lua-vs-luau/$1"
}
build_step step-lua54 lua54
build_step step-lua54-generic lua54,generic-pose
build_step step-lua54-watchdog lua54,generic-pose,watchdog-experiment
build_step step-luau luau-experiment,watchdog-experiment

timeout 120s target/lua-vs-luau/step-luau/release/examples/compare_step --verify-only
timeout 120s target/lua-vs-luau/step-lua54-watchdog/release/examples/compare_step \
    --objects 1000 --case host_calls --warmup 30 --frames 300
```

The examples default to 100, 1,000 and 10,000 owners, using 30 warmup frames
and 300 sampled frames. `math` runs 16 stateful integer updates per callback
and publishes a pose checksum every 16th frame. `packed_pose` applies one
transform update per owner, and `per_object_pose` attaches two real updating
scripts to each owner so the batch dispatcher declines the scene. Each script
sees the same tick-start pose in that fixture. `host_calls` reads frame, dt
and time scale across the Rust boundary and writes the frame to its transform.
`allocations` constructs two tables per owner per frame with one retained
state chain link. All cases use the same sources and shipping memory limit on
every build. Tests cover module loading, events and coroutines separately.

The JSON includes `setup_ns` and `reset_ns` in addition to both frame sample
arrays. Independently computed expected poses and one successful tick and
commit revision per step are required before output. A separate profiled frame
after the measured interval verifies the actual update counts. The per-case
SHA-256 digest covers the ordered final position, rotation, and scale bytes
at the end of measurement. VM bytes are recorded at Reset, after warmup,
after the samples, and every 32 frames. Linux process RSS includes all cases
and host allocations. Use a fresh process per case for per-case RSS.

The timing fixtures use finite code and leave the wall watchdog unarmed.
Use an external timeout on all runs. The separate
`experiment_step_watchdog_aborts_in_flight_and_live_reload_recovers` regression
arms a wall watchdog against an updating script and checks that cancellation
keeps the last committed tick and transform through live reload. Run
`timeout 120s cargo test --locked -p rot-behavior --lib --no-default-features
--features luau-experiment,watchdog-experiment experiment_step` (on one line),
or substitute the Lua watchdog features. Additional targeted tests check pose
validation and aliasing. The Luau experiment uses VM safe-point cancellation
and reports the Lua line debugger as unsupported. Production-equivalent fuel,
debugger support, editor/player parity and untrusted code admission require
a separate validation stage.

A broad Luau `--lib` smoke run on the experiment found five compatibility
failures in the existing suite. Re-run that suite with an external timeout.
The failures cover Lua's number-to-string formatting, `math.random(0)`,
rounding an integer literal above 2⁵³ before host state admission,
the raw `_VERSION` check, and Luau VM setup at the test's 512 KiB limit.
The default engine budget used by all five fixtures is 256 MiB.

Optional control E uses `build_step step-luau-native luau-native-experiment`
for a separate native Luau binary with D's pose path and interrupt policy.
The JSON marks the native request. The Stage 1 capability probe can confirm
host support, and individual functions may still fall back to the VM.
Run the in-flight watchdog test under `luau-native-experiment` before using
that binary for timing.

## Matched validated raw pose comparison

The experiment branch adds `fast-pose-experiment` for a common stack-only
batched pose transfer. The generic-pose dependency on Luau stays enabled
for the earlier controls. The fast feature takes precedence and reports
`pose_accessor: "fast"` in new benchmark binaries. The report also exposes
`native_requested` and `watchdog_hooks`. Keep the earlier binaries and
their data immutable.

| Build | Features | Pose transfer |
| --- | --- | --- |
| F | `lua54,watchdog-experiment` | Historical Lua 5.4 specialized transfer |
| H | `lua54,watchdog-experiment,fast-pose-experiment` | Validated stack transfer on Lua 5.4 |
| G | `luau-experiment,fast-pose-experiment` | The same validated stack transfer on Luau |
| G native | `luau-native-experiment,fast-pose-experiment` | G with the separately enabled native code generator |

```sh
build_step step-lua54-shipping-watchdog lua54,watchdog-experiment
build_step step-lua54-fast lua54,watchdog-experiment,fast-pose-experiment
build_step step-luau-fast luau-experiment,fast-pose-experiment
build_step step-luau-native-fast luau-native-experiment,fast-pose-experiment
```

Use H and G for the VM comparison under the same validation and matched
watchdog policy. Compare H with C and G with D to estimate the cost of the
generic table bridge. Compare F with A for the instruction-budget control
and H with F for the difference between historical and full validation.
For the full-key read comparison, every vector is raw-iterated and must
supply each of indices 1 through 3 once with finite values representable as
`f32`. Writable vectors with canonical keys keep their identity during
resync. Damaged vectors and Luau-only integer-tagged key tables are replaced
so ordinary array-index access continues to work. Reads can interpret discrete
Luau integer payloads and keys, and reject duplicate logical indices.
For example, the historical reader resumes iteration at key 3 and can miss
a hash-backed extra key 0 placed before it. Compare that historical baseline
as shipped. The steady-state Step cases predominantly exercise reads.
Initial sync and live resync writes are covered by dedicated correctness tests.

Before taking timings, run the accessor and engine regression tests for each
control with an external timeout. Use its existing target directory and
feature string from the build instructions. The historical control F runs
the historical characterization test in `fast_pose` and the shared engine
regressions. Run the full accessor test target on each fast variant.

```sh
timeout 180s cargo +1.99.1 test --locked -p rot-behavior \
    --no-default-features --features luau-experiment,fast-pose-experiment \
    --target-dir target/lua-vs-luau/step-luau-fast --test fast_pose
timeout 180s cargo +1.99.1 test --locked -p rot-behavior \
    --no-default-features --features luau-experiment,fast-pose-experiment \
    --target-dir target/lua-vs-luau/step-luau-fast --lib experiment_step
timeout 90s target/lua-vs-luau/step-luau-fast/release/examples/compare_step --verify-only
```

## Repeat the paired timing

Both timing drivers use Linux CPU affinity and collect the SMT sibling’s
occupancy. Supply immutable paths to the already-built executables. The
drivers check the executable hashes, count the work in each case and
verify that every case has the same output digest across builds. Each
process writes raw JSON, and the runner summarizes the per-run p50, p95
and p99 values in the selected output directory.

- `compare-release.py --commit SHA OUTPUT LUA LUAU LUAU_NATIVE`
  runs all scales in six balanced embedding trials.
- `compare-engine-release.py --commit SHA OUTPUT A B C D E`
  runs all scales in ten balanced whole-step rounds.
- `compare-engine-release.py --commit SHA --optimized --single-balance
  --objects 10000 OUTPUT A F H G G_NATIVE` runs five balanced optimized
  rounds at 10,000 objects. Verify all three scales before timing.

These drivers default to CPU 6 and its SMT sibling, CPU 7. Confirm the pair
matches the test hardware. Keep builds, UI automation and other heavy
processes out of the timing window.
