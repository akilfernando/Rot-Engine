# Add particle effects

A **Particle System** emits many small billboards for smoke, sparks, dust,
rain and similar effects, or many small lit meshes for rubble, shells and
leaves.

## Look at the fountain

1. Open `fountain.scene.json` from the
   [fountain sample](../../examples/content/particle-collision/fountain.scene.json).
2. Select **Fountain** in the **Hierarchy**. The Scene view previews its
   sparks while it is selected.
3. In its **Particle System**, open **Main**, **Emission** and **Shape** to
   see how fast, how many and in which cone the sparks leave.
4. Open **Size over Lifetime**. **Size Curve** is on, so each drop swells
   just after it leaves and shrinks as it falls. Click the **Size
   Multiplier** strip to open the curve editor.
5. Open **Collision**. **Collide With World** is on, so the drops bounce
   on **Floor** with the **Bounce** and **Lifetime Loss** shown, in Play
   and in the Scene preview.
6. Press **Play**. The `floor-hits.lua` script on **Fountain** counts the
   drops that hit **Floor** in `on_particle_hit` and shows the count in
   the top left.

## Look at the brazier

1. Open `brazier.scene.json` from the same
   [sample folder](../../examples/content/particle-collision/brazier.scene.json).
2. Select **Flame**. Its **Particle System** plays a flame texture
   as a sprite sheet: open **Renderer** to see **Sheet Columns** 4,
   **Sheet Rows** 2 and **Sheet Mode** **Over Lifetime**, so each flame
   steps through the eight frames once as it rises.
3. Select **Sparks**. In **Main**, **Spin** and **Random Spin Direction**
   turn each star both ways. In **Renderer**, **Trails** draws a ribbon
   behind each spark.

`make_textures.py` in the sample folder draws both textures with the
Python standard library.

## Look at the fireworks

1. Open `fireworks.scene.json` from the same
   [sample folder](../../examples/content/particle-collision/fireworks.scene.json).
2. Select **Launcher**. Its rocket lives 1.1 seconds. Open **Sub
   Emitters**: on **Death** its **Target** is **Burst**, so where the
   rocket ends, the Particle System on **Burst** emits 80 sparks. The
   Scene view previews the rocket and its burst together.
3. Select **Burst**. **Play on Start** is off and it has no rate or
   bursts of its own, so it emits only when the rocket dies. Its own
   shape, speed, color and trails shape the sparks.
4. Select **Smoke**. Open **Noise**: **Strength**, **Frequency** and
   **Scroll Speed** make the smoke curl as it rises.

## Look at the quarry

