# No message ends the game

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
| Owner, hide | None of their own; they change who may send the above | |
| Input, answer | None found; P5B-295 closed them | |
| Scene | None found by reading; a game without the scene leaves the session and plays on alone | |

## Places

- One check, `net_reach.rs`, serves Net Sync and Host Decides. It asks the parts the tick resolves (colliders, lights, what an orbit camera looks at) with the tick's own functions.
- A pose is checked on arrival against where every object is going. One that fails counts as lost, so the object neither freezes nor snaps.
- That is not enough, as a parent can move later. When the tick's own resolve fails, objects other games placed go back: to the newest pose, to where they were, then to the scene's place. The nearest object that helps goes first. If nothing helps, the original error stands: it is the game's own.
- An object nobody has moved for two seconds makes way when it is what holds a parent back. Otherwise one left at the edge would hold it for good.
- The second check runs only after a failure, so it costs nothing otherwise. What is below each object is found once for each population.
- Outside a session, and in one nobody else ever joined, a body that leaves the world is still an error.

## Scripts

- In the editor a handler that fails stops Play. The author is there to see it, and it is a fault in the game.
- In a built game or a server, ending it would let one player end everybody's game. The error is logged once for each player and kind. After the messages, the tick has its whole instruction budget again.
- Only code that runs for the message is treated this way. `on_update` failing over a shared value's type still ends the game: going on would skip that script's work every tick with nobody told why.
- Windows the editor opens for its other players stop as Play does.

## Left as limits

A script that adds to the place of an object a player left near the end of the world can still step out of it. The rows are in [follow-ups](../follow-ups.csv).
