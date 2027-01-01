# The Tutorials panel

Decided by the agent in P5B-315, not by the user.

- **A dock of its own, under the Hierarchy.** Other optional panels open as a
  tab beside Assets and Console. A tutorial's steps use the Hierarchy, the
  Inspector, Assets and Game, and a tab would be hidden by one of them. The
  panel can be moved like any other.
- **A step is looked at only while the panel is drawn.** A step nobody sees
  does not go by, and a closed panel costs nothing.
- **What was done before does not run past.** A step that was done when it was
  shown waits for Next. What another scene holds, or what assets bring as they
  load, counts as done before.
- **A missing object keeps its step.** Undo of a deletion puts it right, and
  Back leads to the step that finds an object.
- **An edited walk script still counts**, as long as it reads `move_x` and
  `move_z` the way the starter does.
