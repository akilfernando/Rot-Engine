# Reproducing the runtime qualification

The timing binaries use `2771738b` from the experimental branch, based on
production main `b93ecbfa`. Rebuild all candidates from the same checkout.
Use separate Cargo target directories and copy the final `compare_step`
executable from each target. The release profile is the workspace default.
This run used Rust 1.99.1, GCC 16.2.1 and an Intel i9-13900H on x86-64 Linux.

| Binary | Cargo features | Runtime settings |
|---|---|---|
| Lua 5.4.9 deadline | `lua54,watchdog-experiment,vm-canonical-pose-experiment` | `ROT_QUALIFICATION_GC=default` |
| Lua 5.5.1 deadline | `lua55-experiment,watchdog-experiment,vm-canonical-pose-experiment` | `ROT_QUALIFICATION_GC=generational` |
| Luau 0.748 native deadline | `luau-native-experiment,vm-canonical-pose-experiment,luau-guarded-interrupt-experiment` | `ROT_QUALIFICATION_GC=tight`, `ROT_QUALIFICATION_LUAU_OPT_LEVEL=2`, `ROT_QUALIFICATION_LUAU_INLINER=on` |
| Luau 0.748 interpreter deadline | `luau-experiment,vm-canonical-pose-experiment,luau-guarded-interrupt-experiment` | `ROT_QUALIFICATION_GC=tight`, `ROT_QUALIFICATION_LUAU_OPT_LEVEL=2` |
| Lua 5.4.9 instruction quota control | `lua54,vm-canonical-pose-experiment` | `ROT_QUALIFICATION_GC=default` |

Build each row with the corresponding features and target directory.

```sh
cargo build --locked --release -p rot-behavior --example compare_step \
  --no-default-features --features "$features" --target-dir "$candidate_target"
```

The main three-candidate JSON config has one member per binary. Each member
specifies `binary` as its executable path, `env` as the settings in the
table, `flags` as `["--require-guards", "--qualification-timeout-ms", "250"]`
and `expect` as `{"watchdog_armed": true, "watchdog_timeout_ms": 250}`.
The callback-dense controls use 1,000 ms for the operations in that batch
because the 10,000-object per-object fixture can exceed 250 ms during Reset.
For the Lua quota row use only `--require-guards` and expect
`instruction_budget_armed` to be true and `watchdog_armed` to be false.

```sh
runner=spikes/lua-vs-luau/compare-qualified-release.py
python3 "$runner" finalists.json matched --source 2771738b \
  --max-sibling-busy 0.15 --blocks 4
python3 "$runner" finalists.json mixed-1000 --source 2771738b \
  --max-sibling-busy 0.15 --blocks 3 --case mixed --objects 1000
python3 "$runner" finalists.json mixed-10000 --source 2771738b \
  --max-sibling-busy 0.15 --blocks 3 --case mixed --objects 10000
```

The runner uses logical CPU 6 and records load on its SMT sibling 7. Confirm
the topology with `lscpu -e=CPU,CORE` and reserve an equivalent pair if using
another machine. With the busy cutoff enabled it saves and repeats a full
round when any candidate's sibling exceeds the cutoff. It verifies every
case against the same expected digest, callback counts, ticks and revisions.
It saves the executable hashes, exact parameters and all raw samples.

For A/A repeatability, use two differently named config entries pointing to
the identical Lua 5.4.9 binary, with the same settings. Run each mixed size
in isolation. The probe runs on both Luau variants with the same settings as
their timing candidate and no timed callbacks.

```sh
"$candidate" --probe-native --objects 16 --warmup 1 --frames 4 \
  --require-guards --qualification-timeout-ms 250
```

The generic relocated build test starts with a distinct authored scratch
project, builds through the editor, removes the original project from its
original path and moves the package. It then launches the same player twice
from a separate current directory and checks the final script result against
an independent expected value. In the Luau player, enable
`luau-default-deadline-experiment` alongside the guarded native features.
This later source adds the selectable defaults and leaves the portable
benchmark's explicit 250 ms control unchanged.

```sh
cargo build --locked --release -p rot-player \
  --no-default-features --features "$export_features"
ROT_QUALIFICATION_PLAYER="$PWD/target/release/rot-player" \
  cargo test --locked -p rot-editor --no-default-features \
  --features "$export_features" generic_script_project_replays_after_relocation \
  -- --ignored --nocapture
```

The native Windows jobs exercise the result oracle and relocated package
without measuring frame latency on hosted hardware.
