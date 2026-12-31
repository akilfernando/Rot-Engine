# Gradient stops and their Inspector field

Chosen by the agent for P5B-311 on 2026-12-31; the user can change any of it.

- **Shape.** A gradient holds colour stops and alpha stops in two lists, as
  Unity's does. A list that is plain white or fully opaque is not saved, so a
  gradient that only fades names its alpha stops alone.
- **Order.** A dragged stop stays between its neighbours, a thousandth away at
  least. It does not swap places with them, as keys in the curve field do not.
- **One Undo step a drag.** Dragging a stop, and dragging in the colour picker
  of a stop, write once on release. Escape during the drag cancels it.
- **Keys.** With the bar focused, Left and Right choose a stop, Up and Down
  choose the alpha or the colour row, and Delete removes the stop. A stop is
  moved by typing its Location.
