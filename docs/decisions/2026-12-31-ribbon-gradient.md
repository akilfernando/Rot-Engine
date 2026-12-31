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

# Points a width curve and a gradient add

- **Where.** A ribbon is drawn with a point of its own at each key and stop,
  just before a Step's jump (a thousandth of the length), and at up to seven
  places in each eased stretch. A straight stretch needs none.
- **Cap.** At most 256 added points a ribbon. Keys, jumps and stops always fit;
  a curve with very many eased stretches gets fewer points in each.
- **What stays.** Added points do not bend the ribbon at its corners, move the
  point it is sorted by, or count in a script's `point_count`.
- **Switching on.** A new curve or gradient starts from the two widths or
  colours, so the ribbon looks the same. A curve multiplies Start Width, so a
  ribbon that starts at width 0 takes End Width there and a curve from 0 to 1.

# A ribbon's texture

- **Edges.** The texture's alpha replaces the soft edge. Its top is on the left
  of a path seen from the camera, and filtering never mixes top and bottom.
- **Scroll.** A positive value moves the texture from a line's first point to
  its last, and from a trail's object to its tail. A stretched texture that
  scrolls repeats, or it would leave the ribbon empty. Changing Scroll in Play
  goes on from where the texture is.
- **Trails.** A tiled texture is counted from where the trail began, so it
  stays with the ground. Clearing a trail starts the count again.
- **Not loaded.** A ribbon whose texture is missing is drawn plain, with soft
  edges, and is not left out.
- **Data.** Only textured ribbons carry a texture position, four bytes a point
  in a buffer of its own. The 48-byte points of other ribbons and of particle
  trails are as before.
