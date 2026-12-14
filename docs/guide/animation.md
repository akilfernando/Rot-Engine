# Animate a model

Use a GLB with named clips. To follow these steps, copy `runner.glb` from
the [Rot Platformer sample](../../examples/rot-platformer/Assets/runner.glb)
into your project's `Assets/` folder. It has Idle, Walk, Run and Jump clips.

For a rigged mesh, expand **Skin** in the Inspector to see its joint count
and slot order. Tab to a long **Joints** list, then use the arrow keys,
Page Up, Page Down, Home or End to scroll.

## Place the character and preview a clip

1. Select `runner.glb` in **Assets** and click **Place in Scene**.
2. Select the placed **runner** root in **Hierarchy**. The imported
   character comes with its skeleton and **Animator**. Keep the hierarchy
   together so its clips can move the model.
3. In the **Animator**, choose a **Clip**. Use **Loop** for a repeating
   motion and **Playback Speed** to change its speed in Play mode.
4. Open **Preview** and use **Previous Key** and **Next Key** to inspect
   the clip in the Scene view. Click **Exit Preview** when finished.

## Switch clips with a state machine

1. Click **Add State Machine** on the **Animator**. With Runner, the
   **States** section starts with a state for each clip.
2. Choose the starting state under **Entry State**. Check which clip
   each state uses in **States**. Use **+ Add State** to add a state when
   you need another version of a clip.
3. Under **Transitions**, choose **+ Add Transition**. Set the source
   and destination with the two state pickers.
4. For a timed change, enable **Has Exit Time** and set **Exit Time** as
   a fraction of the source clip. **Cross-Fade** sets the blend time in
   seconds.
5. Click **Play** to check the transition. Use **Stop** when finished and
   **File → Save** to keep your Animator settings.

