# Terrain in chunks with steps of detail

Package P5B-314. The brief sets the chunks, the steps and the limit of one
pixel. The rest are the building agent's choices, not the user's.

**Paint counts by the width of what is lost.** Each sample a coarser step
leaves out is wrong by some share, from 0 to 1. Added up across a drawn
square, times the distance between samples, that is a width of ground that
looks entirely wrong. It must stay under a pixel. A path one sample wide
therefore stays for as long as it is a pixel wide, whichever way it runs, and
soft paint still gets coarser with distance. A rule that kept every painted
chunk in full would have kept most terrains in full.

**The light counts the same way.** The normals of the samples left out are
compared too. Ripples too low to move a pixel can still shade the ground, and
would vanish from it at a distance.

**The limit is a promise, so the choice is careful.** It takes the nearest
point of a chunk, the edge of the picture and the worst neighbors. The ground
is usually off by much less than a pixel.

**Rough ground stays in full.** Shape Terrain's default noise has hills down
to two samples wide. Seen from the ground such a terrain has nothing to leave
out within its own size. LOD Bias below 1 allows more.

**Ground behind the camera** is as coarse as ground at that distance may be
anywhere on screen, so its shadows into the view are as fine as they need.

**One index buffer for each terrain in each view.** The chunks stand in it
one after the other, so a pass draws a few ranges. It is written again when a
chunk changes step. Fixed patterns with a base vertex would need no writing,
but a draw for every chunk in every pass, shadows included.

**Shadows use the camera's steps** and skip the chunks a light does not see.
Chunks behind the camera stay in them.

**In full as before** are terrains with a Mesh LOD list, in a Foliage group,
that blend, or whose material moves its vertices: a coarse ground would move
other points. Pictures baked for reflections show every step at 1. So does a
terrain whose steps are not worked out yet, which takes a worker a moment. A
stroke makes a new mesh with every stamp, so ground is in full while it is
being shaped. A Render Sequence waits for the worker.

**A stamp works out only the rows it touched.** The mesh of the last stamp is
brought up to the ground, with one more row on each side for the light, and is
the same to the last bit as one made from nothing. The other way the brief
offers, coarser ground while the brush is held, would show less just where the
creator looks. The first stamp after picking up the brush still makes the whole
mesh.
