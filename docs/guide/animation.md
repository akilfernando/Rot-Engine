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

Next, [play and build](play-and-build.md).
