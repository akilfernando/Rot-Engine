# What a message can and cannot do to a game

Built 2026-12-30 for P5B-296. These are the implementer's choices, open to change. The protocol is unchanged.

| Message | What could end the tick | Now |
| --- | --- | --- |
| Pose, show | A collider, light or orbit camera target below the object left the world; a sphere below an uneven scale; two poses that fail only together; a parent moved later | Left out on arrival, or taken back when the tick resolves |
| Pose velocity | A body handed back, or one it hit, left the world | Stops where it was |
| Spawn | The same causes, for the prefab | Left out; the rest of the tick's spawns stay |
| Pose or animation, with a despawn | Rows of the old object list were used on the new one: a panic, or the wrong object moved. Honest games could meet it | Rows are renumbered |
| Animation | A speed that crosses more than 4,096 markers a tick, also after control came back; Root Motion at that speed or past the end of the world | Its markers are counted apart and left out past 1,024; the move is left out |
| Animation clock | It ran past the limit here and was sent on, so every other game left the session | It is held to the limit when sent |
| Value | It came in the same tick as its object, or for one that was left out: the object could not be handed to `net_value`. Honest games met it | It is told a tick later, or not at all |
| Value, message, object message, join, leave | The game's own handler failed | See Scripts |
| Owner, hide, input, answer, scene | None found of their own | |

## Places

- One check, `net_reach.rs`, serves Net Sync and Host Decides. It asks the parts the tick resolves (colliders, lights, what an orbit camera looks at) with the tick's own functions.
- A pose is checked on arrival against where every object is going. One that fails counts as lost. A parent can move later: when the tick's own resolve fails, objects other games placed go back: to the newest pose, to where they were, then to the scene's place. The nearest object that helps goes first. If nothing helps, the original error stands: it is the game's own.
- An object nobody has moved for two seconds makes way, but only when that gets a pose accepted. Otherwise one left at the edge would hold its parent for good.
- The second check runs only after a failure. Outside a session a body that leaves the world is still an error.

## Scripts

- In the editor a handler that fails stops Play. The author is there to see it, and it is a fault in the game.
- In a built game or a server, ending it would let one player end everybody's game. The error is logged once for each script and event, and the other listeners still run. A coroutine that a handler started is treated the same.
- Messages and values share one tick's instructions, given back right after them. Past that the tick's rest is dropped. Joins, leaves and scenes are always told, each listener with its own.
- Only code that runs for the message is treated this way. `on_update` failing over a shared value's type still ends the game: going on would skip that script's work every tick with nobody told why.
- Warnings have room for 64 and one more every 10 seconds, so a player who joins again and again neither floods the log nor silences it.

## Limits

- `net_share.rs` counts each limit of a tick apart for the game's own code, for messages, and for joins, leaves and scenes. Each has the whole limit, so nothing that worked before fails. A smaller share would have broken honest games.
- What lasts is counted apart too: spawns, values, coroutines, listeners and the 100,000 objects and components scripts make. A value stays with whoever added its key, and an added component with whoever it was added for.
- Players together have 1,024 spawns, and 32 values on an object. A share of the spawns for each of 32 would leave 32, too few for projectiles, so one player can use up the others' but never the host's. What is refused for that reason is taken back from its sender, who stays. Until that player has answered a later ping, the host also sends back what it accepts for a refused key, so that all games end with the same value.
- A game may so hold 3,072 network spawns where it held 2,048, and 64 values on an object where it held 16.

Left open: scripts on objects a player spawned count as the game's own each tick, and their faults end it. What handlers keep in other ways, such as globals, has the old shared limits. The rows are in [follow-ups](../follow-ups.csv).
