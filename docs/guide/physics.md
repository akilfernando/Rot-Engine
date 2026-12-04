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

## Constrain a body

1. On the cube with a **Dynamic** Rigid Body, choose **Add Component →
   Joint**.
2. Use **Joint Type → Fixed** and leave **Connected Body** on
   **World Anchor** to hold the body in place. **Anchor** is on the cube,
   and **Connected Anchor** is the point it connects to.
3. Use the **Connected Body** dropdown to join it to another body in the
   scene instead. Press **Play** again to test the connection.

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
runner runs into a swinging log and goes limp. There is no getting up or
blending back to the animation yet, and the colliders keep the bone's
rotation.

## Drive a car with a Vehicle

A **Vehicle** turns a Dynamic Rigid Body into a car that rolls on ray-cast
wheels with springs. The car's forward is the object's forward, `-Z`, and
its up is `+Y`, so model or turn the body to face `-Z`.

1. Give the car's object a **Rigid Body** (Dynamic, with its real mass)
   and a box **Collider** for the body, then choose
   **Add Component → Vehicle**. It starts with four wheels for a car about
   1.6 m wide with a 2.6 m wheelbase: the front pair steers and the rear
   pair drives.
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

**Max Engine Force** is shared between the driving wheels; with nothing to
hold it back the car speeds up for as long as you press. The Rigid Body's
**Linear Damping** gives the car a top speed: the engine force divided by
mass times damping, 6 m/s for the defaults with damping 1. A parked car
falls asleep, and any throttle wakes it.

Open the [vehicle sample](../../examples/content/vehicle/README.md): a
buggy on a course with a ramp and bumps, driven with the keys or a
gamepad, with a camera that follows it. There are no gears, engine curve,
differentials, anti-roll bars or tyre models yet.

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
   ground and dark pixels are low. Up to 257 by 257 pixels are used.
2. Open the image's **Asset Actions** and choose **Create Terrain**, or
   select it and choose **Assets → Create → Terrain from Selected Image**.
   A `.terrain` file appears beside it and imports as a mesh, 64 by 64
   units and 8 high.
3. Create an object and set its Mesh Renderer **Geometry** to that mesh.
   Scale the object to change the terrain's size and height.
4. Add a **Collider** with **Shape → Mesh** to make it solid. Bodies rest
   on it, and a [Nav Agent](#walk-an-object-to-a-place) walks its gentle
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

## Paint the ground with textures

1. Give the terrain a material. Its **Base Color** map is the ground
   everywhere at first. Under **Terrain Layers** in the material editor,
   choose up to three more textures, for example dirt and rock. The
   **Tiling** field beside each one multiplies the material's **Tiling**
   for that layer: at 0.25 rock repeats a quarter as often, so it reads
   four times larger than the grass. The Base Color layer keeps the
   material's Tiling.
2. In **Tools → Sculpt Terrain**, choose **Paint** and pick a **Layer**,
   named after its texture file. The Base Color texture is the first.
3. Drag to paint. **Strength** from 0 to 1 is how far one stamp moves the
   ground toward that layer, most at the ring's centre. Painting the base
   layer takes the others away.

The layers blend smoothly in the Scene view, the Game view, Play and a
built game when the scene uses **Surface HDR**; Legacy SDR shows the Base
Color map only. The paint is stored in the `.terrain` file, and **Edit →
Undo** takes back a paint stroke, a **Paint Terrain** step, like any other. A connected AI app sets
layers with `terrain_layers` and their tiling with `terrain_layer_tiling`
in `scene_material_set`, and paints with `terrain_sculpt` mode `paint`
and `layer` 0 to 3. The terrain sample has a dirt path painted between its
two patrol goals, and its rock repeats at a quarter of the ground's
Tiling.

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

Open [Foxglove Ridge](../../examples/content/foliage/foxglove-ridge.scene.json)
to try a painted grove using one Bayberry mesh and material.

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
ignore the rest. The agent walks on the highest solid surface under it, so
it cannot go under a roof or a bridge yet, and it does not avoid moving
obstacles that are not agents. Open the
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
Play the lines show the ground agents have baked once one has asked for a
path. With several agent sizes, each size gets its own outline.

## Cross a gap

1. Select an object and choose **Add Component → Navigation Link**.
2. Place **Start** and **End** on the two banks. Their XYZ coordinates are local to the link object. Leave enough walkable ground around each endpoint for the agent's radius. The selected link shows the crossing arc and its direction in Scene. If an endpoint fails to bind, its Inspector warning identifies the affected agent size.
3. Set **Arc Height** in world units above the straight line between the banks. Enable **Bidirectional** to allow return trips.
4. Give a Nav Agent a destination across the gap through Lua or an AI Controller. The agent walks to the start, crosses at its horizontal speed and resumes walking on landing. Pausing freezes the crossing. A stop or destination change requested during a crossing takes effect on landing.

Try [Bridge Delivery](../../examples/content/bridge-delivery/README.md). Call the carrier across the broken bridge, then enable **Bidirectional** to send it back. A Navigation Link describes a fixed crossing between two points on the baked ground layer.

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

Choose a **Layer** or turn on **Selection Only** to limit the overlay to
pairs with a matching endpoint. You can pause Play, read **Physics tick**
in the menu, and step to sample the next accepted simulation state. If
you enable diagnostics while paused, step once to get the first sample.
Changing the collision matrix clears older marks. The next step samples
the new rules. A capture limit message means the tick contained more
physics detail than the overlay could retain.

These overlays are drawn only in the editor's **Scene** view. Turn off
all five overlays to pause collection.

Next, [animate a model](animation.md).
