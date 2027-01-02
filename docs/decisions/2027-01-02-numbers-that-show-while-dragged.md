# Component numbers that show while they are dragged

Decided by the agent in P5B-326, not by the user. The brief decided that the
preview is never saved, put in Undo or given to an AI app, that Play takes a
value on release, and that a movement over 16 ms draws on release.

- **The Inspector draws on a draft that is thrown away.** While something is
  dragged, the number field writes its unfinished value into a copy of the
  edited object. The editor draws the scene from that copy and then puts the
  saved one back. So code that adjusts a second field after a number runs on
  every movement, always from the saved values, and reaches the scene once,
  on release.
- **Only fields of the Inspector itself show live.** Windows and menus over
  it draw on other layers and keep their numbers until release. So do the
  keys of a clip, a Timeline and a curve, which hold their own state while
  dragged.
- **The frame that starts a drag shows nothing yet.** A press also ends
  typing in another field, and that text has to reach the scene. The value
  shows from the next frame on.
- **Overlays made from the saved scene stay as they are.** Walkable Ground
  and script gizmos take a pass or a bake, so they follow on release rather
  than disappear.
- **Two slow movements in a row end the live picture for that drag.** One
  slow movement can be chance. After two, the view shows the saved value
  again until release. The next drag tries afresh.
- **An open clip or Timeline preview keeps the view.** A number dragged
  under it shows on release, because the preview has its own poses.
- **A drag holds off what an unfinished Transform drag holds off.** Play,
  AI edits and captures wait for the release. An edit that arrives anyway, a
  new selection or a lost window focus puts the number back.
- **Numbers shared by several objects are dragged by their label.** Light,
  collider, audio and game UI numbers could only be typed for several
  objects. They now have the label drag that shared Transform fields have.

## Which decal a click selects

- **The order is the one the decals are drawn in**: Sorting Layer and Order,
  then the nearer to the eye, then the later in the scene. The Scene view and
  `viewport_capture_pick` share one function.
- **A decal counts where it can be seen.** The pick works out the opacity as
  the decal's shader does, from the Color, the Fade, the turn of the surface
  and the texture. Below 2 percent the click goes to the decal or surface
  underneath.
- **The texture is read at full size from memory.** The editor keeps imported
  Base Color textures uncompressed, so this costs four texels for each decal
  under the pointer. A texture that cannot be read counts as opaque.
- **The icon is for every enabled decal**, as for lights, and has its own
  entry in Scene Icons. It sits at the middle of the box, and takes a click
  before the surface behind it, as the other icons do.
