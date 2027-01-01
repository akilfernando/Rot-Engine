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

## Undo, resampling and edges

**Undo holds at most 256 MB of terrain files in a scene.** A step shares one
of its two files with the step before. Past the limit the oldest terrain
steps lose their files but stay in the list, as other places count its
entries. Undo stops there with the reason. Taking such steps out without a
word would have left a gap that nobody could explain.

**A new footprint stretches the ground**, as in Unity, and every place keeps
its height in units. Finer samples lie on the triangles drawn before, so they
add no new shape. A Height below the highest ground is refused, not cut off.

**A new neighbor** starts with the slope of the shared edge, which levels out
over 32 samples, and carries the edge's paint all the way.

**Match Edges takes every neighbor at once.** The change fades over 32
samples, or half the terrain if that is less. The whole shared edge must line
up. Two neighbors must agree at a corner, as only the selected terrain
changes.

**One side can be matched alone.** Four terrains that all differ at their
shared corner would each be refused, and the two that differ stand diagonally,
so they cannot be matched to each other. A side at a time brings them together
in turn. Changing the neighbors as well would touch files that the creator did
not select.

**At a corner only one sample is a compromise.** Heights, paint and slope meet
along both edges. One sample in from both, two neighbors may ask for two
heights; the one along X gets its way, and the difference fades with the angle
around the corner. Edges that meet but for that sample count as matched, so a
second Match Edges changes nothing.

**A neighbor is a terrain that stands there.** Match Edges looks at where
enabled terrain objects stand, in this scene and in those open beside it, not
at a stored link. More than half of the shorter edge must be shared, within
one and a half samples. Such a terrain that is off by more than a fiftieth of
a sample, turned, scaled or showing the same file is named with the reason.

**Terrain Settings stays open** after Apply, as the next step is often a
neighbor or a match. It shares its place with Shape Terrain and Sculpt
Terrain, and only one of the three is open.

## Release timings

Taken in release on the development laptop on 2027-01-01, on terrain of 513 by
513 samples. Other work ran on it at the same time, with a load of 10 to 17, so
a quiet machine should be faster.

| What | Median | Worst |
| --- | --- | --- |
| Choose the steps for one view | 0.031 ms | 0.059 ms |
| Write its triangles, after a change of step | 0.88 ms | not taken |
| Work out what each step loses, once for each mesh, on a worker | 79 ms | one run |
| Start Play with the terrain as a Mesh Collider | 1,133 ms | 1,371 ms |
| First tick with a navigation grid of 512 by 512 cells | 346 ms | 359 ms |
| Later ticks | 0.017 ms | not taken |

Painted hills seen by someone in their middle draw 125,280 of 524,288
triangles, 23.9%.

A stamp is the editor's CPU work from the pointer to the mesh it hands to the
view, with a brush of radius 32. The upload is not in it. The limit of 33 ms is
for the next stamps of a stroke; the first one after taking up the brush makes
the whole mesh.

| Brush | First, median | Next, median | Next, worst |
| --- | --- | --- | --- |
| Raise | 35.5 ms | 9.3 ms | 13.9 ms |
| Lower | 36.1 ms | 8.7 ms | 10.8 ms |
| Smooth | 38.5 ms | 8.1 ms | 26.1 ms |
| Flatten | 36.0 ms | 9.1 ms | 15.9 ms |
| Paint | 41.6 ms | 6.4 ms | 18.2 ms |
| Hole | 57.0 ms | 14.2 ms | 28.8 ms |
| Noise | 54.3 ms | 12.4 ms | 21.0 ms |
| Stamp | 51.7 ms | 25.3 ms | 51.2 ms |
| Erode | 57.2 ms | 20.5 ms | 27.7 ms |

Every brush is within the limit at its median. Stamp was over it in 37 of its
100 next stamps, all from dragging one picture to a radius of about 200.
