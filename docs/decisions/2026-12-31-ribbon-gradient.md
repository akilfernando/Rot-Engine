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
  colours, so the ribbon looks the same.
- **Widths stay.** Switching the curve on or off never writes Start Width or End
  Width. A curve multiplies Start Width, so it cannot follow widths that start
  at 0 or grow more than 1000 times. The Inspector then says why.

# A ribbon's texture

- **Edges.** The texture's alpha replaces the soft edge. Its top is on the left
  of a path seen from the camera, and filtering never mixes top and bottom. A
  texture that repeats blends from one copy to the next, whatever its **Edges**
  setting, and keeps its **Filter**.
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

# A ribbon's shape

- **Loop.** The way back from the last point to the first is part of the
  length, so widths, colours, a curve and a gradient run over it and meet at
  the first point. Give both ends the same look for a loop without a step.
- **Corners of a loop.** Each lies halfway between the way in and the way out
  as the camera sees them. Both stretches at a corner get the same line across
  it, so the edges keep their sides and the texture meets itself unmirrored in
  any view. Seen from the front this is the same as halfway in space. An open
  line still folds where it turns back sharply, as before.
- **Tight loops.** Where a loop is too small for its width, or is seen from the
  side, the shader ends an edge where the lines across the two corners of its
  stretch meet in that view, perspective included. The loop is filled up to
  there, and no stretch covers itself. Two cases are left: a corner that turns
  straight back as seen, to within about 0.02 degrees, and a flat loop seen
  exactly edge-on. This was checked with a numerical model of the shader.
- **Texture in tight loops.** Where the edge of a stretch ends in one point, one
  of its two triangles is gone, and texture positions carried by the corners no
  longer match the next stretch. The shader works them out at each pixel from
  the distances to the lines across both ends. Ending the edge 0.1 to 20
  percent short of the point was tried in the model and did not match. The
  two ends of a stretch also reach that point at different heights of the
  texture, and through a near camera at different depths. So where an edge is
  cut short, the shader measures the place across from the whole edge opposite,
  which keeps the texture's edge on the ribbon's. Other stretches keep the place
  their corners carry.
- **Loop on a line that stays open.** It changes nothing of how it is drawn, and
  End Cap can be set. The Inspector judges by the saved points.
- **Copies in a loop.** A tiled texture shows a whole number of copies, the
  nearest to Tile Length, so that it meets itself. A line of two places, or one
  that only goes there and back, stays open.
- **Round ends.** Eight added points a side make a half circle past the end, as
  wide as the ribbon there. It lies along the ribbon's direction, so it looks
  shorter where the ribbon points towards the camera, as the ribbon does. An
  end without width has none, and neither has a loop.
- **Texture on round ends.** A tiled one goes on at the same size. A stretched
  one covers the ribbon with its ends.

# What scripts change on a ribbon

- **Kept like Emitting.** The width scale, colour and texture offset last for
  the rest of Play and an edit to the component resets them. The brief says
  "saved as `emitting` is", and `host.save.objects` does not hold `emitting`,
  so it does not hold these either. A script sets them again in `on_load`.
- **Width.** The scale also applies to round ends, which stay round, and leaves
  out no points, however large it is.
- **Offset.** It adds to Scroll and goes the same way. A stretched texture
  repeats while it is moved.

# What ribbons cost

Measured by the lead on 2027-01-01 in release builds, with no other build
running (load 1 to 4, Intel Core Ultra 9 275HX). It is the tick on the CPU,
without drawing. Old is main at `a41f80a8c` with `plain_ribbons_timing` pasted
in, new is `38f3cb9d0`. Each ran four times, in turn; the median tick of each
run:

| `plain_ribbons_timing` | Old | New |
| --- | --- | --- |
| 256 plain lines of 256 points | 1.60, 1.67, 1.91, 1.95 ms | 1.59, 1.74, 2.01, 2.22 ms |
| 256 plain trails, 15,616 points | 0.49, 0.56, 0.58, 0.63 ms | 0.47, 0.53, 0.57, 0.65 ms |

The runs differ among themselves by more than old and new do, so no added cost
shows for plain ribbons.

| `full_ribbons_timing`, 256 lines of 256 points | Points drawn | Median tick |
| --- | --- | --- |
| Plain | 65,536 | 1.5 to 1.8 ms |
| Every option | 72,448 | 3.9 to 4.6 ms |
| Every option, looped | 68,608 | 4.4 to 4.6 ms |

The code after `38f3cb9d0` was not timed. What keeps the edges of tight loops
apart runs in the shader and not in this tick.

**Timing still open.** These figures do not stand for the code as it is now. The
revision to time is the repair after `1e60608a7`, "P5B-311 Keep a loop's texture
to its edges up close". Its figures, taken in quiet hours, go here; until then
the row in [follow-ups.csv](../follow-ups.csv) stays open.
