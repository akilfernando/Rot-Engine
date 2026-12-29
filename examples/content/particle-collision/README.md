# Particle Collision

Four Particle System scenes. The [particles guide](../../../docs/guide/particles.md)
walks through each one.

## Fountain

Open `fountain.scene.json` and select **Fountain**. The Scene view previews
its drops bouncing on **Floor**, as they do in Play. In its **Particle
System**:

- **Size over Lifetime** has **Size Curve** on. Each drop starts at 0.6
  times its **Start Size**, swells to 1.4 times by 15% of its life and
  shrinks to 0.4 times by its end. Click the **Size Multiplier** strip to
  open the curve editor.
- **Collision** has **Collide With World** on. A hit keeps 60% of a
  drop's speed and costs a quarter of its lifetime, so a drop splashes a
  few times and ends.

Press **Play**. `Assets/floor-hits.lua`, a script on **Fountain**, defines
`on_particle_hit`. For each hit whose `hit.object_id` is `floor` it adds
one to a count and shows it in **Floor Hits**, top left. A hit is heard
in the tick after it happens, so the count is the same each Play and in
a built game.

## Brazier

Open `brazier.scene.json`. **Flame** plays the flame texture as a 4 by 2
sprite sheet over each particle's life. **Sparks** spin both ways and
draw trails.

## Fireworks

Open `fireworks.scene.json`. Where **Launcher**'s rocket ends, its **Death**
sub emitter makes **Burst** emit 80 sparks. **Smoke** curls with **Noise**.

## Quarry

Open `quarry.scene.json` and press **Play**. Every three seconds **Blast**
throws 70 rocks: its **Render As** is **Mesh**, so they are lit, cast
shadows, tumble and bounce on **Ground**. **Dust** beside it is a Billboard
system.

**Sun** and **Lamp** each have a **Lens Flare**. `Assets/swing.lua` carries
**Lamp** from side to side behind **Wall**, and its flare fades out and in as
the wall hides it. One of the lamp's elements draws `Assets/flare-star.png`.

`make_quarry.py` writes the scene, the rock and the star. `make_textures.py`
draws the flame and spark textures with the Python
standard library.
