# Play tests in Lua

Date: 2026-12-30. By the agent building P5B-310, where the brief left a
choice open. The user has not reviewed these.

- **A test sees committed ticks only.** It runs between two ticks of the
  game, never inside one, and has a Lua state of its own.
- **A wait is whole ticks.** `t:wait(seconds)` rounds up and takes at least
  one tick, so a loop of waits always moves the game on.
  `t:wait_ticks` needs 1 or more.
- **`t:tap` does not wait.** It presses the button for the next tick and
  releases it in the one after. A tap of a held button is an error, as the
  game would see no press.
- **The function of `t:wait_until` cannot wait.** It would pass its own time
  limit, and each look must see one tick. `t:wait_until` itself cannot run
  inside `pcall`, also when it would not have to wait.
- **A test that is done after its 60 seconds does not pass.** When a wait goes
  over the time, the row names that wait.
- **A wait in a paused game fails.** After `host.ui.pause(true)` the game is not
  stepped, as in Play, and a test has no way to use the menu that would go on.
  The tick that pauses is a whole one. A scene the game asked for still loads
  and `host.ui.quit()` still quits. `host.ui.start()` waits for the end of the
  pause, so it does not go on in a test.
- **`t:expect_equal` compares numbers as Lua's `==` does**, so two large whole
  numbers that differ by one are not equal.
- **`scene` is the file's name as written**, with any spaces around it.
- **A language table that cannot be read is a warning**, once for a run, and
  the tests go on without it, as Play does.
- **A failure cannot be caught.** `pcall` in a test catches ordinary Lua
  errors, not a failed check or a wrong call of `t`.
- **Limits are per part.** The code between two waits has the instructions
  one editor script run has. 36,000 ticks and 60 seconds hold for the test.
- **One bad entry in a file's `tests`** is reported by itself; the other
  tests of the file still run.
- **`position` is the world position**, in a table of three numbers.
- **`text` is what the player sees**: the shown language's string with its
  values and prompts filled in, also on a Canvas that is off. For an Input
  Field it is what the field holds.
- **`t:object(name)` takes the whole name and no ID.** `nil` means there is
  none. An object kept after it was removed is an error when it is used; to
  ask whether it is gone, call `t:object` again.
- **`state(field)` reads declared state fields**, as a Play Check does. Values
  a script keeps in its own locals cannot be read; Game Variables can.
- **`get` gives `nil`** where the object lacks the component or its kind lacks
  the field, such as the width of a point light. An unknown name is an error.
- **A change of scene follows Play.** It happens at the end of the tick that
  asked for it. A load asked for while a scene starts takes one tick, in which
  neither scene is stepped. The scene a test starts in is the captured one
  each time the game returns to it.
- **What the test holds is let go at a change of scene**, as Play ignores a
  held control until it is pressed again. A press the game has not seen yet,
  before a load at the start, reaches the new scene.
- **A load refused because of kept objects** does not end the test, as the
  game goes on in Play too. The reason is added to the test's output.
- **A scene file that cannot be loaded ends the test**, and so does a script
  error in `on_disable` or `on_destroy` when a scene closes or the game quits.
  Play only logs the latter. When the test itself ends, the game is dropped
  without running them.
- **The Start Button of Project Settings is followed**, in the scene it works
  in. The press takes a tick, in which neither scene is stepped, and kept
  objects stay behind, as in Play. A route that cannot be used is an error
  only when it is taken. `host.ui.start()` and `host.ui.quit()` do what they
  do in a built game.
- **A Play Check does not bring the clips of kept objects along**, though a
  play test and Play do. Changing it would change the result of saved checks.
- **An error in a kept script** names the file, line and scene the script
  came from.
- **After Quit** `t:scene()` is `nil` and waits still count ticks, so a test
  can check that the game quit. Reading the game or pressing an action is an
  error; releasing one is not.
- **Run All reads `Tests/*.lua`**, not folders inside it, up to 256 files of
  256 KiB each. More files, a file that cannot be read, an entry that is no
  test and a file without tests each fail the run, so a mistake is not taken
  for a pass.
- **With `--scene`**, a file that cannot be read is a warning: it does not say
  which scene it belongs to.
- **Tests do not follow this computer's language or time zone.** They start in
  the project's default language, and local time is UTC.
- **`--json` counts tests apart**, in `summary.tests`, only when the project
  has tests. The other counts stay those of the Play Checks. The text report
  and the exit code count both.
- **Tests use the Default configuration's Scenes in Build**, as the guide
  promises for Play Checks and `--test`, whichever one is chosen.
- **Create → Play Test asks for nothing.** It writes `Tests/play-test.lua`, or
  the next free number, for the open scene, and never replaces a file. A
  Console row opens it. It is in the Assets menu, not in a folder's own menu,
  as the file does not go into a folder of Assets.
