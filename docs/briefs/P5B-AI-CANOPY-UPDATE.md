# P5B-AI-CANOPY-UPDATE — Revise and rebuild an established game

## Outcome

Make a modest jump and landing change in Canopy Crossing. Revise a coin
once, check the change in other routes and play the updated Linux build.

## Why

Basalt Pass followed one original project through release. The
[established-game exercise](../DIRECTION.md#what-to-try-with-creators)
checks whether a creator can change a working game without rebuilding
its controls, assets or courses.

## Facts

- `examples/rot-platformer/level-1.scene.json` has Player
  (`player`, Script `player-script`) and Fern Ledge (`platform-2`).
  `Assets/player.lua` declares `jump_height`. The scene does not
  override it. The Inspector and MCP can set that instance property.
- The three courses each have ten linked instances of `coin-prefab`.
  `Assets/Coin.prefab` has a Coin Mesh with renderer `coin-renderer`,
  material `gold-coin` and a white tint multiplier. Edit the shared
  tint through the existing prefab controls. The sample's bonus coin
  behavior and score rules stay as authored.
- `.rot-project.json` starts at the title and lists three courses.
  The saved first-course check has 268 inputs and asserts that reaching
  the flag opens the results canvas.

## Do

1. Copy Canopy Crossing and replay its saved first-course check on
   current main. Record the original jump value, landing, Coin tint
   and saved build list. Use the current editor and matching Linux player.
2. Ask an approved docked app to raise the Level 1 jump slightly and
   make Fern Ledge easier to see with a local light. Keep the existing
   control bindings, route geometry and progression. Save through Rot.
   Ask for one amber tint change on the shared route Coin. Verify the
   change in the prefab and across the three course scenes using the
   ordinary native or MCP prefab read path.
3. With AI disabled, inspect the jump and landing in the editor and
   open a sibling course to check a linked Coin. Refresh the saved
   check's identity and repeat the original first-course inputs. If
   the adjustment breaks the route, tune it and report what changed.
4. Build the saved project and relocate the Linux output. Verify the
   title and all three course IDs, the applied coin tint across the
   courses and the first course's updated flag replay. Record where
   the app needed a creator and the first reproducible friction.

## Done when

- The edited course has a playable higher jump and a distinct local
  landing light. A fresh reader sees the saved values and the original
  Lua, controls, geometry and build order survive.
- Every course refers to the same updated Coin prefab and the authored
  coin behavior survives. Verify at least one sibling through its
  normal editor path and check all three in the built data.
- The first-course flag check passes in the editor and relocated
  build. The app-scoped native and deterministic evidence is recorded
  with the usual change gate.

## Not now

New courses, imported art, new runtime systems or physical platform tests.

Sample: a disposable copy of `examples/rot-platformer`.
