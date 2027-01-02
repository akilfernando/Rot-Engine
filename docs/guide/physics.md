# Add physics

Use the **Basic 3D** project from [Getting started](getting-started.md).

## Make a solid ground and a falling object

1. Select **Ground** in the **Hierarchy**. Choose **Add Component →
   Collider**. Leave **Role** as **Blocker** and **Shape** as **Box**.
2. Select **Cube**, add a **Collider**, and click **Fit to Mesh** on
   its Collider. This sets **Center** and **Size** to match its mesh.
3. On **Cube**, choose **Add Component → Rigid Body** and leave **Body
   Type** at **Dynamic**. Use **Mass** and **Gravity Scale** to tune it.
4. Click **Play** to test how the cube responds to gravity and the
   ground. Click **Stop** before changing the setup.

The Collider gives an object its collision shape. The Rigid Body
determines how it moves. A solid floor can use a Collider by itself.

To make a body float, put it over a Water surface with **Buoyancy**
above 0; see [Add water](look.md#add-water).

## Share friction and bounce with a Physics Material

1. Choose **Assets → Create → Physics Material…** and name the file, for
   example `Bouncy`. It is saved as `Assets/Bouncy.physmat.json`.
2. Select the file in **Assets**. Set **Friction** and **Bounciness**
   from 0 to 1, and choose **Friction Combine** and **Bounce Combine**:
   **Average**, **Minimum**, **Multiply** or **Maximum**. Each change is
   one Undo step.
3. On each Collider that should use it, set **Material** to the file. The
   Collider's own **Friction** and **Bounciness** rows turn grey: the
   file's values are used instead.

A combine rule says how two touching colliders mix their values. When the
two rules differ, the one later in this list wins: Average, Minimum,
Multiply, Maximum. A file that leaves a rule out, and every Collider with
no Material, uses Minimum for friction and Maximum for bounce, so two
plain colliders behave as before.

Edit the file during **Play** and every Collider that uses it changes at
once, without restarting. If the file is missing when Play starts, Play
stops with an error naming the Collider and the file. Builds include the
file. **Find Uses** on the file lists the scenes and prefabs that use it.
The [Debug Draw sample](../../examples/content/debug-draw/scanner.scene.json)
has two balls that share one file.

## Constrain a body

1. On the cube with a **Dynamic** Rigid Body, choose **Add Component →
   Joint**.
2. Use **Joint Type → Fixed** and leave **Connected Body** on
   **World Anchor** to hold the body in place. **Anchor** is on the cube,
   and **Connected Anchor** is the point it connects to.
3. Use the **Connected Body** dropdown to join it to another body in the
   scene instead. Press **Play** again to test the connection.

## Break a joint

Tick **Break Force** or **Break Torque** on a **Joint** to let it go when it
carries too much: a rope bridge that snaps, a sign torn off its hook. Both
objects stay in the scene and stop holding each other. Ticked, each starts at
1000. Without them a joint never breaks.

- **Break Force** is a pull in newtons. A hanging mass pulls with its mass
  times gravity, 9.81: a 2 kg sign pulls 20 N, so 60 N holds the sign and
  lets go when something about 4 kg more hangs on it. A blow counts too, as
  mass times change of speed times 60: stopping a 0.5 kg ball that comes in at
  20 units a second takes 600 N for one tick.
- **Break Torque** is a twist about the anchor in newton metres: the pull
  times how far out it is. Only a joint that stops some turning feels one, so
  a **Ball** or **Spring** never breaks by it.

A rope or bridge pulls far harder along its length than it weighs, and
harder the straighter it hangs. Start with a high limit and lower it until it
holds alone and snaps under the load you want.

Scripts on both objects hear `on_joint_break`; see
[Joint](../LUA-API.md#joint). The joint stays broken for the rest of Play,
also when its object is switched off and on.

## Break an object into pieces

A **Breakable** swaps its object for a prefab of pieces when something hits
it hard enough: a crate, a pot, a window.

1. Select the object, which needs a **Mesh Renderer** and a **Collider**, and
   choose **Component → Create Pieces**.
2. Choose how many **Pieces**, 4 to 32, and a **Seed**: the same seed cuts the
   same pieces. Select **Create**.
3. Set **Strength** on the **Breakable** the object now has.

**Strength** is the hardest push one contact may give it in one tick: a mass
times the speed it loses. A 2 kg ball that stops from 10 units a second
pushes with 20. A light object that is free to move gets out of the way, so
the same ball pushes a loose 4 kg crate with only 13. Weight resting on it
counts as mass times 0.16, so 100 kg on top pushes with 16. The default is
10. To see what a hit measures, log `contact.impulse` in a script's
`on_collision_enter`.

- **Carry Speed**: on, the pieces keep the speed and spin the object had. Off,
  they start still. Either way the pieces near the hit are pushed on.
- **Pieces Last**: seconds until the pieces go again. `0` keeps them; many
  pieces cost time every tick, so a few seconds is better in a busy scene.

The pieces appear in the tick after the hit and collide with everything at
once, the object that broke them too. What hit the object loses only what the
object withstood and goes on into the pieces, so a fast ball flies through a
weak crate. Pieces right under the prefab's root start 2 percent further
apart than laid out, so that pieces side by side do not push each other. They
take the object's size as well; a round Collider cannot be stretched
unevenly, and then the object breaks without pieces and the Console says why.
The object's children go with it. A piece can have a Breakable of its own,
but not one that leads back to the same prefab.

Scripts on the object hear `on_break` first and can break it themselves with
`break_now`; see [Breakable](../LUA-API.md#breakable).

### What Create Pieces makes

**Create Pieces** cuts the mesh of the object's first Mesh Renderer at the
size it has in the scene and saves two files in Assets: the pieces' meshes,
such as `Crate Pieces.glb`, and `Crate Pieces.prefab`. Each piece has a
Rigid Body with its share of the object's mass (1 kg a piece without one),
a convex Collider and two Mesh Renderers: the first keeps the object's
material, and the second, for the cut faces, has a **Material** of its own
to set. A third Mesh Renderer, switched off, holds the Collider's shape.
Undo takes back the prefab and the Breakable; the mesh file stays in Assets.

The mesh must be closed and convex, as a box, cylinder or sphere is, with up
to 5,000 triangles; otherwise the window says what is wrong. Vertex colours
are not kept.

You can also make the pieces by hand: an empty object with a child for each
piece, laid out as the whole object is and centred on the empty object. Give
each child a **Rigid Body** and a **Collider**, drag the empty object into
**Assets** to make a prefab, delete it from the scene, and pick the prefab as
**Pieces** on a **Breakable**.

The [breakables sample](../../examples/content/breakables/README.md) has a
wall of crates to break and a sign on a weak joint.

## Freeze axes

A **Dynamic** Rigid Body has **Freeze Position** and **Freeze Rotation**
rows with an X, Y and Z box each. A frozen axis never moves or turns, even
when a script sets the body's velocity or angular velocity: that part of
the value is ignored. Turn a freeze on or off during Play and the body
follows at once. The rows are also shown when you select several bodies.

For a side-on 2D game, press **Constrain to 2D** under the rows. It freezes
Position Z and Rotation X and Y; also freeze Rotation Z to keep the body
upright. **Object → 2D → Physics Sprite** is already set up this way.

## Power a joint

Tick **Motor** on a **Hinge** or **Slider** joint to make it drive itself:
a wheel, a fan, a conveyor roller or a piston. **Target Velocity** is in
radians per second for a hinge and units per second for a slider. **Max
Force** is how hard it may push to hold that speed; a low value lets the
part stall under load, and `0` turns the motor off. Limits still stop it.

A joint measures motion on the object that owns it, as Unity does: a
positive velocity turns or moves that object the positive way about or along
the axis, and limits are measured the same way. Scenes and prefabs saved
before this change are converted when opened, so they play as before;
scripts are not, so a `set_motor_velocity` call written for the old
direction now runs the other way and needs its sign flipped. A
[script](scripting.md) changes the speed with the
[Joint API](../LUA-API.md#joint). Open the
[joint motor sample](../../examples/content/joint-motor/wheel-and-piston.scene.json)
for a spinning wheel and a piston that reverses at each end.

## Blow with a Wind Zone

A **Wind Zone** is wind with a place: a fan, a gully that draws, a blast.
Plants, particles and bodies in it read the same wind at the same moment. It
adds to the scene's own Wind and to other zones it overlaps. Select an
object, choose **Add Component → Wind Zone** in the Inspector and set:

- **Shape**: **Box** and **Sphere** blow inside **Size** or **Radius**,
  centred on the object and stretched by its scale. **Whole Scene** blows
  everywhere.
- **Outward**: off, the wind blows along the object's forward, its -Z,
  so turning the object turns the wind. On, it blows away from the middle.
- **Strength**: as **Wind Strength** in Scene Display. `1` leans a plant a
  metre for each metre of its height, up to `10` for things it pushes.
- **Gusts**: how much of the strength is gone between two gusts, `0` to `1`.
- **Gust Speed**: gusts per second. They travel with the wind, 8 units apart.
- **Falloff**: `0` blows the same everywhere inside; `1` fades from full in
  the middle to nothing at the edge.

Then say what the wind moves:

- **Bodies**: raise **Wind** on a Dynamic **Rigid Body**. At `1`, wind of
  strength 1 speeds it up by 10 units a second each second, whatever its
  mass. A leaf might take `2`, a crate `0.1`; at `0` it feels none. Give
  light things some **Linear Damping**, or they keep speeding up.
- **Particles**: raise **Wind** in the [Particle
  System](particles.md)'s **Main** section, with some **Drag**.
- **Plants**: raise [**Wind
  Response**](terrain.md#hide-distant-plants-and-sway-them-in-the-wind).
  All zones together lean a plant at most a metre for each metre of height.

Wind follows the game clock: it pauses with the game and a replay gives the
same wind. Select the object to see where it blows in the **Scene** view,
with an arrow downwind. A script switches a zone by its object, and
[`host.wind.at`](../LUA-API.md#wind) reads the wind at a point. A Wind Zone
does not move water, cloth or Character Controllers.

## Push bodies with a Force Volume

A **Force Volume** pushes every Dynamic Rigid Body whose centre is inside
its box: wind, a fan, an updraft or thick air that slows things down, like
Unity's area effectors or Unreal's physics volumes. Select an object,
choose **Add Component → Force Volume** in the Inspector and set:

- **Size**: the box, centred on the object. The object's scale stretches
  it and its rotation turns it.
- **Force**: the push along the volume's own axes, so turning the object
  turns the push. Its scale does not change the push.
- **Force Is Acceleration**: on, every body speeds up at the same rate
  whatever its mass; off, Force is in newtons and heavy bodies move less.
- **Falloff**: from `0` to `1`. At `0` the push is the same everywhere in
  the box; at `1` it fades from full in the middle to nothing at the faces.
- **Drag**: slows bodies inside in proportion to their speed, per second.
  With no Force, a falling body settles at a steady speed of about
  `9.81 / Drag` m/s. Drag never makes a body turn back.

The volume needs no Collider or Rigid Body. Overlapping volumes add their
pushes. A sleeping body wakes when a volume starts pushing it. Kinematic
and Static bodies, and a body another game controls through Net Sync, are
not pushed; a body a script or a joint motor drives is pushed like any
other. Particles, foliage, cloth and Character Controllers are not pushed,
and the box is the only shape. For air that also moves plants and smoke, use
a [Wind Zone](#blow-with-a-wind-zone).

Select the object to see the box in the **Scene** view, with an arrow along
the push. In Play, turn on **View Presets → Physics Diagnostics → Force
Volumes** to see every enabled volume. A [script](scripting.md) switches a
volume or changes its push with the
[ForceVolume API](../LUA-API.md#forcevolume), and `host.save.objects`
keeps those changes. Open the
[force volumes sample](../../examples/content/force-volumes/README.md) for
a fan that F switches on, an updraft that holds a ball up and a slow patch.

## Make a ragdoll

A ragdoll lets an animated character go limp and fall under physics.

1. Select the object with the character's **Animator** and choose
   **Component → Create Ragdoll**. It finds the hips, the spine or chest,
   the head, and the upper and lower arms and legs by name, in the
   spellings common rigs use (`LeftUpLeg`, `thigh_l`, `upper_arm.L`,
   `mixamorig:LeftForeArm` and so on).
2. Each bone it finds gets a **Kinematic** Rigid Body, so the animation
   still moves it, and a Collider from the bone to the next one: a capsule
   when the bone runs along its own Y axis, otherwise a box. Each bone is
   joined to the nearest found bone above it: a **Hinge** with limits at
   the elbows and knees, a **Ball** with limits elsewhere. The Console
   lists the bones used and those not found. The whole command is one
   **Undo** step. It replaces any Rigid Body, Collider or Joint a found
   bone already has, so running it again starts over. Without the hips and
   at least one arm or leg bone it changes nothing.
3. In a [script](scripting.md), switch the Animator off and every bone's
   body to Dynamic in one tick:

   ```lua
   host.self:component("Animator").enabled = false
   for _, id in ipairs(bones) do
       host.find(id):component("RigidBody").body_type = "dynamic"
   end
   ```

   The bodies keep the speed the animation gave them and fall from there.
   **Reset** brings back the animated character.

A **Ball** joint's limits hold each axis within the range, measured from
the pose the scene places both objects in. Scenes whose Ball joints had
limits that were ignored before now keep to them. While a bone of a
[Two Bone IK](animation.md#reach-a-target-with-two-bone-ik) chain has a
Dynamic body, the IK lets that chain go.

Open the [ragdoll sample](../../examples/content/ragdoll/README.md): the
runner runs into a swinging log and goes limp. In **Get Up** in the same
folder it gets up again and runs on. The colliders keep the bone's rotation.

### Get up again

Two clips are enough: one that rises from lying face down and one from lying
face up. Give each a state in the Animator, with a transition to standing or
running at its end. [Put them in a group](animation.md#put-states-in-a-group)
to need only one transition for both.

When the character has lain still for a moment, a script does four things in
one tick, in any order:

1. Ask where the body is: `local body = animator:body_pose()` gives the
   ground under the hips, the way the body faces and whether it lies on its
   `"front"` or `"back"`.
2. Move the character's object to `body.ground` with `body.rotation`. The
   bones stay where they lie.
3. Set every bone's `body_type` back to `"kinematic"`.
4. Call `animator:play_from_pose(state, 0.5)` with the state for that side.

The character is drawn in the fallen pose once more and then blends into the
clip over half a second. It works from any pose, so it also fits a character
that a script or a Timeline posed. A get-up clip looks best when it starts
near the pose bodies come to rest in, with the hips over the clip's origin.
Each bone turns the short way into the clip, and nothing keeps it off the
ground: an arm that lay far from the clip's may pass through the floor for a
moment.
[The Animator API](../LUA-API.md#get-up-from-a-pose) lists what each call
returns and what ends the blend early.

### Let an arm go loose

A character with a ragdoll can keep running while physics has one arm. In a
script, `animator:set_loose(arm, 1)` gives the bone `arm` and all below it to
physics; `animator:set_loose(arm, 0)` gives them back. Between 0 and 1 the
bones are pulled to the animation, so a hit is: let go, push, and lower the
weight over a second.

```lua
animator:set_loose(arm, 1)
arm:component("RigidBody"):add_impulse({4, 1, 0})
animator:set_loose(arm, 0, {seconds = 0.8})
```

A script cannot be on a bone that an Animator moves, so hear the hit in
`on_collision_enter` on the thing that hits: `other` is the bone. The [Windy
Yard sample](../../examples/content/windy-yard/README.md) does this with a
thrown ball, and has a fan with a [Wind Zone](#blow-with-a-wind-zone).

The bodies stay **Kinematic** in the Inspector. A Rigid Body's **Mass** and
**Angular Damping** set how heavily the loose part swings.
[The Animator API](../LUA-API.md#let-part-of-a-character-loose) lists what
happens to IK, layers, skins, saves and network games.

## Drive a car with a Vehicle

A **Vehicle** turns a Dynamic Rigid Body into a car that rolls on ray-cast
wheels with springs. The car's forward is the object's forward, `-Z`, and
its up is `+Y`, so model or turn the body to face `-Z`.

1. Give the car's object a **Rigid Body** (Dynamic, with its real mass)
   and a box **Collider** for the body, then choose
   **Add Component → Vehicle**. It starts with four wheels for a car about
   1.6 m wide with a 2.6 m wheelbase, the front pair steering and the rear
   pair driving, and an **Engine** with five gears.
2. Each wheel's **Position** is the top of its spring, in the object's own
   space. The tyre hangs **Rest Length** below it. **Stiffness** (N/m) and
   **Damping** (N·s/m) set the spring; the defaults suit a 1,000 kg car.
   **Grip** is how hard the tyre can push before it slides, as a share of
   its load. **Add Wheel** and **Remove** change the list, up to eight.
3. To show a wheel, make a child object of the car (a cylinder, or a
   wheel from your model) at the wheel's centre and pick it as the wheel's
   **Object**. In Play it rides the spring, steers and spins. A wheel
   object cannot hold a Rigid Body or a blocking Collider: the wheels are
   rays, not colliders.
4. Drive it from a [script](scripting.md) with the
   [Vehicle API](../LUA-API.md#vehicle):

   ```lua
   local car = host.self:component("Vehicle")
   car.throttle = host.axis("drive")  -- -1 reverse .. 1 forward
   car.steer = host.axis("steer")     -- positive turns right
   car.brake = host.button("brake").held and 1 or 0
   ```

### Engine and gears

With **Engine** on, the car pulls with an engine's torque through a
gearbox, as Unreal's Chaos Vehicle does:

- **Torque Curve** is the engine's torque in newton-metres (value) at each
  RPM (time); click it to edit its keys. The revs follow the driving
  wheels' speed through the current gear, held between **Idle RPM** and
  **Max RPM**, and the engine stops pushing at Max RPM.
- The force at each driving wheel is the torque times the gear's ratio
  times **Final Drive**, shared between the driving wheels and divided by
  the wheel's radius. **Add Gear** and **Remove Gear** change the forward
  gears, up to eight; **Reverse Ratio** is the reverse gear's.
- Shifting is automatic: up a gear at **Shift Up RPM**, down at **Shift
  Down RPM**, and the engine does not push for **Shift Time** after each
  change. A shift only happens when the new gear's revs land between the
  two, so it does not hunt. Negative throttle near a standstill selects
  reverse, positive selects first, and throttle against the gear brakes.
- The top speed is set by Max RPM in the top gear: Max RPM times 2π / 60
  divided by the top gear ratio and Final Drive, times the wheel radius.
  The default engine gives about 6,000 N in first gear, like the default
  Max Engine Force, and tops out near 80 m/s on a 0.35 m wheel.

Scripts read `car.rpm` and `car.gear` (to pitch an engine sound, for
example), hold `car.handbrake = true` to lock the wheels that do not
steer, and can set `car.automatic = false` and call `car:shift(gear)` to
shift by hand.

Without an Engine, **Max Engine Force** is shared between the driving
wheels and the car speeds up for as long as you press. The Rigid Body's
**Linear Damping** then gives the car its top speed: the engine force
divided by mass times damping, 6 m/s for the defaults with damping 1. A
parked car falls asleep, and any throttle wakes it.

Open the [vehicle sample](../../examples/content/vehicle/README.md): a
buggy with a four-gear engine on a course with a ramp and bumps, driven
with the keys or a gamepad, with an engine sound that follows the revs
and a camera that follows the car. There are no clutch, differentials,
anti-roll bars or tyre models yet.

## Set up a character or a sensor

1. For a character, select an object without a Rigid Body and choose
   **Add Component → Character Controller**. Adjust **Radius** and
   **Height** to fit the character. **Step Height**, **Slope Limit**,
   and **Snap To Ground** control how it follows the ground.
2. For an overlap area, add a **Collider** and set **Role → Sensor**.
   **Blocker** is for solid contact, while **Sensor** reports overlaps.
3. Attach a [Lua script](scripting.md) to respond to physics. The
   [Lua API](../LUA-API.md#script-lifecycle) lists collision and trigger
   callbacks and the [Controller API](../LUA-API.md#charactercontroller) shows movement calls.

Each callback runs once when two things meet and once when they part.
Collecting a coin, spawning a bullet, switching an object off or editing a
value in the Inspector during Play leaves every other contact alone. See
[When a contact begins again](../LUA-API.md#when-a-contact-begins-again).

To find everything inside an area from a script, call
`host.overlap_all` with a sphere, box or capsule. It returns each object
inside once, in Hierarchy order, and takes the same `layers`,
`include_sensors`, `exclude_self` and `exclude` options as
`host.raycast`:

```lua
local inside = host.overlap_all({type = "box", half_extents = {2, 1, 2}}, {0, 1, 0},
    {layers = {"Pickup"}, include_sensors = true})
for _, hit in ipairs(inside) do host.log(hit.object_id) end
```

It lists up to 256 objects and raises an error past that; see
[Physics queries](../LUA-API.md#physics-queries-and-kinematic-sphere-movement).

Terrain, sculpting, ground textures and foliage have their own page: [Make a terrain](terrain.md).

## Paint foliage on terrain

Foliage painting moved to [Paint foliage on terrain](terrain.md#paint-foliage-on-terrain).

## Walk an object to a place

1. Give the ground and every obstacle a **Collider**. Leave them without a
   Rigid Body, or use a **Static** one.
2. Select the object that should walk and choose **Add Component → Nav
   Agent**. **Speed** is in units per second. **Radius** is the room it
   keeps from walls and ledges, so an opening must be about 0.4 units
   wider than the agent. **Slope Limit** is the steepest ground it climbs.
3. In a [Lua script](scripting.md), send it somewhere and read how it is
   doing:

   ```lua
   local agent = host.self:component("NavAgent")
   agent:set_destination({4, 0, -5})
   if agent.status == "arrived" then host.log("there") end
   ```

Agents keep clear of each other: two that meet step round one another,
and a group sent to one spot gathers round it, each reporting `arrived`
when its place is taken. Untick **Avoid Other Agents** for one that should
ignore the rest. The ground follows colliders that
[move during Play](#change-the-level-during-play). For a door or crate
that moves all the time, use a
[Navigation Obstacle](#go-round-a-moving-door-or-crate). Open the
[navigation sample](../../examples/content/navigation/patrol.scene.json)
for a patrol around three walls, and see the
[NavAgent API](../LUA-API.md#navagent) for every field.

To see where a **Nav Agent** can walk, open the Scene view's **View
Presets → Physics Diagnostics** and tick **Walkable Ground**. Blue lines
outline the ground an agent can stand on, with the gap it keeps from walls
and edges, and a destination outside them is one it will refuse. The
outline follows your edits: move a wall and it redraws a moment later.
While editing it uses the scene as you built it, so a script that moves
obstacles when Play starts is not reflected until you press **Play**; in
Play the lines show the ground agents walk on once one has asked for a
path, and follow it as it changes. With several agent sizes, each size gets its own outline.

### Change the level during Play

Lower a bridge, open a wall or drop a crate from a script or a Timeline,
and the ground follows by itself. The object needs a **Collider** and no
Rigid Body, or a **Static** one. Agents whose way is now blocked, or can be
shorter, find a new one; an agent that found no way sets off when one
opens; an agent whose floor is gone stops where it is. An agent a block
comes down on is not lifted onto it: it walks out by the nearest ground
within 2 units at the height it stood at, or stops if there is none.

The game does not wait for the new ground. It takes effect a few ticks
after the change, up to half a second when much of a large level changes,
and agents use the old ground until then. The number of ticks depends only
on the level, so a Play Check gives the same result on every computer. A
script hears of a change with `on_nav_changed`, and can ask
`host.nav.up_to_date()`, which stays `false` for as long as any fixed
collider keeps moving; see
[Ground that changes](../LUA-API.md#ground-that-changes). Give what moves
all the time a [Navigation Obstacle](#go-round-a-moving-door-or-crate)
instead of leaving its collider to the ground.

A Dynamic or Kinematic body is never ground or a wall. Give it a Navigation
Obstacle to have agents go round it. Agents do not ride on moving
platforms. An object moved far out of the level makes the grid larger for
every agent, and above 102 units a side coarser: switch it off instead.

Open the [Drawbridge](../../examples/content/drawbridge/README.md) sample: a
walker waits for a bridge to come down and a wall to fall.

### Walk under roofs and across bridges

An agent walks on every solid surface with at least 2 units of clear
height above it, so it passes under a roof, an arch or a canopy and over a
bridge while others walk beneath. A gap lower than 2 units, such as the
space under a table, counts as solid. Join floors with ramps and stairs no
steeper than the agent's **Slope Limit**; no link is needed. The height of
a destination chooses the floor: `{4, 0, 6}` is the ground and `{4, 3, 6}`
a deck 3 units up at the same place. Agents more than 2 units apart in
height do not step round each other. **Walkable Ground** outlines each
floor at its own height. Floors inside one Mesh collider count as one
solid; give each floor its own collider. Open
[Stacked Floors](../../examples/content/stacked-floors/README.md): one
agent walks the path under the bridge while the other crosses it and
climbs to the upper floor.

## Cross a gap

1. Select an object and choose **Add Component → Navigation Link**.
2. Place **Start** and **End** on the two banks. Their XYZ coordinates are local to the link object. Leave enough walkable ground around each endpoint for the agent's radius. The selected link shows the crossing arc and its direction in Scene. If an endpoint fails to bind, its Inspector warning identifies the affected agent size.
3. Set **Arc Height** in world units above the straight line between the banks. Enable **Bidirectional** to allow return trips.
4. Give a Nav Agent a destination across the gap through Lua or an AI Controller. The agent walks to the start, crosses at its horizontal speed and resumes walking on landing. Pausing freezes the crossing. A stop or destination change requested during a crossing takes effect on landing.

Try [Bridge Delivery](../../examples/content/bridge-delivery/README.md). Call the carrier across the broken bridge, then enable **Bidirectional** to send it back. A Navigation Link describes a fixed crossing between two points on the baked ground; each end binds to the floor within 0.3 units of its height.

## Make ground slow or blocked

1. Select an object and choose **Add Component → Navigation Area**. The
   area is a box: **Center** and **Size** are local to the object, so it
   moves, turns and scales with it.
2. Set **Cost**. Each unit an agent walks inside counts as this many when
   it picks a route, from 0.1 to 100. Above 1 agents go round when that is
   shorter in cost, below 1 they prefer the area. Agents walk at the same
   speed either way.
3. Tick **Blocked** to take the ground away entirely, as a wall would. An
   agent keeps its radius from the box.

Where areas overlap, **Blocked** wins, otherwise the highest cost applies.
Every agent sees every area. During Play a script can change an area
through `Object:component("NavArea")`: `set_cost`, `set_blocked` and
`set_enabled`. Agents that are walking find their route again, 16 each
tick. Tick **Navigation Paths** in Physics Diagnostics to see the areas
tinted by cost and each agent's path while playing.

A script can also ask about a route before sending anyone:

```lua
local path = host.nav.path(host.self.transform.translation, {6, 0, -6})
if path and path.status == "complete" then host.log(path.length) end
```

`host.nav.nearest` finds the walkable point nearest a position and
`host.nav.reachable` says whether there is any route; see
[Path queries](../LUA-API.md#path-queries). Open the
[slow ground sample](../../examples/content/navigation/slow-ground.scene.json):
the walker measures the walk to two goals, picks the nearer and goes round
the mud.

## Go round a moving door or crate

1. Select the door, gate or crate and choose **Add Component → Navigation
   Obstacle**. It cannot go on an object with a Nav Agent.
2. Choose **Shape**: **Box** with a **Size**, or **Cylinder**, upright
   along the object's Y axis, with a **Radius** and **Height**. **Center**
   is local to the object, so the shape moves, turns and scales with it;
   an unequal X and Z scale makes a cylinder an ellipse.
3. Move the object during Play with a script or a Timeline.
   The ground under the shape, and within an agent's radius of it, is gone
   for agents while it is there, as a Blocked Navigation Area's is.

**Move Threshold** (0.1 by default) is how far any part of the obstacle
must move before agents' ground is updated, so a crate that only shifts a
little costs nothing. Turning the component on or off, or calling
`Object:component("NavObstacle"):set_enabled(...)` from a script, always
updates it. The obstacle's own colliders, and its children's, are never
ground or walls, so a closed gate's collider leaves no hole once the gate
slides away.

When an obstacle changes, a walking agent finds a new route if its way
ahead is now blocked, if its route crosses a Navigation Link, or if ground
the obstacle left lies near its way ahead, so it can take the shorter way.
Other agents keep their path. An agent that found no route, for example
one shut in behind a closed gate, tries again when an obstacle opens
ground. Agents do not steer round an obstacle that arrives on top of
them; it should only cover ground they can walk out of within 2 units.
At most 32 obstacles apply at once; the rest are left out with one
Console warning. **Walkable Ground** in Physics Diagnostics shows the hole
an obstacle makes, while editing and in Play, and the selected obstacle's
shape is outlined in the Scene view. Open the
[sliding gate sample](../../examples/content/navigation/sliding-gate.scene.json):
a gate slides across the walker's way and back, and the walker goes round
it and arrives.

## Patrol or pursue without a script

1. Give your destinations and visitor distinct **Tags** in the Inspector.
   Give the ground and walls colliders.
2. Select the guard and choose **Add Component → AI Controller**. Rot adds
   a **Nav Agent** in the same Undo step if the guard needs one.
3. Use **Add State** to set up the route. Choose **Move To** and pick a
   **Target Tag** for each leg, then set the **Entry State**. Use **Wait**
   for states where the guard should stop.
4. Add an **Arrived** transition from each patrol leg to the next. Put
   **Target Within** above it to give pursuit priority. On the pursuit
   state, use **Target Outside** to return to patrol. Set the release
   distance greater than the acquire distance so a guard near the
   boundary stays in the same state.
5. Press **Play** and select the guard. Under **Play Values → AI
   Controller**, **Current State** shows the committed decision.

Transitions are checked from top to bottom starting on the tick after a
state begins. **After** counts scaled game seconds. **Arrived** and
**Unreachable** report the movement started by the current state.
Tag rules use the nearest active object with that tag in world space and
break ties in scene order. The guard ignores its own tags. If no object
matches, **Target Within** is false, **Target Outside** is true and **Move
To** reports **Unreachable**. A tag can refer to a target that appears
later in the game. For a moving target, **Move To** refreshes the path when
the destination shifts at least 0.25 units, up to four times per scaled
second.

Use the **Move Up** and **Move Down** buttons to change priorities. If you
remove a state, the entry and transitions that used it point at the
first remaining state. Use **Next State** on a transition to choose
another destination.

Open [Guard Patrol](../../examples/content/guard-patrol/guard-patrol.scene.json)
to watch a guard patrol two markers and pursue a visitor around the wall.
The sample uses a Timeline for the visitor and can build from a fresh copy.

## Give an agent a behavior tree

A **Behavior Tree** does the same job as an AI Controller in another
shape, like Unity's Behavior graphs or Unreal's Behavior Tree with a
Blackboard. Use an AI Controller for a few states that hand over to each
other on clear events. Use a Behavior Tree when the agent should always
do the most important thing it can, such as "chase what you can see,
otherwise patrol", or when it needs to remember values. An object has one
or the other, and either needs a **Nav Agent**.

1. Select the guard and choose **Add Component → Behavior Tree**. Rot adds
   a **Nav Agent** in the same Undo step if the guard needs one.
2. Under **Blackboard**, use **Add Key** for each value the tree keeps,
   give it a **Key Name** and choose its **Type**: Number, Boolean, Text,
   Vector or Object.
3. Under **Tree**, choose the root's **Node** and use **Add Node**, **Move
   Up**, **Move Down** and **Remove Node** to build the list. Children are
   indented under their Selector or Sequence. Each change is one Undo step.
4. Press **Play** and select the guard. **Play Values → Behavior Tree**
   shows the **Running Node** by its path, such as `root.children[0]`, and
   each key's value.

Each tick the tree runs from the root:

| Node | What it does |
| --- | --- |
| **Selector** | Tries its children from the top and stops at the first that does not fail. A higher child takes over from a lower one that is running. |
| **Sequence** | Runs its children in order and stops at the first that does not succeed. On the next tick it carries on with the child that was running, and checks the conditions above it again. |
| **Target Within** | Succeeds when the nearest object with the **Target Tag** is within the **Distance**. |
| **Can See** | As Target Within, and one ray from the agent to that object hits nothing else first. The agent's own colliders and those of the object and its children do not block it. **Angle**, **Eye Height**, **Target Height** and **Blocking Layers** narrow it; see below. **Store In** puts the object in an Object key. |
| **Heard Noise** | Succeeds when a noise a script made reached the agent this tick or within the last **Memory** seconds. With a **Noise Tag** it hears only noises made with that tag. **Store In** puts where the noise was in a Vector key. |
| **Blackboard Is Set** | Succeeds when the **Key** has a value. An Object key whose object is inactive counts as unset. |
| **Move To Tag** | Walks to the nearest object with the tag. It runs until the agent arrives, then succeeds; it fails when there is no such object or no path. |
| **Move To** | Walks to the object or position in an Object or Vector **Key**, as Move To Tag. |
| **Find Spot** | Scores points on the ground around the agent by its rules, puts the best in a Vector key and succeeds. It fails when no point passes. |
| **Wait** | Runs for the **Seconds** of scaled game time, then succeeds. |
| **Set Blackboard** | Sets the **Key** to the **Value**, or clears it with **Clear Key**, and succeeds. |
| **Script Check** | Calls the **Function** a Script on the same object offers; `true` succeeds and `false` fails. |
| **Script Task** | Calls the **Function** each tick it runs; it returns `"running"`, `"success"` or `"failure"`. |

**Can See** starts out seeing all round. Lower its **Angle** to give the
agent a cone that many degrees across, centred on its forward. Forward is
its +Z axis, the way a Nav Agent faces when it walks. The angle is measured
on the ground plane, so a target higher or lower is judged by its direction
alone. A target exactly on the edge is inside, and one straight above or
below the agent is never left out by the cone. **Eye Height** is added to
the height of the agent's position, where the ray starts, and **Target
Height** to the target's, where it ends: with the two at head height a
target behind a low wall is seen, and with **Target Height** at 0 it is
hidden. Clear a layer under **Blocking Layers** to see through its
colliders. While the agent is selected the Scene view outlines what each
Can See covers, at eye height.

**Heard Noise** listens for noises scripts make with
[`host.ai.noise(position, radius[, tag])`](../LUA-API.md#noises-for-behavior-trees),
such as a thrown stone landing or a footstep. An Audio Source does not make
one by itself: call `host.ai.noise` where you play the sound if agents
should hear it. A noise reaches every agent within its radius in a straight
line, through walls. When several arrive in one tick the agent takes the
nearest, and a noise in a later tick replaces the one it remembers. Follow
Heard Noise with a **Move To** on the same Vector key to send the agent to
look, and make **Memory** long enough for the walk: when it runs out the
condition fails and the agent goes back to what it was doing.

**Find Spot** picks a place to go, like Unreal's Environment Query System
with a few fixed tests. Give the blackboard a Vector key, choose it in
**Store In**, and follow Find Spot with a **Move To** on that key. It looks
at up to **Points** places spread evenly over a circle of the **Radius**
around the agent, and leaves out those off the walkable ground or with no
route from the agent. Each rule gives a place 0 to 1, times its **Weight**,
and the highest total wins; the place nearer the agent wins a tie.

| Rule | What it scores |
| --- | --- |
| **Agent Distance** | How **Near** the agent the place is, or how **Far** from it: 1 for the best of the places left, 0 for the worst. |
| **Tag Distance** | The same, measured from the nearest object with the tag. |
| **Hidden From** | 1 when a collider is between the nearest object with the tag and the place. |
| **Visible To** | 1 when nothing is between them. |

With **Required** ticked, Hidden From and Visible To leave out the places
that fail them, so no **Weight** is needed. Untick it to have them only
add to the score. The line runs
from the object's position to where the agent's position would be at the
place, so a wall lower than both hides nothing.

Find Spot keeps its answer for the **Interval** and looks again when it is
reached after that. The searches share the budget
[path queries](../LUA-API.md#path-queries) have each tick: when it is spent
the node runs until the next tick with room for the whole search.
[`host.nav.sample`](../LUA-API.md#path-queries) gives a script the same
places to score its own way.

In Play, select the agent to see its Can See cones and the places Find Spot
last looked at, each with its score: the larger green mark is the one it
stored, and a faint dot without a score failed a rule. The Scene view always draws
them, and the Game view while its **Debug Draw** is on.

A Move To that loses to a higher branch stops the agent on that tick,
unless the new branch sends it somewhere else in the same tick. Like an AI
Controller, a moving target's path is refreshed when it shifts at least
0.25 units, up to four times a second. A tree is at most 256 nodes and 32
levels deep. A refusal names the node by its path.

A script reads and writes the blackboard through
[`host.self:component("BehaviorTree")`](../LUA-API.md#behaviortree):
`get(key)` and `set(key, value)`. Scripts run before the tree, so the
tree reads a value a script set in the same tick.

For a task or check of your own, add a Script to the agent that offers a
function in its `functions` table, then add a **Script Task** or **Script
Check** and type the function's name in **Function**. A task is called
with `(properties, host, seconds)`, where `seconds` is how long it has been
running; a check with `(properties, host)`. A missing function, an error,
a function that runs past the instruction budget, or any other answer
fails the node and logs one warning naming its path. See
[Script Task and Script Check](../LUA-API.md#script-task-and-script-check).

### Edit the tree as a graph

Choose **Edit Graph…** on the Behavior Tree card, or **Window → Behavior
Tree**, to see the selected object's tree as boxes: the root at the top
and each node's children below it, left to right in list order. Each box
shows the node's kind and a short summary. Select a box to edit its
fields beside the graph. The graph and the list edit the same tree, and
each change is one Undo step.

- Drag from the pin under a Selector or Sequence to empty space and pick
  a node to add it as the last child.
- Drag a box onto a Selector or Sequence to move it there with its
  children, or left or right past a sibling to reorder it.
- Press **Delete** to remove the selected node and its children. The root
  stays.

Boxes are placed from the tree each time, so the graph saves nothing of
its own. In Play the running node's box is lit and the path to it from
the root marked; the graph cannot be edited until Play stops.

Open [Guard Patrol Tree](../../examples/content/guard-patrol/guard-patrol-tree.scene.json)
to watch a guard patrol two posts, chase a visitor it can see and go back
to its posts when the wall hides it. Its last patrol node is a Script
Task that counts the rounds in the **rounds** key.
[Guard Senses](../../examples/content/guard-senses/guard-senses.scene.json)
gives the guard a cone and a noise to investigate, and the visitor a Find
Spot that hides it behind the wall.

## Control which layers collide

1. Open **Edit → Project Settings → Physics** and name the layers you need.
   **Default** is available in every project.
2. Select an object and choose its **Layer** in the Inspector. For a pickup,
   assign **Pickup** to its sensor object and **Player** to the character.
3. In the **Collision Matrix**, leave **Pickup** and **Player** checked.
   Clear the other Pickup pairs, including Pickup with itself. The change
   applies to the current Play session and is saved with the project.

The matrix controls physical contacts, trigger callbacks, and Character
Controller movement. Set `layers = {"Ground"}` in a Lua query's options
to check only Ground. Explicit query filters work independently of which
layer pairs collide.

Deleting a named layer moves its assigned objects to Default. The editor
shows the number of affected assignments before confirming. Use Undo to
restore the layer and its assignments.

## Inspect physics in Play

In the **Scene** view, open **View Presets → Physics Diagnostics**. If Scene
is using the game camera, open **View Options → Physics Diagnostics**
instead. Enable the overlays you need.

- **Contacts & Controller Hits** shows a solid dot at a blocker contact
  and a ring at a surface the character controller hit during movement.
- **Contact Normals** draws arrows away from the obstacle and toward
  the body or character that received the contact.
- **Sensor Overlaps** marks the sensor center with a diamond while an
  overlap is active.
- **Joint Anchors** shows a square at each world-space anchor and a line
  along a hinge or slider axis.
- **Wheels** draws a line for each Vehicle wheel from the top of its
  spring to where the tyre touches, solid while the wheel is on the
  ground.
- **Navigation Paths** draws each Nav Agent's path from where it stands,
  a ring at its destination and its status above it. Navigation Areas
  are outlined, with their floor tinted by cost, while editing too.
  Navigation Obstacles show as the hole they make in **Walkable Ground**.

Choose a **Layer** or turn on **Selection Only** to limit the overlay to
pairs with a matching endpoint. You can pause Play, read **Physics tick**
in the menu, and step to sample the next accepted simulation state. If
you enable diagnostics while paused, step once to get the first sample.
Changing the collision matrix clears older marks. The next step samples
the new rules. A capture limit message means the tick contained more
physics detail than the overlay could retain.

These overlays are drawn only in the editor's **Scene** view, except
**Navigation Paths**, whose paths the **Game** view shows too. Built games
never draw them. Turn off every overlay to pause collection.

Next, [animate a model](animation.md).
