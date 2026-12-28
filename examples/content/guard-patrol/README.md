# Guard Patrol

Open [Guard Patrol](guard-patrol.scene.json) and press **Play**. The
orange guard walks between the green posts. After about seven seconds,
the blue visitor approaches the other side of the stone wall. The guard
follows it around the wall and returns to patrol when the visitor leaves.

Select **Guard** to inspect the three states under **AI Controller**.
Each patrol state checks **Target Within** before **Arrived**. Pursuit
starts within 7.8 units and ends outside 9 units. Select **Play Values**
to watch **Current State** during the run.

The **Visitor Route** object's Timeline moves the visitor. Copy the
folder to make changes or build a standalone game from either scene.

## The same guard with a Behavior Tree

Open [Guard Patrol Tree](guard-patrol-tree.scene.json) and press
**Play**. The guard has a **Behavior Tree** instead of an AI Controller.
Its first branch, **Can See** then **Move To**, chases the visitor when
the visitor is within 12 units and no wall is in the way. Its second
branch walks to the north post, waits a second, walks to the south post
and waits again. At about seven seconds the visitor steps out south of
the wall and the guard chases it. At ten seconds the visitor goes behind
the wall; the guard loses sight of it and goes back to its posts.

The patrol branch ends with a **Script Task** that calls `count_round` in
[Rounds.lua](Assets/Rounds.lua), which adds one to the **rounds** key
each time the guard has visited both posts.

Select **Guard** and **Play Values** to watch **Running Node** and the
**target** and **rounds** keys. Choose **Edit Graph…** on the Behavior
Tree card to see the tree as a graph; in Play the running node is lit.
The scene's saved Play Check,
[guard-patrol-tree.scene.play-check.json](guard-patrol-tree.scene.play-check.json),
checks where the guard is after twelve seconds.
