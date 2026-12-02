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
folder to make changes or build a standalone game from the scene.
