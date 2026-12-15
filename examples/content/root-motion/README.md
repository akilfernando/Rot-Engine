# Root Motion

Open [Route](route.scene.json) and press **Play**. The box figure walks the
yellow line: 4.8 m ahead, a turn to its left, 3.6 m across, a turn to its
right, then on towards the brick wall, where it stops.

Nothing scripts the walk. The figure's **Route** clip moves its `Root` bone
along the whole path. Select **Walker Figure** and look at its **Animator**:
**Apply Root Motion** is ticked, **Root Bone** is `Root`, and **Moves** is
**Walker Body**, the parent object with the Character Controller. Each tick the
Animator takes the bone's travel and turn out of the clip and moves Walker Body
by it through the controller, so the wall stops it. The bone itself stays
where the clip starts; the legs, arms and hip bob still play.

Untick **Apply Root Motion** and press **Play** again: the figure walks the
same path, but the bone carries it, Walker Body stays at the start, and it walks
through the wall.

## Directions

Open [Directions](directions.scene.json) and press **Play**. The figure walks
on the spot, and every two seconds `Assets/steer.lua` moves its blend point:
standing, forward, right, back, left, then half forward and half right.
Select **Walker Figure** and look at its **Animator**: the Move state is a
Blend Tree on `move_x` with **Parameter Y** `move_y`, and its five clips sit
at (0, 0), (0, 1), (0, -1), (-1, 0) and (1, 0). The clips last from one to
two seconds; the blend keeps them in step.

The Breathe layer is **Additive** with **Mask Root** on `Torso`: the chest
and arms rise and fall on top of every direction. Its clip also lifts the
hips, but they are outside the mask, so they stay put. Set the `breathe`
parameter to 0 under **Play Values** to stop it.

Stop Play and drag the point on the **Blend Point** pad under the Move state
to see any blend in the Scene view without changing the scene.

## Climb

Open [Climb](climb.scene.json) and press **Play**. The figure walks up to a
0.5 m ledge, pulls itself up and walks on over it, then stands on top.

The Climb clip lifts the `Root` bone as well as moving it forward. Select
**Walker Figure**: under **Apply Root Motion**, **Include Height** is ticked,
so the rise moves Walker Body up through its Character Controller and the bone
holds its starting height. The clip plays on the Climb layer, whose **Mask
Root** is `Root`, over an Idle base state; a layer whose mask holds the root
bone moves the object as the base layer would. After the climb,
`Assets/climb.lua` sets the `climb` parameter to 0 and the figure stands.

Untick **Include Height** and press **Play** again: the bone rises inside the
figure, Walker Body stays on the floor and the ledge stops it.

`make_walker.py` builds `Assets/Walker.glb`, `Assets/steer.lua`,
`Assets/climb.lua` and the three scenes with the Python standard library.
Change the route, the figure or the clips there and run it again.
