# Windy Yard

Open [Windy Yard](windy-yard.scene.json) and press **Play**.

A wooden dummy marches on the spot. Every four seconds a ball hits its near
arm: the arm goes limp, swings with the blow and is drawn back into the march
over about a second, while the rest of the dummy never stops. On the left a
fan runs for six seconds and rests for three. While it runs, the grass leans,
the smoke bends and falling leaves are carried across the yard.

## The arm

The dummy is an **Animator** over plain objects. Each bone has what
**Component → Create Ragdoll** adds: a **Kinematic** Rigid Body, a Collider
and a Joint to the bone above. `Assets/ball_hit.lua` is on the ball, since a
script cannot be on a bone that an Animator moves. When the ball hits the arm
it calls `animator:set_loose(arm, 1)`, gives the bone the blow, and calls
`animator:set_loose(arm, 0, {seconds = back})`. Select **Ball** to change
**Back** and **Push**.
See [Let an arm go loose](../../../docs/guide/physics.md#let-an-arm-go-loose).

## The wind

Select **Fan Wind**, under **Fan**, to see the box its **Wind Zone** blows in.
`Assets/fan.lua` switches that object on and off. What the wind moves is set on
each thing: **Wind Response** on **Grass**, **Wind** on **Smoke**'s Particle
System and on each leaf's Rigid Body. The scene has a light breeze of its own
too, under **Edit → Scene Display**; the fan's wind adds to it.
See [Blow with a Wind Zone](../../../docs/guide/physics.md#blow-with-a-wind-zone).

`make_yard.py` writes the dummy's bones and clip into `Assets/Dummy.glb`, and
the scene. Everything here is made by that script.
