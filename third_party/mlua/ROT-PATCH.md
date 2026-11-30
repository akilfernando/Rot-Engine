# mlua0.12.2 provenance and bounded local and batch pose accessors

Vendored2026-11-04 from the exact [registry archive](https://static.crates.io/crates/mlua/mlua-0.12.2.crate), SHA-256 `7a7ae6b65bf54b7fdd4cf5b6f44f60862350ebf3fe3779b3a9cc005e7fa14f81`. Original source, MIT license and normalized Cargo metadata are retained. Repository-relative upstream README/CHANGELOG/FAQ/release notes are preserved under `.upstream` names; the local README is a valid-link wrapper. Three compile-included Markdown documentation files keep their original names/content. Upstream: [mlua v0.12.2](https://github.com/mlua-rs/mlua/tree/v0.12.2).

The shipping source patch is [ROT-local.patch](ROT-local.patch), applied with `git apply --unidiff-zero` to the exact registry source for two bounded Lua5.4-only extensions:

1. Safe `Debug::local(index)` in `src/debug.rs`. It checks that the borrowed Debug belongs to the currently active Lua state **before touching the stack**, validates a positive `c_int` index, reserves stack slots, guards stack restoration, copies the local name and roots the returned value using upstream's fallible conversion. The extension stays inside this dependency's existing unsafe boundary; Rot Engine code forbids unsafe. The original disposable trial, review and limitations are recorded in [debugger evidence](../../docs/evidence/M8-lua-debug-trial.md). This is not a universal soundness proof or an engine unsafe-code waiver.
2. Safe `Table::read_pose_batch` and `Table::write_pose_batch` in `src/table.rs` (`#[cfg(feature = "lua54")]`). They verify that the sequence table and key strings share the same Lua state (`Error::MismatchedRegistryKey`), guard stack reservation and restoration, bypass metamethods via `lua_rawgeti`/`lua_rawget`/`lua_rawseti`/`lua_rawset` inside `protect_lua!` (for table allocation/writes) to read/update `1..=count` raw 3-vector transform tables (`translation`, `rotation`, `scale`) and reject non-numeric vectors or extra keys outside indices `1..=3` without per-object `Table`/`Value` Rust handle allocations. Removal trigger for `read_pose_batch`/`write_pose_batch`: remove if an upstream batched raw-table C API view or JIT/FFI alternative meets the `<= 2 ms` 10k-script update budget.

The backend enables `lua54` and `vendored`, without `send`, DEBUG, external loaders or standard-library exposure beyond explicitly copied math functions. Resolved `mlua-sys0.13.0` and `lua-src551.0.2` select the Lua54 branch, `lua-5.4.9`; selected headers define5.4.9, and actual backend tests assert runtime `_VERSION == "Lua 5.4"`. The earlier trial's dynamically linked system Lua5.4.9 remains separate build/distribution evidence. Bundled tests exercise both the safe local extension under nested active-coroutine changes and rooted nil/table locals and the batched transform read/write/validation path under plain Lua tables. No sanitizer/Miri/formal soundness claim follows. Root notices own distribution-license inventory. No DAP transport or editor debugger is provided by this crate.

Removal trigger: prefer an upstream safe local accessor meeting the same active-state/lifetime/stack contract after regression review. Do not broaden this patch into a private debugger framework. The normalized manifest is unchanged; root workspace membership/exclusion and dependency notices own integration.

## Experiment branch addition

The optional `fast-pose-experiment` feature adds the separate
`src/table/fast_pose.rs` module. It reuses the existing raw VM API and uses
the same full-key validation on Lua 5.4 and Luau. The original
`ROT-local.patch` and its two Lua 5.4 accessors remain the shipping baseline.