Open the
[quarry scene](../../examples/content/particle-collision/quarry.scene.json)
from the same project and press **Play**. Every three seconds **Blast** throws
rocks that are lit, cast shadows and bounce: see
[Throw meshes](#throw-meshes). The sun and a lamp that passes behind a wall
each have a [lens flare](look.md#lens-flares).

## Make your own effect

1. Select an object and choose **Add Component → Particle System** in the
   **Inspector**. In **Main**, set the lifetime, speed, size, simulation
   space and maximum particle count. Local particles follow the object.
   World particles stay where they were emitted as the object moves.
   **Drag** makes particles lose speed as they go, so smoke hangs and
   sparks stall; with **Gravity Modifier** they settle to a steady fall.
   **Force** is a steady push in any direction, for wind or lift: it
   follows the object's axes in Local space and the world's in World.
   **Wind** is how much the scene's Wind and any [Wind
   Zone](physics.md#blow-with-a-wind-zone) push each particle where it is;
   with **Drag** it drifts at a steady speed.
2. In **Emission**, set a rate or add timed bursts. Choose a cone, sphere
   or box in **Shape**. Use **Color over Lifetime** and **Size over Lifetime**
   to fade particles or change their size. For more than a start and end
   size, turn on **Size Curve** and shape the **Size Multiplier** curve:
   time runs from 0 at a particle's birth to 1 at the end of its life, and
   the value multiplies **Start Size**. Drag a key, double-click to add one,
   or pick a **Preset**. While the curve is on, the start and end sizes
   are not used. The curve sets the size particles collide with too.
3. In **Renderer**, choose Alpha or Additive blending and an optional
   Base Color texture. With the default texture setting, particles render
   as soft billboards.
   - **Start Rotation** and **Spin**, in **Main**, turn each particle and
     its texture. Positive angles turn counter-clockwise as the camera
     sees them, and **Random Spin Direction** turns half the particles
     the other way.
   - For a texture laid out as a grid of frames, set **Sheet Columns** and
     **Sheet Rows**. Frames are numbered left to right, then top to
     bottom, up to 256 in all. **Over Lifetime** plays them once over each
     particle's life, **Loop** repeats them at **Frame Rate**, and
     **Random Frame** gives each particle one frame to keep.
   - Turn on **Trails** to draw a ribbon behind each particle in its
     color and the system's blend. **Trail Time** is how far back it
     reaches, **Trail Width** its width as a share of the particle's size,
     and **Fade to Tail** fades it out along its length. A trail ends
     when its particle dies. In Local space trails move with the object;
     in World space they stay where the particle was.
4. To make particles land on the level, open **Collision** and turn on
   **Collide With World**. They hit solid colliders: **Bounce** is
   the share of speed kept after a hit, and **Lifetime Loss** the share of
   a particle's life each hit costs, so 1 ends it on contact. **Radius
   Scale** is the share of a particle's drawn size that collides: at 1 its
   edge rests on the surface, at 0 its centre does. Triggers do
   not stop particles. The Scene preview collides as Play does, with the
   scene's colliders where the scene places them; it builds them again
   when a collider or a transform changes. To react to hits in a script,
   define `on_particle_hit` in a script on the system's object; see the
   [Particle System API](../LUA-API.md#particle-system). The
   [fountain sample](../../examples/content/particle-collision/fountain.scene.json)
   bounces drops on a floor and counts them.
5. To make particles wander, open **Noise** and turn on **Use Noise**.
   Particles drift through a smooth, swirling field on top of their own
   motion: **Strength** is about how fast it pushes them, in units per
   second, **Frequency** how many swirls fit in a unit (higher is finer),
   and **Scroll Speed** how fast the field itself moves. The field never
   gathers particles into clumps. It is in the system's simulation space,
   and Strength 0 is the same as no noise.
6. To start another effect where a particle ends, open **Sub Emitters**
   and choose **Add Sub Emitter**. **Target** is an object; its first
   enabled Particle System emits **Count** particles from its own shape,
   placed where the particle died (**Trigger** **Death**) or hit a
   collider (**Trigger** **Collision**). Nothing carries
   over from the particle: the target's settings decide speed, color and
   size, so turn off its **Play on Start** and set its rate to 0 to have it
   emit only then. A system has up to four sub emitters. A system cannot
   target itself or a system whose sub emitters lead back to it, and an
   object that a sub emitter targets cannot be deleted while it does.
   Duplicating or making a prefab of both objects together keeps the copy
   pointed at its own target.
7. Select the object to preview its particle systems in **Scene**, with
   the systems its sub emitters target.
   **Pause** holds the current frame and **Restart** starts the effect
   from time zero. Use **Play** to see the effect with the rest of the
   game. Temporary changes made in **Play Values** can be applied to the
   scene from the Inspector.

## Throw meshes

Under **Renderer**, set **Render As** to **Mesh** to draw each particle as
a mesh in place of a billboard. The particles are lit and take material
shaders as any object does. AI apps set the system's `mesh` field.

1. Choose the mesh and the material as on a **Mesh Renderer**. One material
   draws the whole mesh, and a mesh with several materials uses it for each
   of its parts. A mesh the project no longer has draws as a cube.
2. Turn off **Cast Shadows** for small or far pieces to save time.
3. With **Tumble** on, each piece starts turned at random and **Start
   Rotation** and **Spin** turn it about an axis of its own. Off, every
   piece starts as it was modelled and turns about its up axis. The turns
   are the same on every run, in Play, the preview and a built game.

**Start Size**, **Size over Lifetime** and **Size Curve** multiply the
mesh's own size, and **Color over Lifetime** multiplies the material's
colour. Colour fades with transparency only when the material's surface
type is Blend; with another material, shrink the pieces to end them.
**Collide With World** treats a piece as a ball half its size across, so
model the mesh about 1 unit wide.

- **Texture**, the sheet fields and **Blend** belong to billboards and are
  hidden or have no effect on meshes. **Trails** still draw behind each
  piece, in **Blend**.
- A Blend material sorts each piece from far to near with glass and other
  blended objects, and casts no shadow.
- A scene draws at most 20,000 mesh particles at once. While that many are
  alive, systems that draw meshes emit no more, and the Console says so
  once. Billboards are not counted.
- Pieces are not objects: they cannot be clicked in the Scene view, and
  baked light, baked reflections and light probes leave them out. They have
  no LODs, skins or blend shapes.
- Under **Motion Blur** and **TAA** each piece moves by its own path. A
  material that moves vertices, or a Blend one, gives no motion of its own.
- A saved game does not hold particles, meshes or billboards.

A scene with a system set to Mesh needs this version of the editor: an
older one refuses to open it and names the field.

## Use hundreds of thousands

In **Main**, turn on **Simulate on GPU**. The graphics card then moves the
particles and the game only counts them, so snow, sparks or dust can have up
to 1,000,000 in one system and 2,000,000 in a scene. The
[snow storm sample](../../examples/content/snow-storm/storm.scene.json) has
360,000 flakes, which a script emits.

These settings are not used while it is on: **Collision**, **Trails**, **Sub
Emitters** and **Render As** **Mesh**. They stay in the scene and work again
when you turn it off. The Inspector names each one that is set, and the
Console and a build name them too. A sub emitter of another system cannot
fire a system that simulates on the GPU. Scripts on its object hear no
`on_particle_hit`.

The rest works as it does on the CPU, with these differences:

- Each particle's own random values differ from the CPU's, within the same
  ranges. They are the same on every run and every graphics card. Where a
  particle ends up may differ between cards by a rounding error.
- A particle counts toward **Max Particles** until the longest **Start
  Lifetime** has passed since it was born, even if its own was shorter.
- A lower **Max Particles** set in Play stops new particles and lets those
  alive finish.

`play`, `stop` and `emit` from a script work as before, and a paused game
holds the particles still. A game server without a graphics card runs the
same game. The particles need 80 to 88 bytes of graphics memory each, so
about 90 MB for a million; where the card has no memory left for a system,
the log says so and that system is not drawn.

The game remembers what the last 4,096 ticks did to a system, about 68
seconds. Particles are worked out again from that after a graphics device was
lost, and when no view has drawn the system for as long, as with a hidden
Game view. Particles born before those ticks do not come back. The limit
counts ticks, however much time each stands for: at a time scale of 0.1 it
covers about 7 seconds of a particle's life.

## Draw lines and trails

A **Line Renderer** draws a ribbon through a list of points, such as a beam,
a rope or a path. A **Trail Renderer** leaves a ribbon behind a moving
object. Both always face the camera and draw with other blended surfaces in
Alpha or Additive **Blend**. The
[ribbons sample](../../examples/content/ribbons/ribbons.scene.json) has a
beam between two posts that a script retargets, with a scrolling texture and
round ends; a runner on a script path, whose trail has a gradient; and a
looped line that marks the runner's path on the ground.

1. Select an object and choose **Add Component → Line Renderer**. Under
   **Points**, each row is one point in the object's space; **Add Point**
   adds one past the last and **Remove Point** removes the last. A line
   holds 2 to 256 points. With **Use World Space** on, the points are world
   positions and stay put when the object moves.
2. **Start Width** and **Start Color** apply at the first point and **End
   Width** and **End Color** at the last. Between them the line blends by
   distance along it. The Scene and Game views show the line while you
   edit.
3. For a trail, choose **Add Component → Trail Renderer** on the object
   that moves. **Time** is how many seconds a point stays on the trail.
   **Start Width** and **Start Color** apply at the object, and **End
   Width** and **End Color** at the tail. The default fades to clear and
   narrows to nothing. Trails draw only in Play. When the object stops,
   its trail shortens to nothing; turn **Emitting** off to let it do so
   while the object moves.

These settings are on both components, unless a line or a trail is named:

- **Width Curve** shapes the width from the start (time 0) to the end
  (time 1). Its values multiply **Start Width**, and it replaces **End
  Width**. Give the ribbon a **Start Width** above 0 for it to show. Turn it
  off to go back to the two widths.
- **Use Gradient** replaces the two colors with a gradient of 2 to 8 color
  stops and 2 to 8 alpha stops. Click the bar to edit it.
- **Texture** shows a Base Color texture along the ribbon, with the
  texture's height across it. Its alpha shapes the edges, which are
  otherwise soft, and the colors multiply it. **Texture Mode** **Stretch**
  shows it once over the whole length. **Tile** repeats it every **Tile
  Length** scene units; on a trail the copies stay where they are on the
  ground. **Scroll** moves it from the start to the end in Play, by so many
  of its own lengths a second of game time.
- **Loop**, on a line, joins the last point to the first. It needs three
  points. A tiled texture then repeats a whole number of times, so it meets
  itself. Give both ends the same width and color to hide where they join.
- **End Cap** cuts the ends straight with **Flat**, or adds a half circle
  past each with **Round**.

A script can move a line's points in Play, and change the width, color and
texture position of a line or a trail, with the
[Line Renderer](../LUA-API.md#line-renderer) and
[Trail Renderer](../LUA-API.md#trail-renderer) API:

```lua
local beam = host.self:component("LineRenderer")
-- Each change lasts until Play stops.
beam:set_point(2, {0, 3, 4})
beam:set_width_scale(1.5)
beam:set_color({1, 0.5, 0.5})
```

## Emit from a script

A [Script](scripting.md) can play, stop or emit particles through the
[Particle System API](../LUA-API.md#particle-system). Canopy Crossing in
`examples/rot-platformer` finds the dust under its runner when Play starts
and puffs it on landing:

```lua
local dust = host.find("player-landing-dust")
landing_dust = dust and dust:component("ParticleSystem", "player-dust")
-- later, when the runner lands:
landing_dust:emit(14)
```

## Limits

- Triggers do not stop particles. The Scene preview's colliders stay
  where the scene places them, so bodies that move in Play do not move
  in the preview.
- Collision casts a ray along each particle's step; there is no sphere
  cast, so a particle that grows while resting sinks into the surface.
- A scene delivers at most 4,096 `on_particle_hit` calls a tick; the
  Console says once when more were dropped. There is no callback when a
  particle dies.
- **Size Curve** shapes size only; speed, rotation, colour and noise have
  no curves, and there is no random value between two curves.
- Sub emitters fire on death and collision, not on birth, and pass no
  velocity, color or size on. In a scene, at most 4,096 deaths and hits
  a tick fire them; the Console says once when more were left out.
- Noise runs on the CPU unless the system has **Simulate on GPU** on, so
  without it give noise to effects of thousands of particles rather than
  hundreds of thousands.
- Up to 4,096 particles of one system carry a trail at once; particles
  emitted while all are in use draw without one.
- **Color over Lifetime** holds two to four keys.
- A scene draws at most 256 Line and Trail Renderers, the first in the
  scene's object order; the Console says how many more were left out.
- Lines and trails are not lit and cast no shadows, their colors end at 1,
  and their corners are not rounded. The trails of particles have no
  texture, curve or gradient.
