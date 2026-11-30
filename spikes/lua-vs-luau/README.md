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
