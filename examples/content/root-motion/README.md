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

`make_walker.py` builds `Assets/Walker.glb` and this scene with the Python
standard library. Change the route or the figure there and run it again.
