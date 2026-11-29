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

Phase 4 (Play) is active, with repairs and editor work ahead of it. The next
package in each lane: [R-04](briefs/R-04.md), [U-04](briefs/U-04.md),
[P4-S1](briefs/P4-S1.md). The order is in the [backlog](BACKLOG.md).

## What a creator can do today

Create a project and scenes; build object hierarchies and prefabs; import
OBJ, glTF, PNG and WAV; edit PBR materials, lights, shadows, sky, fog and
post-processing; attach Lua scripts with coroutines and events; add rigid
bodies, joints and a character controller; play imported animation through a
state machine; test in Play with live editing; build a Linux game folder.
An approved AI app can do the scene editing through MCP and shares Undo.
Creators have a [Lua API reference](LUA-API.md). AI apps can discover it
and the component fields, defaults and ranges through `rot_tools`.
The toolbar gives quick access to Play, layouts and AI Connection, and the
status bar opens Console from its warning and error counts.

How far each area is from Unity and Unreal is in the
[scorecard](PARITY-PLAN.md#2-where-we-are): of 32 areas, one is solid,
thirteen are usable, nine are prototypes and nine do not exist yet.

## Checked on 2026-11-29

- `python3 scripts/check.py --full`: passed. 723 tests, 22 ignored.
- `python3 scripts/check.py --gpu` on the RTX 4060: 10 of 10 pass.
- `python3 scripts/mcp_smoke.py`: the AI route works end to end, with the
  viewport in its dock tab.
- Claude Code discovered the Rigid Body and Lua APIs, attached a body and
  script to a disposable cube, and produced floor-hit logs in Play.
- Release benchmarks on a quiet machine: 1,000 rigid bodies 0.77 ms a step;
  10,000 scripts 1.62 ms for logic and 1.90 ms when writing transforms
  (budget 2 ms); editor panels 0.49 to 1.35 ms at 5,000 objects.
- The docked editor and its menus, viewed in screenshots at 1280×800 and
  960×600.

## Known problems

- The Game tab shows the same view as Scene ([U-05](briefs/U-05.md)).
  The Inspector still has an Apply button ([U-04](briefs/U-04.md)).
- The Script Debugger command has no panel yet ([U-06](briefs/U-06.md)).
- The editor creator guide is out of date ([R-05](briefs/R-05.md)).
- The 10,000-script budget has thin headroom ([R-04](briefs/R-04.md)).
- No skinned model has been used in a project. Sound works on Linux only.
- An editor serves one AI adapter at a time.

## Not verified

- Nothing has been tried by a person since the user's walkthrough of the
  previous editor on 2026-11-19.
- Windows: the workspace compiles in CI. Nothing has been run there.
- Physical pointer-to-display latency for gizmos.

## Installed on this machine

The **Rot Engine** launcher runs the 2026-11-26 release build, which is
older than all of Phase 4 and has no docking. Reinstall with
`python3 scripts/install_local.py`; `--rollback` restores the previous
build. The debug `rot-mcp` and `rot-editor` under `target/debug/` were built
from the trunk on 2026-11-29.
