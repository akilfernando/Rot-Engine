# The Tutorials panel

Decided by the agent in P5B-315, not by the user.

- **A dock of its own, under the Hierarchy.** Other optional panels open as a
  tab beside Assets and Console. A tutorial's steps use the Hierarchy, the
  Inspector, Assets and Game, and a tab would be hidden by one of them. The
  panel can be moved like any other.
- **A step is looked at only while the panel is drawn.** A step nobody sees
  does not go by, and a closed panel costs nothing. What was done while the
  panel was hidden waits for Next when it is back. The one exception is the
  docked Game, maximized in Play: it covers the panel just when the cube walks.
- **Project Settings has a Close Settings button** below its pages. It does
  what the cross in the title bar does, and is what the walk step outlines
  while the window is open.
- **What was done before does not run past.** A step that was done when it was
  shown waits for Next. What another scene holds, or what assets bring as they
  load, counts as done before.
- **A missing object keeps its step.** Undo of a deletion puts it right, and
  Back leads to the step that finds an object.
- **A tutorial belongs to the scene it was started in.** Two Basic 3D scenes
  give their cubes the same ID, so an ID alone does not say which cube is
  meant. The place keeps the scene's file name. In another scene the step
  waits, nothing is outlined, and **Return to Scene** opens the first one as
  File → Open does, or turns to it if it is open beside. A scene that is gone,
  or renamed outside, leaves **Start Again**. So does a place that was saved
  before the scene was kept: the open scene is never taken for it.
- **The first step keeps to the object it found** while the scene has it, under
  its present name. After a deletion it goes by the template's name again.
- **An Input Action that exists is edited.** Its ID cannot be given a second
  time, so the step names **Edit** under that action and outlines it there, and
  says how to make it an Axis. Scrolled out of view it has no outline, but
  Show Me still goes to it.
- **The form of an Input Action leads key by key.** It goes from Stable ID to
  the kind, the negative and the positive key, and to Apply Action only when
  all are there. A key on the wrong side is removed first, as the lists do not
  offer it twice. Keys the action had before stay, unless it is full. Enter in
  a text field still submits the form, as everywhere.
- **An edited walk script still counts**, as long as it reads `move_x` and
  `move_z` the way the starter does.
- **Controls are marked where they are drawn.** Only those on the shown step's
  way are kept, for one frame. The test-only `remember_test_field` stays as it
  is: it keeps an ID for good and knows no rectangle.
- **The outline follows the way.** It is on the tab of a panel behind another,
  then on the object to select, then on the last control in sight. It is wider
  than the focus ring and outside the control, so the two can be told apart.
- **Only a control that can be used is outlined.** One that is disabled or
  behind a dialog is passed over. Of several numbers, the outline is on the
  first that is not right yet.
- **The list of components opens at the choice.** It is scrolled there once,
  when it opens, so the creator can scroll on.
- **Show Me unlocks the Inspector** when it is locked to something else than
  the step's object. Until then the padlock is outlined, and no control inside
  the panel.
- **The keys are the ones the text names.** Others would pass the step and fail
  in Play, so an axis needs A and D, or W and S. Further keys do no harm.
- **An edit in Play is no Stop.** Play restarts by itself, and the stop step
  waits until no restart and no Stop is on its way.
- **The first step asks for every object by name**, so a scene without Ground
  says so at once and not at the seventh step.
- **The script step names the script that was found**, as Choose Script lists
  it, and outlines it there. Adding another walk script also counts. Without
  the script the step leads back to creating one.
- **Project Settings has its own Show Me** during a step that uses the window,
  as the panel behind it takes no input.
- **The places give way to other preferences.** The file keeps its limits, and
  the oldest places are left out when it is saved. The open editor still knows
  them.
- **Show Me focuses, it does not press.** It opens the panel, reveals the
  object's row or focuses the control; Enter is left to the creator.
- **Start the Tutorial follows the scene it was asked for.** The choice is kept
  with the project until that opens, passes to it in memory, and is used once.
  Cancel drops it. Neither the project nor the saved preferences hold it.
- **A scene without the named object says so** and offers New Project in the
  hub that File → Open Project… shows, so **Back to Editor** and the question
  about unsaved changes stay as they are.
- **Button Counter opens as its page on GitHub.** An installed editor cannot
  rely on a copy of the sample that the creator may change.
