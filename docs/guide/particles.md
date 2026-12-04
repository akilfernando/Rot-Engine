# Add particle effects

A **Particle System** emits many small billboards for smoke, sparks, dust,
rain and similar effects.

## Look at the fountain

1. Open `fountain.scene.json` from the
   [fountain sample](../../examples/content/particle-collision/fountain.scene.json).
2. Select **Fountain** in the **Hierarchy**. The Scene view previews its
   sparks while it is selected.
3. In its **Particle System**, open **Main**, **Emission** and **Shape** to
   see how fast, how many and in which cone the sparks leave.
4. Open **Collision**. **Collide With World** is on, so in Play the sparks
   bounce on **Floor** with the **Bounce** and **Lifetime Loss** shown.

## Make your own effect

1. Select an object and choose **Add Component → Particle System** in the
   **Inspector**. In **Main**, set the lifetime, speed, size, simulation
   space and maximum particle count. Local particles follow the object.
   World particles stay where they were emitted as the object moves.
   **Drag** makes particles lose speed as they go, so smoke hangs and
   sparks stall; with **Gravity Modifier** they settle to a steady fall.
   **Force** is a steady push in any direction, for wind or lift: it
   follows the object's axes in Local space and the world's in World.
2. In **Emission**, set a rate or add timed bursts. Choose a cone, sphere
   or box in **Shape**. Use **Color over Lifetime** and **Size over Lifetime**
   to fade particles or change their size.
3. In **Renderer**, choose Alpha or Additive blending and an optional
   Base Color texture. With the default texture setting, particles render
   as soft billboards.
4. To make particles land on the level, open **Collision** and turn on
   **Collide With World**. In Play they hit solid colliders: **Bounce** is
   the share of speed kept after a hit, and **Lifetime Loss** the share of
   a particle's life each hit costs, so 1 ends it on contact. **Radius
   Scale** is the share of a particle's drawn size that collides: at 1 its
   edge rests on the surface, at 0 its centre does. Triggers do
   not stop particles, and the Scene preview does not collide. The
   [fountain sample](../../examples/content/particle-collision/fountain.scene.json)
   bounces sparks on a floor.
5. Select the object to preview its particle systems in **Scene**.
   **Pause** holds the current frame and **Restart** starts the effect
   from time zero. Use **Play** to see the effect with the rest of the
   game. Temporary changes made in **Play Values** can be applied to the
   scene from the Inspector.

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

- Particles collide only in Play. The Scene preview passes through
  surfaces, and triggers do not stop particles.
- There is no sphere cast for collision and no callback when a particle
  hits something.
- There are no sub-emitters and no trails.
- **Color over Lifetime** holds two to four keys.
