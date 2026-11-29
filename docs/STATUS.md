# Status

Updated 2026-11-29. The plan was reviewed against the code on 2026-11-27.
Earlier pages: [2026-11-27](archive/STATUS-2026-11-27.md),
[2026-11-25](archive/STATUS-2026-11-25.md),
[2026-11-17](archive/STATUS-2026-11-17.md).

## Where to work

- **Trunk:** `main`, on `origin`. Branch from it and merge back to it.
- **Push policy (user, 2026-11-17):** fully autonomous. Push, open pull
  requests, review, merge and keep branches tidy without asking.
- **Leftovers:** cleaned on 2026-11-27. Run `python3 scripts/tidy.py` at the
  end of a package and remove what is yours. Worktrees under
  `~/Projects/Ruster-Audits` and `~/Projects/Ruster-Creations` are kept on
  purpose.

## Now

The Repair lane is complete. The editor is ready for [U-EXIT](briefs/U-EXIT.md)
and the next Play package is [P4-12b](briefs/P4-12b.md). See the [backlog](BACKLOG.md).

## What a creator can do today

Create a project and scenes; build object hierarchies and prefabs; import
OBJ, glTF, PNG and WAV; edit PBR materials, lights, shadows, sky, fog and
post-processing; attach Lua scripts with shared modules, coroutines, events,
a fixed-step clock and repeatable random numbers; add rigid
bodies, joints, capsule and mesh colliders, and a character controller;
play imported animation through a
state machine; test in Play with live editing; build a Linux game folder.
An approved AI app can do the scene editing through MCP and shares Undo.
Help → Documentation opens the nine-page [creator guide](guide/README.md).
Creators have a [Lua API reference](LUA-API.md). AI apps can discover it
and the component fields, defaults and ranges through `rot_tools`.
The Inspector edits collider friction and bounciness in Play, and Lua
collision callbacks receive a world-space point, normal and impulse.
Inspector fields commit on Enter, Tab, focus loss or drag release. Component
menus support Reset, Copy, Paste Values, Move and Remove.
Game previews the player camera at the chosen aspect ratio. Play can maximize
Game, and Stop restores the previous view. Switch to Scene during Play to
inspect the running world with the editor camera.
The toolbar gives quick access to Play, layouts and AI Connection, and the
status bar opens Console from its warning and error counts. Double-click
a Lua error to open its file and line. The Script Debugger and approved AI
apps share breakpoints, stack frames, locals, Step and Continue.
Open [Canopy Crossing](../examples/rot-platformer/README.md) to run and jump
across four islands, collect ten coins and reach the flag. Collecting a coin
removes it from Play and spawns a bonus coin in the meadow.

How far each area is from Unity and Unreal is in the
[scorecard](PARITY-PLAN.md#2-where-we-are): of 32 areas, one is solid,
fourteen are usable, eight are prototypes and nine do not exist yet.

## Checked on 2026-11-29

- The full gate passed 771 Rust tests and 27 Python runner tests. The
  default run skipped 23 opt-in tests.
- `python3 scripts/check.py --gpu` on the RTX 4060: 10 of 10 pass.
- The MCP smoke covers edit, screenshot and Undo. The screenshot waits for
  the edited viewport to redraw while preserving the scene and revision guards.
- Claude Code discovered the Rigid Body and Lua APIs, attached a body and
  script to a disposable cube, and produced floor-hit logs in Play. It
  also added Capsule and Mesh Colliders and saved their material values.
  A relocated build preserved every collider field through 600 ticks.
- The 600-tick player replay exercised a fall, respawn, a second-island
  landing and four pickups. A replay from a moved build reached the flag
  with all ten coins. The moved Linux player also rendered 181 frames.
- Canopy Crossing in release Play on the RTX 4060, 1007×623 editor window:
  five Stats readings gave 1.8–2.4 ms CPU per frame and 0.15–0.24 ms GPU.
- Release benchmarks, five runs on the same performance core with shipping
  limits: 10,000 logic scripts 1.56 ms p50 and transform writes 1.77 ms
  p50 and 1.89 ms p95. The full 1,000-rigid-body step took 0.70 ms p50.
  The docked editor panels measured 0.49 to 1.35 ms at 5,000 objects.
  Scrubbing a field across that selection took 1.46–1.49 ms p95.
- The 100,000-triangle Mesh Collider with 1,000 boxes took 2.46–2.58 ms
  p50 and 3.70–3.85 ms p95 per full step at steady state over five pinned
  runs. The settling period reached 4.20 ms p95.
- In the native Inspector, Enter committed Capsule friction in one revision.
  An AI client saw that value, and shared Undo restored the previous value.
- In an isolated Linux desktop, Focus Game Controls acquired input, Escape
  released it, and Exit handled Cancel and Discard with unsaved edits. Help
  opened the published nine-page guide in a private Firefox profile.
- The editor shell in both themes at 1280×800, 1920×1080 and 960×1080.
  App-scoped Tab input reached the menus, toolbar, panels and status bar.

## Known problems

- Sound works on Linux only.
- An editor serves one AI adapter at a time.

## Not verified

- Nothing has been tried by a person since the user's walkthrough of the
  previous editor on 2026-11-19.
- Windows: the workspace compiles in CI. Nothing has been run there.
- Physical pointer-to-display latency for gizmos.

## Installed on this machine

The **Rot Engine** desktop launcher runs the Linux release built from
`5e744574` on 2026-11-29. The installed editor, player and MCP adapter match
the release binaries. Run `python3 scripts/install_local.py --rollback` to
restore the previous installation. The debug `rot-mcp` and `rot-editor`
under `target/debug/` were built from the trunk on 2026-11-29.
