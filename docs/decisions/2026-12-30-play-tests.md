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
