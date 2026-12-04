# FBX import uses a reader written in this repository

On 2026-12-04 the user chose to write Rot's own FBX reader in Rust
instead of adding a third-party FBX library.

## What was weighed

The agent set out five routes: the `ufbx` C library through its Rust
bindings, the Autodesk FBX SDK, the pure-Rust `fbxcel` parser, Assimp, and
converting with an outside tool. The agent recommended `ufbx` as the
fastest route to broad coverage and estimated an own reader at four to six
packages against one. These were the agent's estimates from knowledge of
the format, not measurements, and no licence was checked online.

## Why an own reader

- Asset files are untrusted input, and a reader in safe Rust adds no C
  parser to the editor.
- No new dependency, no licence review and nothing hard to reverse. The
  one outside piece, decompression, is already in the build.
- Import errors, limits and settings stay under the project's control.

## Consequences accepted

- More work, delivered in steps: the container, hierarchy and static
  meshes first; then skinning; then animation; then the text format, older
  versions and blend shapes.
- Coverage is stated by source. Files written by Blender can be generated
  and checked on the development machine. Files from Maya, 3ds Max, Mixamo
  and others are unverified until samples are supplied, and the guide must
  say which sources are verified.
- A file the reader cannot read correctly must fail with a named reason
  rather than import wrongly where the reader can tell.

The reader produces the same model structures as the GLB importer, so
placement, materials, skins and the Animator need no change.
