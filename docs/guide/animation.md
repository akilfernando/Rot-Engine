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
for a figure that walks a path with two turns and stops at a wall.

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

## Move objects with a timeline

A Timeline moves doors, lifts, platforms and cameras through poses you
key, with no script.

1. Create an empty object to hold it and choose **Add Component →
   Timeline**. Set **Duration**, and tick **Loop** for motion that repeats.
2. Choose **Add Track** and pick the object to move as its **Track
   Target**. The track starts with one key at 0 holding the object's
   present pose.
3. Move the object in the Scene to where it should be next, then choose
   **Add Key**. The key lands one second after the last; open it to change
   its **Time**. **Use Target's Pose** copies the object's present pose
   into a key you already have.
4. Set a key's **Ease** to shape the stretch to the next key: **Linear**,
   **Smooth** to start and stop gently, or **Step** to hold and jump.
5. The sheet under the settings shows when things happen: a ruler in
   seconds, a row for each track and for each list below, a diamond for
   every key and entry, and a bar for each activation. Click or drag in
   the ruler, or choose **Preview**, to see the objects at that moment in
   the Scene view. **Previous Key** and **Next Key** jump between keys.
   The scene is not changed, and physics does not run, so only the
   timeline's targets and their children move. **Exit Preview** or
   Escape ends it.
6. Drag a mark to change its time; a key stays between its neighbours.
   Drag an activation bar to move it, or one of its ends to resize it.
   Escape during a drag puts the mark back, and **Undo** reverses a drag
   in one step. The preview stays open while you edit the timeline.
7. Press **Play**. A timeline plays from the start unless **Play On
   Start** is off.

With the keyboard, Tab to the sheet. Left and Right move the playhead
one frame; Ctrl+Left and Ctrl+Right jump to the previous or next mark
and select it. Alt+Left and Alt+Right nudge the selected mark one frame,
and Delete removes it. A track keeps its last key. The lists under the
sheet hold the exact values.

To make something happen at a moment, such as a sound or a line of
dialogue, choose **Add Event** under **Events**, set its time and give it
a name. Scripts on the Timeline's object then get `on_animation_event`
with that name when playback reaches it.

Four more lists under **Events** cover the rest of a cutscene, with no
script:

- **Activation** switches an object on from **Start** until **End** and
  off outside its ranges while the timeline plays. Use it for a lamp, a
  prop or an effect that appears for a moment. Its scripts get
  `on_enable` and `on_disable`. It cannot switch the Timeline's own
  object or a parent of it.
- **Audio** plays an **Audio Source** once at its **Time**, at its
  **Volume**.
- **Camera Cuts** makes a **Camera** the active one at its **Time**.
  **Blend** is how many seconds the view takes to move to it; 0 cuts.
- **Animations** starts an **Animator**'s **State** from its beginning
  at its **Time**, so a character can wave at 2 s and walk at 4 s. The
  Animator needs a [state machine](#switch-clips-with-a-state-machine).
  **Cross-Fade** is how many seconds it blends from the state it was in;
  0 switches at once. The Animator's own transitions carry on from there.

Sounds, cuts and animations happen when playback passes them, once per
loop. A seek from a script skips them, as it skips events. A disabled
Audio Source, Camera or Animator is skipped. If you rename or remove a
state, entries naming it show their **State** in the warning colour and
are skipped until you pick another.

Deleting an object also removes the tracks that move it and the entries
that name it or its components. **Undo** brings them all back.

Give a moving platform a **Kinematic** Rigid Body so it carries what
stands on it. A [script](scripting.md) can play, pause, stop and seek a
timeline through the [Timeline API](../LUA-API.md#timeline). Open the
[timeline sample](../../examples/content/timeline/lift-and-door.scene.json)
for a lift that carries a ball, a door that opens, a script that hears
two events, a lamp switched on while the lift is up, a chime, a cut to
a second camera and a walker the timeline switches from idling to
walking and back. Keys hold position, rotation and scale only.

## Direct a camera sequence

Open [Signal Run](../../examples/content/signal-run/README.md), select the
director and choose **Open in Timeline** in its Inspector. The **Window →
Timeline** pane also has a sequence picker. Selecting the cart or a camera in
Hierarchy keeps the director in the pane.

Choose **Show Game** to see the directed shot. Use **Play Preview** to rehearse the
cuts in Edit mode. Click the ruler or type a time under **Playhead** to seek.
Click **Pause Preview** to hold the shot. With the sheet focused, Space toggles
playback and the Left and Right arrows jump between marks. Scroll over the sheet
to zoom around the pointer, middle-drag to pan, or choose **Fit Sequence**.

Drag a camera cut along its track and use **Edit → Undo** to restore it. An
instant cut changes cameras on the first Play tick that reaches its cue.
Seeking to the cue shows that tick. A blended cut moves between the
outgoing and incoming poses. Signal Run switches to the cart at 1.25 s and
starts the return to the wide view at 3.25 s. **Play** on the main toolbar
runs the full game, including scripts and audio. Closing the Timeline ends the
private Game preview.

An AI app can describe `scene_timeline_shot_inspect` through `rot_tools`.
Pass the current scene guards, the Timeline object and component IDs, and
the desired seconds to read the camera IDs, blend weight and pose. Edit
`camera_cuts` through the shared `scene_components_edit` command. Both
editing workflows share Undo and the ordinary scene build.

Next, [play and build](play-and-build.md).
