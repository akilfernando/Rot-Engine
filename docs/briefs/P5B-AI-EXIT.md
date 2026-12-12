# P5B-AI-EXIT

## Outcome

A creator can ship a small game from Basic 3D and an update to Canopy Crossing. Verify each path with AI disabled and with shared editing. The user chose technical completion as the stopping point on 2026-12-13.

## Why

A working command alone cannot show whether a creator can finish a change, recover from a mistake or pass the game to a player. Keep the same project through each journey.

## Facts

The Basic 3D template in crates/rot-editor/src/scene_editor/project_picker/templates.rs supplies Cube and Gameplay Camera. docs/guide/scripting.md describes normal source editing and per-attachment properties. docs/guide/play-and-build.md covers Record Input, Expected destination, Scenes in Build and File → Build. Canopy's level-1.scene.play-check.json has 268 inputs and tests the results canvas. The stock adapter supports guarded edits, source proposals and saved checks. scripts/mcp_sessions_smoke.py exercises the dock with a private provider. The handoff change in 24787875 scopes reveals to their origin.

## Do

1. Run target/debug/rot-editor --test examples/rot-platformer --scene level-1.scene.json --json. Expect a pass at tick 268. Use disposable copies and the app-scoped test route for all edits.
2. In two fresh projects, move a character in view, interact and cross rooms. Set independent overrides on a shared script. Record a doorway check, reproduce a known failure, locate it and review a source repair. Use the normal code editor in one copy and approved MCP with native review in the other. Preserve the inputs and expectations.
3. Tune Canopy's jump in the Inspector and through MCP in separate copies. Reopen and replay. In a separate handoff exercise on one copy, change Y manually after a client reads, then try to change X. Repeat through external MCP and docked Agent.
4. Check all four native builds after moving them. Inspect captures, keyboard controls, retries, approvals and interruptions. Check the gate, release timings and tool list. Put outcomes in the commit. Submit for independent review.

## Done when

- Both modes save, reopen, play and ship each change. A shared edit affects both rooms without losing their overrides. A fresh client reads the saved state. The same check that failed passes after repair.
- Both clients see stale_revision with no write, reread, retry and hand back the object. Native Undo and Redo keep the manual edit.
- The moved games reproduce the expected results. No required action relies on editing internal files. Record the platform, hardware, limitations and checks against applicable budgets. An independent reviewer reruns the checks and decides whether to close.

## Not now

A human walkthrough, wider provider and hardware qualification, and further guidance or parity work remain separate.

Sample is a disposable Basic 3D game and copies of examples/rot-platformer.
