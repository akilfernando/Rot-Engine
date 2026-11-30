# Pinned VM headers used by the qualification branch

These are unmodified headers copied from the same locked source archives
used by mlua-sys 0.14.0. The Lua directories are rooted at their upstream
source directories. The Luau directory preserves the VM and Common paths.

| Directory | Cargo source archive | SHA-256 |
| --- | --- | --- |
| lua-5.4.9, lua-5.5.1 | lua-src 551.1.1 | `fc850974ab58b3b4bb65ac2415a077861a1c16b087629ee01cd04ccb9c82be61` |
| luau-0.748 | luau0-src 0.24.1+luau748 | `ab2f621c6f730cd6bce953ba86144e1c3acd1e7b4f0032bfac14d31ea2c9fb34` |

The private-layout shims are built for x86-64 GNU/Linux. The pose shim
requires a vendored VM and falls back to public-API validation whenever
it cannot prove the vector's shape. Building Luau with custom
`LUAU_CXXFLAGS` or `LUAU_INCLUDE_DIRS` disables the private-layout shims.

For tables, each pinned `lua_topointer` implementation returns the live
`GCObject` address. The corresponding VM state headers place Table in Lua’s `GCUnion` and
LuaTable in Luau’s `GCObject` union. The active Lua stack roots the object for
the duration of the call. The pose shim reads only array slots, tags and
the proven absent or empty hash node. All writes still use public VM APIs
for barriers, readonly handling and error protection.

The debugger shim reads the active interpreted bytecode offset and opcode
only inside Luau's single-step callback. Luau 0.748's `luau_callhook`
advances `savedpc` by one before invoking the callback and restores it
afterward. The debugger uses that position for backward control flow
on the same line and for the root return. Where the pinned layout is
unavailable it can inspect lines and locals, but does not have the
bytecode position needed for those two behaviors.
