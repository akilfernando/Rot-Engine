# mlua0.12.3 provenance and local extensions

The runtime qualification branch vendors the exact [mlua0.12.3 registry archive](https://static.crates.io/crates/mlua/mlua-0.12.3.crate), SHA-256 `b9d9ed6deb2d17dbd89b71140f7fb8c6a3e5d897cd1bbc82ffaec1658bed6983`. It uses [upstream commit cbd45a7](https://github.com/mlua-rs/mlua/commit/cbd45a79ffdcf424314eaf43b51dcb6807ef5297). The MIT license is retained. The upstream README, FAQ, changelog and repository-relative release notes use `.upstream` filenames locally. Cargo metadata retains the registry versions and enables the optional local `fast-pose-experiment` feature.

[ROT-local.patch](ROT-local.patch) contains the changes to the upstream debug, table and Lua state files. The standalone `src/table/fast_pose.rs` module supplies the experimental pose bridge.

1. Safe `Debug::local(index)` in `src/debug.rs`. It checks that the borrowed Debug belongs to the currently active Lua state **before touching the stack**, validates a positive `c_int` index, reserves stack slots, guards stack restoration, copies the local name and roots the returned value using upstream's fallible conversion. Luau uses its level-based `lua_getlocal` for interpreted frames. The extension stays inside this dependency's existing unsafe boundary; Rot Engine code forbids unsafe. The original disposable trial, review and limitations are recorded in [debugger evidence](../../docs/evidence/M8-lua-debug-trial.md). This is not a universal soundness proof or an engine unsafe-code waiver.
2. Safe `Table::read_pose_batch` and `Table::write_pose_batch` in `src/table.rs` (`#[cfg(feature = "lua54")]`). They verify that the sequence table and key strings share the same Lua state (`Error::MismatchedRegistryKey`), guard stack reservation and restoration, bypass metamethods via `lua_rawgeti`/`lua_rawget`/`lua_rawseti`/`lua_rawset` inside `protect_lua!` (for table allocation/writes) to read/update `1..=count` raw 3-vector transform tables (`translation`, `rotation`, `scale`) and reject non-numeric vectors or extra keys outside indices `1..=3` without per-object `Table`/`Value` Rust handle allocations. Removal trigger for `read_pose_batch`/`write_pose_batch`: remove if an upstream batched raw-table C API view or JIT/FFI alternative meets the `<= 2 ms` 10k-script update budget.

The qualification lockfile pins `mlua-sys0.14.0`, `lua-src551.1.1` and `luau0-src0.24.1+luau748`. Lua 5.4.9 remains the default. The PUC Lua runtime can also use Lua 5.5.1 with the local debug accessor and experimental pose bridge. Luau 0.748 uses upstream bindings that match its shifted VM type tags. Native qualification uses safe wrappers around `luau_codegen_supported`, `lua_hascustomexecution` and `lua_incustomexecution`. The two frame queries use the C ABI declared by Luau 0.748 in `VM/include/lua.h` and the same active-call-stack depth bound as `VM/src/ldebug.cpp`. The old Luau integer-tagged key fixture belongs to the 0.740 experiment.

The earlier runtime test revision `bea2f359` retains mlua0.12.2, mlua-sys0.13.0, Lua 5.4.9 and Luau 0.740 for exact historical controls. The Lua 5.4.9 C source files in the two locked `lua-src` archives are byte-identical.

The optional `vm-canonical-pose-experiment` uses pinned [VM headers](rot_vm_headers/README.md) for a bounded, read-only check of plain three-slot vectors (or four slots with an empty tail). If the shape is uncertain, the original strict scan handles the vector. `ordered-pose-experiment` is the independent public-API comparison. Neither feature is the default.

The Luau debugger installs a VM single-step callback only during an attached
session. It shares mlua's thread creation dispatcher and uses resume hooks
to enable and disable single-step on active coroutine frames. The callback
uses the regular pooled error representation, with fresh failure storage
reserved above the live registers instead of at slot 1. The
[private-layout header README](rot_vm_headers/README.md) describes the
target-qualified bytecode position helper. Luau compiles newly loaded
scripts at O0/debug level 2 without native code for an armed Reset. O1
eliminates locals required by the existing snapshot test. Detaching
restores the previous compiler and native options for future script loads.

The optional Rot guarded interrupt uses a separate Luau callback with
concrete owner-thread deadline and cancellation fields. It returns before
the ordinary protected trampoline when there is no interrupt reason. An
observed stop uses the existing protected error path. The regular and
one-shot interrupts retain their own callback path.
