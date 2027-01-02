# Make a terrain

A terrain is a `.terrain` file in **Assets** that imports as a mesh. You
sculpt it, paint it with up to four textures and paint foliage onto it.
For water, see [Add water](look.md#add-water).

## Look at the hills

1. Open `hills.scene.json` from the
   [terrain sample](../../examples/content/terrain/hills.scene.json).
2. Select **Ground** in the **Hierarchy**. Its **Mesh Renderer** shows the
   terrain mesh, and its **Collider** uses **Shape → Mesh**.
3. Open the Scene view's **Tools** menu and choose **Sculpt Terrain**. A bar
   appears with the brush's **Radius** and **Strength**.
4. Choose **Done** to put the brush away without changing the ground.

## Add a terrain

Choose **Object → 3D Object → Terrain**, or **Create → 3D Object →
Terrain** at the top of the Hierarchy. A flat `Assets/Terrain.terrain` file is written, 64 by 64
units, 8 high and 129 by 129 samples, and once it has imported an object
named **Terrain** appears and is selected. It shows the mesh, has a static
**Mesh** collider, and sits so its ground is at height 0, with a quarter
of the height below for **Lower**. **Edit → Undo** removes the object; the
file stays in **Assets**. The next terrain is `Terrain 2.terrain`.
[Sculpt](#sculpt-the-ground) it next.

## Make ground from a height image

1. Put a PNG, JPEG or TGA image in **Assets**. Bright pixels are high
   ground and dark pixels are low. Up to 513 by 513 pixels are used;
   a larger image is resampled to that.
2. Select it and choose **Assets → Create → Terrain from Selected Image**.
   In the Linux editor its **Asset Actions** have **Create Terrain** too.
   A `.terrain` file appears beside it and imports as a mesh, 64 by 64
   units and 8 high.
3. Create an object and set its Mesh Renderer **Geometry** to that mesh.
   Scale the object to change the terrain's size and height.
4. Add a **Collider** with **Shape → Mesh** to make it solid. Bodies rest
   on it, and a [Nav Agent](physics.md#walk-an-object-to-a-place) walks its gentle
   slopes and goes round its steep ones.

The `.terrain` file holds the heights, so the image is no longer needed
and **Reimport** picks up an edited file. A connected AI app does the same
with `terrain_create`, where it can also set the size, height and number
of samples, and then places the mesh with `scene_mesh`. Open the
[terrain sample](../../examples/content/terrain/hills.scene.json) for a
ball and a walking agent on three hills.

## Sculpt the ground

1. Select the object that shows the terrain and choose the Scene view's
   **Tools → Sculpt Terrain**. A bar appears with the brush's **Radius**
   and **Strength**, and a ring follows the ground under the pointer.
2. Hold the mouse button and drag over the ground. **Raise** lifts the
   ground under the ring, most at its centre; hold **Shift** as you press
   to lower instead. **Raise**, **Lower** and **Smooth** keep working while
   you hold the pointer still. **Smooth** evens out bumps and **Flatten**
   moves the ground toward the **Height** you set. A click is one stamp.
3. Release to keep the stroke, or press **Escape** while still holding to
   drop it. **Edit → Undo** (Ctrl+Z) takes back the whole stroke and
   **Edit → Redo** puts it back, in order with your other edits.
   **Done**, **Escape** or another tool leaves the brush.

The ground follows the pointer while you drag. On release the stroke
rewrites the `.terrain` file once and reimports it, so every object that
shows the mesh changes, and its Mesh collider and Nav Agents follow on the
next Play. One stroke holds up to 256 stamps; a longer drag stops there
and keeps what it has. Each stroke is one **Sculpt Terrain** step in the
Undo history. If the `.terrain` file was changed outside the editor after
a stroke, Undo and Redo leave it alone and say so. A connected AI app
uses `terrain_sculpt` with a `center` in the terrain's own X and Z, or
`stamps`, a list of up to 256 centres that make one stroke.

## Cover the ground with hills

1. Select the object that shows the terrain and choose the Scene view's
   **Tools → Shape Terrain**.
2. **Noise** is chosen. The Scene view shows the hills at once, and the
   file is not changed yet. **Height** is how far the highest hills rise,
   **Hill Size** the distance from one to the next, and another **Seed**
   gives other hills. **Detail** and **Roughness** set the small hills on
   the large ones. Tick **Ridges** for sharp crests, or set **Terraces**
   for level steps.
3. Choose **Apply**. That writes the `.terrain` file as one **Shape
   Terrain** step in the Undo history and closes the window.

**Stamp** in the same window presses a grey picture into the ground at
**Center X** and **Center Z**: a mountain, a crater, a ridge, or any PNG,
JPEG or TGA in **Assets**. White is high and black leaves the ground. **Join**
is how it meets the ground: **Add** and **Subtract** raise and dig,
**Highest** and **Lowest** keep the higher or lower of the two, measured
from the ground under the stamp's middle. **Falloff** fades the edges.

**Erosion** wears the ground. **Water** cuts valleys and leaves the soil
below; **Slides** let ground steeper than the **Rest Angle** slip down.
**Strength** and **Passes** set how much. Ten passes over a full-size
terrain take a while, and a bar shows how far they are.

Tick **Paint by Slope and Height** to paint the new ground as well, or
choose **Paint Only** to leave its shape. Each takes one **Layer** for the
**Ground**, one for **Steep** places and one for **High** ones, and replaces
all paint the terrain had.

**Cancel**, closing the window, Play and Prefab Mode stop the work and leave
the file as it was. If another program changes the file, the preview is
made again from the new ground. Ground stops at the terrain's lowest and
highest height, and the window says how many samples did. Holes stay holes,
and the ground under them is shaped too. The same settings and Seed give the
same ground on every computer.

Roads that follow the ground follow the preview too. Mesh colliders and Nav
Agents follow on the next Play. Plants stay where they were: erase and
repaint them. Bake lights and reflections again if the scene has baked ones.

### Shape under the brush

**Tools → Sculpt Terrain** has the same three as brushes, which fade toward
the ring. **Noise** and **Erode** keep working while you hold the pointer
still. For **Stamp**, choose the picture, press where its middle goes, and
drag: the distance is its size and the direction its turn. The next click
repeats both. Hold **Shift** as you press to dig instead. **Settings** in
the bar holds the rest, such as Seed, Join and Rest Angle.

A connected AI app uses `terrain_sculpt` with mode `noise`, `stamp` or
`erode`; see [Sculpt a terrain](ai.md#sculpt-a-terrain).

## Cut holes

A hole removes ground, for a cave mouth, a well or a tunnel entrance.

1. In **Tools → Sculpt Terrain**, choose **Hole** and set the **Radius**.
2. Click or drag to cut. Each grid square whose middle is inside the ring
   goes, and always the one under the pointer. Hold **Shift** as you press
   to fill holes instead: the ring still follows the ground that was there.
3. **Edit → Undo** takes back the whole stroke.

A hole is made of whole grid squares, so its edge is square and steps along
a curve. The new terrain above has half-unit squares; use more samples for a
finer edge, or cover the edge with rocks or a frame. There are no walls
inside a hole: you see through it, and light comes through it.

Nothing is drawn over a hole and it casts no shadow. Bodies, rays and clicks
pass through it. Nav Agents plan around it. Decals do not show on it, and
foliage brushes plant nothing over it. Plants that were already there stay:
erase them with **Paint Foliage → Erase**. The heights and the paint under
a hole are kept, so filling it brings back the ground exactly as it was.
The brush leaves the last square of a terrain alone.

A `.terrain` file with a hole is version 2, which editors from before holes
refuse to read; they name the `holes` field in the message. Fill every hole
and the file is version 1 again. A connected AI app uses `terrain_sculpt`
with mode `hole` or `fill_hole`.

## Paint the ground with textures

1. Give the terrain a material. Its **Base Color** map is the ground
   everywhere at first. Under **Terrain Layers** in the material editor,
   choose up to three more textures, for example dirt and rock. The
   **Tiling** row under each one multiplies the material's **Tiling**
   for that layer: at 0.25 rock repeats a quarter as often, so it reads
   four times larger than the grass. The Base Color layer keeps the
   material's Tiling and **Offset**; the other layers ignore the Offset.
   Each layer can also have a **Normal Map**, imported as **Normal Map
   (Linear)**, and a **Normal Strength** from 0 (flat) to 2. A layer's
   normal map repeats at its Tiling and blends by its paint, as its
   colour does. A texture that is not a normal map gets a note.
   Terrain Layers use the slots of a **Height Map** and a **Coat**, so a
   material has either the layers or those, not both.
2. In **Tools → Sculpt Terrain**, choose **Paint** and pick a **Layer**,
   named after its texture file. The Base Color texture is the first.
3. Drag to paint. **Strength** from 0 to 1 is how far one stamp moves the
   ground toward that layer, most at the ring's centre. Painting the base
   layer takes the others away.

The layers blend smoothly in the Scene view, the Game view, Play and a
built game when the scene uses **Surface HDR**; Legacy SDR shows the Base
Color map only: layers and their normal maps show in Surface HDR only.
Without layer normal maps the material's own **Normal Map** shades the
whole terrain. Once any layer has one, the material's Normal Map shades
only the Base Color's share and a layer without a map is flat.

The paint is stored in the `.terrain` file, and **Edit → Undo** takes back
a paint stroke, a **Paint Terrain** step, like any other. A connected AI
app sets layers with `terrain_layers`, their tiling with
`terrain_layer_tiling` and their normal maps with `terrain_layer_normals`
and `terrain_layer_normal_strength` in `scene_material_set`, and paints
with `terrain_sculpt` mode `paint` and `layer` 0 to 3. The terrain sample has a dirt path painted between its
two patrol goals, and its rock repeats at a quarter of the ground's
Tiling. Its dirt has a rutted normal map and its rock a rough one.

## Paint foliage on terrain

1. Select an object that displays an imported `.terrain` mesh. In its
   Inspector, choose **Create Foliage**. This creates and selects one child
   group. Rename the group for the species you want to paint.
2. Set the group's **Geometry** and **Material**. Use a shrub, tree or rock
   mesh with its base at the origin. Use an opaque or masked material for
   foliage that casts shadows.
3. Choose **Paint Foliage**. Set **Radius** and **Count**, then click the
   terrain in Scene. Count is the number of plants the brush tries to place.
   The brush skips samples beyond the edge. Use the same **Seed** to repeat
   the pattern with the other settings held fixed.
4. To paint from the keyboard, enter **Local X/Z** in terrain coordinates
   and activate **Stamp**. Use **Brush Mode → Erase** to clear plants inside
   the radius. Press **Escape** or choose **Stop Painting** when finished.

Each stamp that changes the group is one Edit → Undo step. Click any
plant to select its group. **Frame Selected** fits the group's full extent.
The scene saves the positions, yaw and scale in the group's local space
as `[x, y, z, yaw, scale]` records. Play and Build use those same records.
Later terrain sculpting keeps the existing placements. Erase and repaint
the affected area to follow the new ground.

A connected AI app can create the group through hierarchy and component
edits. Use `scene_components_edit` with a single `stamp_foliage` edit,
the Foliage object and component IDs, and a brush with `mode` (`paint`
or `erase`), `center` in terrain-local X/Z, `radius`, and optional
`count` and `seed`. Pass the current scene and asset revisions.
Use `scene_components_inspect` with the component ID to read the
placement count and first page, and `placements_offset` to continue.

### Hide distant plants and sway them in the wind

1. Select the Foliage group. Tick **Draw Distance** and enter the metres
   from the camera beyond which plants are not drawn and cast no shadow.
   Over the last quarter of that distance the plants thin out and shrink,
   each at its own fixed point, so nothing pops or flickers as the camera
   moves. Leave the box clear to draw every plant at any distance.
2. In Project Settings → Player, **Quality** levels scale this with their
   **LOD Bias**: Low draws to half the distance and about half the plants,
   Medium to three quarters, High and Default as set. Groups without a
   Draw Distance draw every plant at every level.
3. Choose **Edit → Scene Display** and set **Wind Direction** (degrees the
   wind blows toward: 0 is +X, 90 is +Z), **Wind Strength** (metres of lean
   per metre of plant height at full response; 0 is calm) and **Wind
   Speed** (sways per second).
4. On each group that should move, set **Wind Response** from 0 (still)
   to 1. Plants lean by their height above the mesh's lowest point, each
   at its own phase, and their shadows lean with them.

The sway runs on the game clock: it stops while the game is paused and
repeats exactly in a replay. In the Scene view, tick **Animate Materials**
to watch it while editing. A script can change the wind during Play with
`host.wind.set`; see [the Lua API](../LUA-API.md#wind). An AI app sets
`draw_distance` and `wind_response` through `scene_components_edit` and the
wind through `scene_display_set` with `wind`. For wind in one place, such as
a fan or a blast, add a [Wind Zone](physics.md#blow-with-a-wind-zone).

Open [Foxglove Ridge](../../examples/content/foliage/foxglove-ridge.scene.json)
to try a painted grove using one Bayberry mesh and material, with a Draw
Distance of 60 m and a light wind.

## Change the size or the number of samples

1. Select the object that shows the terrain and choose the Scene view's
   **Tools → Terrain Settings…**.
2. Set **Width** and **Length** in units along X and Z, **Height**, the
   highest the ground can reach, and choose the **Samples** along X and Z.
   The window says how far apart they are.
3. Choose **Apply** or press Enter. The file changes as one **Change
   Terrain** step on Undo.

A new footprint stretches the ground and its paint, and every place keeps its
height. A **Height** below the highest ground is refused. Move or paint again
what stood on ground that was stretched, such as plants.

**Samples** offers the numbers the terrain has and those that cut every square
into 2 by 2, 3 by 3 and so on, up to 513 a side. A terrain of 129 by 129 can
have 257 by 257, 385 by 385 or 513 by 513. So every peak, edge and hole stays
where it is, and you can sculpt finer shapes between. Other numbers, and fewer
samples, would change the ground and are not offered.

A file holds heights in 65,535 steps from 0 to **Height**, and the share of
each layer in 255. Between two steps it takes the nearer one. With a Height of
100 that moves the ground by less than a thousandth of a unit, and a share of
paint by less than one in a hundred. A much greater Height makes the steps
coarser for good.

## Put terrains side by side

1. In **Terrain Settings…**, choose a side beside **Add Neighbor**: -X, +X,
   -Z or +Z. A new file with the same settings is written, and
   an object with the same material, collider, turn and scale stands edge to
   edge with the first. Its ground goes on from the shared edge and levels
   out. Undo removes the object; the file stays in **Assets**.
2. Sculpt and paint both. A brush stops at the edge of its terrain.
3. Select one of the two and choose **Match All Edges** in its Terrain Settings.

**Match All Edges** changes only the selected terrain, as one Undo step. Its
edges take the heights and paint of the terrains beside it, and the ground
next to them takes their slope, so that the light agrees too. The change
fades into the ground over 32 samples. It takes all four sides at once, or
only one: choose -X, +X, -Z or +Z beside it. Terrains of scenes open beside
this one count.

Terrains can be matched when they stand edge to edge with the same turn,
scale and distance between samples, and their shared edges are equally long.
A gap or an overlap of more than a millimetre is not edge to edge.
The one that changes needs at least 4 samples from that edge to the opposite
one.
Otherwise the window says what is wrong, and nothing changes.

Both **Add Neighbor** and **Match All Edges** carry the slope of an edge on by
one sample, and need room for it. Where the ground rises from 5 to 7 units at
an edge, 9 comes next, and the window names that as the least **Height**.
Where it would fall below 0, make the slope at the edge gentler, or for a
match put the selected terrain's object lower.

Give the materials of both terrains the same layers in the same order, as
paint is matched by layer.

Where four terrains share a corner, two neighbors of one terrain may have
different heights or paint there. It cannot meet both, and the window says so. Join
such terrains in turn:

1. Leave the first as it is.
2. Go on to one beside it, and match only the side they share.
3. Do the same with each next one, for every side with a terrain that is done
   already. For four terrains in a square that is four sides in all.

If two neighbors share a corner but slope differently there, the light can
still change within a sample of it.

The [Long Valley sample](../../examples/content/long-valley/README.md) has two
matched terrains of 513 by 257 samples and a walker who crosses from one to
the other.

A connected AI app uses `terrain_settings` for all of this; see
[Sculpt a terrain](ai.md#sculpt-a-terrain).

## Large terrain

A terrain is drawn in chunks of 32 by 32 squares. Far chunks have fewer
triangles, only where the difference is less than a pixel on screen, and
painted paths keep their shape for as long as they can be seen. There is
nothing to set up. **LOD Bias** in Project Settings → Player, **Quality**,
draws more detail above 1 and less below it. Rough ground has little to
leave out and keeps more of its triangles than smooth hills.

A Mesh Renderer with its own **LOD** list or with baked light, a material that
is Transparent or moves its vertices, and a terrain in a Foliage group are
drawn whole. So is an imported model, also one laid out as a grid.
Colliders, navigation, foliage and light bakes always use the full ground.

## Limits

- A terrain holds at most 513 by 513 samples: 512 metres a side with one
  sample a metre. For more, [put several side by
  side](#put-terrains-side-by-side).
- A scene holds 256 MiB of meshes at a time, about twelve terrains of that
  size.
- Nav Agents plan on a grid of at most 512 cells a side over the whole
  level. On ground 512 metres wide a cell is a metre, so a gap narrower
  than that may count as closed.
- Undo keeps the last 256 MB of terrain changes in a scene, at least 140
  steps on the largest terrain. An older terrain step stays listed in
  Undo History, but Undo stops there and says why.
- Noise, stamps and erosion are written into the heights. There are no
  layers of edits to change later, only Undo.
- A stamp picture has 256 grey levels, softened so that they leave no steps.
- A terrain's settings are in Tools → Terrain Settings…, not in the
  Inspector.
- The edge of a hole follows the grid squares.
- Layers have no roughness or mask maps, and the collider is a mesh, not
  a height field.
- Layer normal maps are resampled to the largest one's size, at most
  2048 texels a side, when the terrain's material is loaded.
