# Terrain in chunks with steps of detail

Package P5B-314. The brief sets the chunks, the steps and the limit of one
pixel. The rest are the building agent's choices, not the user's.

**Paint counts by the width of what is lost.** Each sample a coarser step
leaves out is wrong by some share, from 0 to 1. Added up across a drawn
square, times the distance between samples, that is a length of ground that
looks entirely wrong, one along X and one along Z. Both must stay under a
pixel. A path one sample wide therefore stays for as long as it is a pixel
wide, whichever way it runs, and soft paint still gets coarser with distance.
A rule that kept every painted chunk in full would have kept most terrains in
full.

At first only the shorter of the two lengths counted, as a path is as wide as
it is across. The lead found on 2027-01-01 that this loses paint where a
sample is many pixels one way and a part of one the other. Counting both keeps
paths somewhat longer than they need: painted hills seen from their middle
went from 23.9% to 28.4% of their triangles, and Long Valley from its first
camera from 26.2% to 30.7%. The brief asks for under a third.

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

**Only a terrain is a terrain.** A mesh made from a `.terrain` file says so,
and the mark goes with it through the import cache, a brush stroke and the
cooked file of a build. The outline of a selected collider asks for it too. At
first any mesh laid out as a grid with an even texture was taken for one. An
imported grid with colors of its own, such as a panel cut out by their alpha,
could then lose them far away and in its thumbnail, and the outline of its
collider could miss a hole. A terrain that was cached or cooked without the
mark is made again. A game built before has to be built again to draw its
terrains in steps.

**In full as before** are terrains with a Mesh LOD list, in a Foliage group,
with baked light, that blend, or whose material moves its vertices: a coarse
ground would move other points, and leave out points that hold baked light.
Pictures baked for reflections show every step at 1. So does a terrain whose
steps are not worked out yet, which takes a worker a moment. A stroke makes a
new mesh with every stamp, so ground is in full while it is being shaped. A
Render Sequence waits for the worker.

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
its height in units. A Height below the highest ground is refused, not cut
off.

**Samples only change in ways that keep the shape** (the lead, 2027-01-01).
Both numbers of squares grow by the same whole factor. Then every old sample
stays one, and the new ones lie on the triangles drawn before. The worker
checks this on the file it is about to change, for the window and for MCP.

**A new neighbor** starts with the slope of the shared edge, which levels out
over 32 samples, and carries the edge's paint all the way.

**The first row in from an edge is needed, not hoped for.** Without it the
light changes at the join. If it would lie above Height or below 0, Add
Neighbor and Match Edges are refused before anything is written, and the
reason names the Height to set or what else helps. Two steps of a file's
65,535 are let pass, as rounding alone can ask for them. Beside a corner that
two neighbors share, the compromise below still holds, and further in the
slope may flatten at the limit.

**Match Edges takes every neighbor at once.** The change fades over 32
samples, or half the terrain if that is less. The whole shared edge must line
up. Two neighbors must agree at a corner, in height and in paint, as only the
selected terrain changes. Heights may be two of a file's steps apart, as
another Height can round them that far. Paint is copied as it is, so it must
be equal. Four samples from an edge to the opposite one are enough: each edge
needs the two rows that a match is made of.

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
one and a half samples, counted the way the side faces, as samples may be
further apart along Z than along X. A terrain that near to two sides stands at
the nearest. One that is off by more than a millimetre in the world, turned,
scaled or showing the same file is named with the reason, and nothing is
matched. At first a fiftieth of a sample was let pass. On flat ground of 512
metres with few samples that is metres, and Match Edges called them met. A
millimetre is about what 32-bit positions round away some thousand units from
the origin.

**Terrain Settings stays open** after Apply, as the next step is often a
neighbor or a match. It shares its place with Shape Terrain and Sculpt
Terrain, and only one of the three is open.

## Hosted checks

GitHub's run 53151132609 at commit 151fe06ca passed on Linux. On Windows the
Agent prefab check ran out of time waiting for **Open Prefab**, under the
workflow from before the user's decision "Linux first, and proof before
breadth" (`2027-01-01-linux-first.md`). Why is not known. It counts as not
verified on Windows: nothing shows that the terrain work caused it, nor that
it is harmless. By that decision it does not hold up this package.

## Release timings

Taken in release by the lead at commit 185e64d0e, and recorded on 2027-01-01,
on terrain of 513 by 513 samples. The computer, with an Intel Core Ultra 9
275HX, was quiet: no build ran and the load was 2 to 4. Two runs agree within
about 10%. The rows marked with a star come from a busier run.

| What | Time |
| --- | --- |
| Read a terrain file and make its mesh | 49 ms |
| Work out what each step loses, once for each mesh, on a worker * | about 70 ms |
| Choose the steps for one view * | under 0.1 ms |
| Write its triangles, after a change of step * | 0.6 ms |
| Start Play with the terrain as a Mesh Collider | 618 to 630 ms |
| First tick with a navigation grid of 512 by 512 cells | 185 ms |
| Later ticks | 0.01 ms |

Painted hills seen by someone in their middle draw 28.4% of their 524,288
triangles since both lengths of lost paint count. These timings are from
before that, when it was 23.9%.

**Stamps.** A stamp is the editor's CPU work from the pointer to the mesh it
hands to the view, with a brush of radius 32. The upload is not in it.

| Stamp | Median | Over 33 ms |
| --- | --- | --- |
| First of a stroke, every brush | 40 to 50 ms | 5 of 5 |
| Next ones, every brush but Stamp | 5 to 17 ms | 0 of 100 |
| Next ones, Stamp | 21.5 ms, worst 41 ms | 15 to 17 of 100 |

The limit of 33 ms is for the next stamps, which work out only the rows they
touch. The first one after taking up a brush makes the whole mesh, which takes
41 ms by itself. The Stamp brush is over the limit when its one picture is
dragged very large, here to a radius of about 200: it then touches most rows.

**The outline of a selected terrain** shows its border and every 32nd row and
column of a terrain of this size, at most 17 lines each way, in pieces that
follow the heights. Every sample edge made 1.2 million lines and a frame of
about 800 ms in the editor window. Now it is 2,432 shapes: 1.0 ms a frame on
the CPU and 8.5 ms for the first, in release on 2027-01-01 at a load of about
7, without the window's upload. Any other mesh paints at most 2,048 edges; a
denser one shows those of a coarser copy, and its collider stays as it is.

**The collider takes more than its share.** The 68 ms at 257 by 257 samples in
the brief is from 2026-12-01 (commit 0f47bfe42). Four times the samples would
make about 270 ms, not 620. By the code it is not another thing that was
measured: the same test timed the same start of Play, with the same hills, the
same physics library and the same settings, and the collider is made once. So
making it seems to cost more than in proportion to its triangles. Which part of
it does is not known, nor whether the older figure came from an equally quiet
computer. The same test at 257 samples today would tell.

To take them again, one at a time, with nothing else running:

```sh
cargo test --release --locked -p rot-assets --lib bench_largest_terrain -- --ignored --nocapture
cargo test --release --locked -p rot-render --lib bench_largest_terrain_detail -- --ignored --nocapture
cargo test --release --locked -p rot-behavior --lib bench_largest_terrain_collider -- --ignored --nocapture
cargo test --release --locked -p rot-editor bench_largest_terrain_stroke -- --ignored --nocapture
```
