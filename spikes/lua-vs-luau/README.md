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
