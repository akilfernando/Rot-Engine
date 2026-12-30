# 2D characters on bones

Package P5B-294. What was built and why. The choices are the helper's.

## Drawing

A rig is a mesh asset in the space of the built-in Plane, and its bones are
the joints of an ordinary Skin on the sprite's object. Nothing in the skin
path changed: up to 256 joints, four weights a point, one table of matrices.

- The Plane's space means a frame, a Sprite Atlas page and another picture
  of the same layout map the rig as they map a plain sprite.
- Rigged sprites with the same rig and texture draw in one call. A sprite
  with no rig keeps its file bytes, its Plane and its batch.
- Flip mirrors the bent drawing about the object's origin. The bones do not
  move, so what a hand holds stays behind: a mirrored bone would need a
  negative scale, which transforms do not allow. Turning the object by 180
  degrees about Y takes everything along.
- A deleted bone hands its points to the nearest bone above it, or to the
  sprite's object, in the editor and while the game runs.
- With the rig's file missing, the plain picture shows.

## Mesh and weights

- The outline follows the alpha in whole pixels, a pixel or more outside it,
  and is thinned until no corner is further off than Detail allows. Points
  inside lie on a grid.
- A weight is 1 / (d + 0.5)^4 for the distance d in pixels, measured inside
  the shape: straight where nothing is in between, or along the triangles.
  Two rounds of smoothing follow. The four strongest stay, in thousandths.
- An island no bone lies in follows its nearest bone whole.
- Only addition, multiplication, division and square roots are used, and
  nothing depends on hash order. A test pins the bytes of one rig.

Distance cannot tell a sleeve from the coat it touches. Draw parts apart, or
paint them.

## Movement

- Two Bone IK bends in the sprite's plane when its bones are joints of a
  rigged sprite. In space, a limb drawn straight would fold out of the
  picture.
- The Animator binds model nodes to objects, so a `.glb` of bones and
  clips drives a rig as it drives a 3D character. The importer refused a file
  with no mesh, camera or light; one with a clip is now taken. An `.anim.json` clip moves one object.

## Cost

100 sprites at 1920 by 1080, one sample, on an Intel Iris Xe (RPL-P), debug
build, load average 14 (`rig2d_cost_timing`). A rig here has 248 points, 434
triangles and 15 bones. CPU is every world matrix and the draw frame, without
clips or scripts. Three runs gave 2.6, 2.6 and 5.1 ms for the rigged CPU
figure; the machine was busy.

| Sprites | Draws | CPU | GPU passes | Frame |
| --- | --- | --- | --- | --- |
| Plain | 1 | 0.2 ms | 0.8 ms | 5.2 ms |
| Rigged | 1 | 2.6 ms | 1.7 ms | 8.2 ms |