For a character controlled by a Lua script, [the Animator API](../LUA-API.md#animator)
covers setting parameters, firing triggers and choosing states from code.

## Blend idle, walk and run

1. Add a **Float** parameter named `speed` and a state named `Locomotion`.
2. Set the state's **Motion** to **Blend Tree** and choose `speed`. Assign
   Idle, Walk and Run to three rows with increasing thresholds. Match the
   thresholds to the speeds your script sends to `Animator:set_float`.
3. Use Locomotion as the entry state. Keep Jump as a separate state with
   its own transitions.

Between thresholds, both clips share the same phase of the motion. At or
beyond either end threshold, only that end clip plays.

## Blend on two parameters

A character that walks in any direction needs two values, such as the
stick's sideways and forward amounts.

1. Add two **Float** parameters, for example `move_x` and `move_y`, and
   make a Blend Tree on `move_x` as above.
2. Set **Parameter Y** to `move_y`. Each clip row now has **Position X**
   and **Position Y** instead of a threshold. Put Idle at (0, 0), walking
   forward at (0, 1), back at (0, -1), left at (-1, 0) and right at (1, 0).
   **Add Clip** places a new clip at a free position. Two clips cannot
   share a position.
3. Drag the point on the **Blend Point** pad, or focus it and use the arrow
   keys, to see the blend in the Scene view. The point is a preview only;
   the scene does not change. **Preview State** and **Preview Clip** set to
   **Blend** show the same thing.

At a clip's position only that clip plays. Between positions the weights
come from gradient band interpolation, the method Unity calls 2D Freeform
Cartesian: they change smoothly as the point moves, never go below zero and
add up to one. Past the outer clips the furthest clips take all the weight.
Clips on one straight line blend along it like a one-parameter tree. All
the clips keep the same phase, and one loop lasts as long as the clips'
lengths weighted. Clip events come from the clip with the most weight, so
a step event fires once per loop. With root motion the travel is the
weighted sum of the clips' travel.

Set **Parameter Y** back to **None** to return to one parameter: the clips
go back on one line in order of **Position X**.

## Wave while running

1. Place a rig with Run and Wave clips from the same model. Set Run as the
   entry state under **Animator → State Machine**.
2. Open **Layers** and choose **Add Layer**. Name the layer Wave, choose the
   Wave clip, and set **Mask Root** to the shoulder or upper spine. The mask
   includes the chosen node and its descendants. The picker shows source paths
   so you can tell bones with the same name apart.
3. Set **Weight** between 0 and 1. To control it in Play, add a **Float**
   parameter such as `wave`, select it under the layer’s **Parameter**, and set
   it from Lua with `Animator:set_float`. The Animator multiplies the two
   values and clamps the result to 0–1. Leave the parameter at **None** for a
   constant weight.

Each layer loops and overrides only the channels its clip keys inside the
mask. **Move Up** and **Move Down** set the order. A later layer blends over
the pose left by the preceding layers. The layer clock keeps running through
base-state changes and while its weight is zero.

**Preview** scrubs a single clip. Choose **Play** to see the layers together.
The [Runner Wave sample](../../examples/content/runner-wave/) demonstrates
a Wave button that cycles the weight while the character keeps running.
In MCP, describe `scene_components_edit` through `rot_tools` to see the
ordered `state_machine.layers` fields. Use the current asset revision when
changing which clips the Animator uses.

## Add breathing on top

An **Additive** layer adds a clip's movement to whatever plays below it
instead of replacing it. A breathing clip can then lift the chest of a
walking, leaning or idle pose alike.

1. Add a layer with the breathing clip and set **Mask Root** to the chest
   or upper spine.
2. Set **Blending** to **Additive**. **Override**, the default, replaces
   keyed channels as above.
3. **Reference Time** is the moment in the clip whose pose adds nothing.
   It is 0, the first frame, unless you change it.

Each tick the layer works out how far the clip has moved from its
reference pose and adds that, scaled by **Weight**, to every channel it
keys inside the mask. A turn is added on top of the current turn, a move
is added to the current position, and a size change multiplies the
current size. At half weight the turn is half as large. A clip that does
not move adds nothing. Layers apply in list order, after the base motion
and before root motion holds the root bone in place, so an additive layer
does not move the character. Two-bone IK runs after all of them.

## Walk with root motion

Some clips carry their own travel: the root bone walks forward and turns,
so the feet never slide. Let that travel move the object instead.

1. On the **Animator**, tick **Apply Root Motion**.
2. Choose the **Root Bone** whose travel the clip carries. Rot picks a
   bone named Root or Hips first.
3. Under **Moves**, keep **This Object** or pick a parent. Move the object
   with the **Character Controller** so walls and slopes stop it; the tick
   picks the nearest one for you.

In Play the Animator takes the bone's forward and sideways travel and its
turn about the vertical, and moves the chosen object by them each tick.
The bone keeps its height and tilt, so a hip bob still plays, but it stays
where the clip starts. Travel across a loop adds up without a jump, and a
cross-fade or blend tree blends the travel with the pose. Layers do not
add travel. A target with a **Dynamic** Rigid Body is refused when Play
starts; make it **Kinematic** or give it a Character Controller.

A script can turn it off and on with `animator.root_motion` (see
[the Animator API](../LUA-API.md#animator)). Root motion moves the object
before scripts run, so a `controller:move` in the same tick adds to it.
**Preview** and the Timeline pose the bone in place and move nothing.
Open the [Root Motion sample](../../examples/content/root-motion/README.md)
for a figure that walks a path with two turns and stops at a wall. Its
Directions scene blends the same figure on two parameters with breathing
added on top.

## Reach a target with two-bone IK

Make a hand rest on a lever or a foot stay on a step while the clip keeps
playing, as Unity's Two Bone IK constraint does.

1. Select the hand (or foot) bone under the placed model and choose **Add
   Component → Two Bone IK**. The bone's parent and grandparent (forearm
   and upper arm, or shin and thigh) are the two bones it bends.
2. Under **Target**, pick the object the hand reaches for.
3. Under **Pole**, pick an object behind the elbow or in front of the
   knee; the joint bends toward it. With **None** the joint bends the way
   the clip bends it.
4. Set **Weight** below 1 to lean only part of the way, and tick **Match
   Rotation** to turn the hand to the target's rotation too.

The bend shows in Play; the Scene view and **Preview** show the clip's own
pose. In each tick the arm bends after animation, root motion, scripts and
Nav Agents, so it reaches a target that a script moved in that tick. A
target out of reach straightens the arm toward it without stretching it.
Scripts read and set `weight` and read `target` (see
[the Two Bone IK API](../LUA-API.md#two-bone-ik)); they cannot move the
three bones themselves. Open the
[Two Bone IK sample](../../examples/content/two-bone-ik/README.md) for a
runner who keeps a hand on a swinging lever.

## Share clips between characters

A character can play another character's clips, as Unity's Humanoid
retargeting does. Rot bakes a copy of each clip onto the second skeleton
when it imports the model: an arm raised 90° on the first character is
raised 90° on the second, and the hips travel in proportion to its height.

1. Select the model that needs clips in **Assets** and expand **Humanoid**.
   It lists the node each standard bone maps to. A required bone that no
   node matches shows **Missing**, and the model cannot give or take clips
   until it has one.
2. Under **Take Clips From**, choose the model whose clips you want. Its
   bones must all map too, and it must have clips of its own.
3. The import adds a copy of each clip, named after the clip and the model
   it came from, such as "Run (Runner)". **Copies** lists them. They are
   ordinary clips of this model: pick one in the **Animator**, a state
   machine, **Preview**, a Timeline or a built game. A model with no clips
   of its own gets an **Animator** when you place it.

Set **Take Clips From** to **None** to remove the copies; Edit → Undo puts
the setting back. When the source model is re-imported, its copies are
baked again. If the source is missing or its bones do not map, the model
imports without copies and the Console says why. An agent sets the same
list with `retarget_from` in `asset_import_scale`.

Rot matches these 22 bones by name. The 15 required ones are Hips, Spine,
Head, and on each side the Upper Arm, Lower Arm, Hand, Upper Leg, Lower Leg
and Foot. Chest, Upper Chest, Neck, and each side's Shoulder and Toes are
optional. Names from Mixamo (`mixamorig:LeftUpLeg`), Unreal (`thigh_l`,
`spine_01`, `clavicle_l`), Blender (`upper_arm.L`, `shin.L`), 3ds Max Biped
(`Bip01 L Thigh`) and Unity (`LeftUpperArm`) all match. In a skinned model
only the skin's joints count, and the first match in the hierarchy wins.
Numbered spine bones fill Spine, Chest and Upper Chest in order. To pick a
different node for a bone, add a `humanoid` entry to the model's
`.rotmeta` sidecar, such as `"humanoid": {"left_hand": "Armature/hips/…/wrist_l"}`,
with the node's full path.

What the copy carries:

- Each mapped bone turns in the world as the source bone turns from its
  rest pose, so bones with different axes still move the same way.
- The hips move as the source hips do, scaled by the ratio of the two rest
  hips heights. Every other bone keeps its own rest length.
- A bone that maps to nothing, such as an extra spine bone or a twist
  bone, keeps its rest pose.

Limits:

- Both characters need the same rest pose. A T-pose model and an A-pose
  model give arms that point differently.
- Fingers, eyes, jaw and twist bones are not carried.
- Feet can slide or sink when the legs differ in length; there is no foot
  placement pass.
- The copy is baked at import, not while the game runs, and is never
  mirrored.
- Only a model's own clips are copied; `.anim.json` clip files are not.

Open the [Retarget sample](../../examples/content/retarget/README.md) for a
Mannequin of boxes, with Unreal bone names and its own proportions, running
beside the Runner on the Runner's clip.

## Add a footstep event

Open **Events** on Locomotion and add a marker at the point where the foot
lands. The marker time is a fraction of the clip. Select Walk or Run for
the event so it fires only when that clip has the greatest weight.
In **Preview**, choose the state and clip to see its event markers on the
scrubber.

Attach a Lua script to the object that owns the Animator and implement
`on_animation_event(transform, props, name, host)`. For example, Canopy
Crossing uses that callback to play its footstep AudioSource.
See the [Lua lifecycle reference](../LUA-API.md#script-lifecycle).

If a clip goes missing after editing the source model, select the GLB
in **Assets**, check its import warnings, and reimport it. Place the model
again if the clip needs nodes that are missing from the placed hierarchy.

Timelines and camera sequences have their own page: [Direct with a timeline](timeline.md).

Next, [play and build](play-and-build.md).
