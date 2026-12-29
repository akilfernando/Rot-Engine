# Particle meshes and lens flares

Package P5B-284. What was built and why.

## Mesh particles

A system set to Mesh draws through the same instanced groups as objects, so
its pieces are lit, cast shadows and take material shaders with no shader of
their own. Their draws are added after the scene's plan is made. A piece has
no plan row, so picking, framing, outlines, bakes, probe captures, LODs and
occlusion culling leave it out, and a scene without mesh particles does no
new work.

- One material draws the whole mesh. A mesh the project no longer has draws
  as a cube, as a Mesh Renderer's does; a scene that names a material it does
  not hold is refused.
- Tumble takes its axis and start turn from the system's seed and the
  particle's number, in a sequence of its own. The numbers a Billboard system
  draws are unchanged.
- Each piece keeps the pose it had one tick ago beside its number, so a new
  particle in a reused slot has no motion instead of a streak.
- A Blend material sorts every piece with glass and casts no shadow. Texture,
  sheets and Blend belong to billboards; Blend still sets how trails draw.
- A scene holds at most 20,000 live mesh particles, counted over its
  systems in Hierarchy order. A system that has no room emits nothing until
  some end, and the Console says so once.

Frame cost at 1920 by 1080, one sample, with sun shadows, on an Intel Iris Xe
(RPL-P) with a debug build and a load average of 8 to 10
(`mesh_particle_cost_timing`):

| Cubes | Building the draws | Scene and shadows on the GPU | Whole frame |
| --- | --- | --- | --- |
| None | 0.13 ms | 2.6 ms | 6.4 ms |
| 1,000 | 1.4 ms | 4.6 ms | 16 ms |
| 10,000 | 12.8 ms | 15.5 ms | 80 ms |
| 20,000 | 24.6 ms | 29.0 ms | 146 ms |

## Lens flares

A flare is up to 16 shapes on the line from its source through the middle of
the view. An object holds one; beside a light it takes that light's colour.
It adds light to the HDR picture after depth of field, motion blur and
exposure metering and before bloom. TAA has already kept its history by then,
so a flare does not smear, and the eye does not adapt to its own glare.

**How much shows.** A compute pass reads the scene depth at 32 points, spread
evenly by a golden-angle spiral over the source's disc, and writes the share
that nothing nearer covers. The flare's vertices read it, so nothing returns
to the CPU and no frame waits. Occlusion queries were left out: their result
is read back one or more frames later, which differs by machine.

**Fading.** The share moves toward each new reading by
`1 - exp(-dt / 0.08 s)` of game time. A view keeps the last step's shares in
one buffer and writes this step's to the other, so drawing the same moment
again gives the same picture and a pause holds the fade. A cut, a step over
0.1 s, going back in time and a flare that was not there start at the new
reading. The Scene view does not fade over time.

**Sources.** A Directional Light's flare has no place in an orthographic
picture, so none is drawn. Any other source is compared at its near side, so
the lamp's own globe does not hide it when Source Radius covers the globe.
Depth holds no glass, particles, sprites or world UI, so those hide nothing.

**Where it draws.** The Game view, Play, split screen, render textures, the
Camera Preview and the Scene view in Lit. Legacy SDR has no HDR picture to add
to and draws none. A Screen Color Shader sees the flare. Probe captures leave
it out. A built game with two views side by side, one through a Screen Color
Shader, and a third camera on a render texture drew and faded each on its own.

**Limits.** 32 sources in a view. The surface shader is unchanged: its 16
textures and 8 storage buffers have no new neighbour. The flare's own shaders
use three storage buffers and a depth texture to measure, one storage buffer
in the vertex stage and one picture in the fragment stage. A view with no
flare in it makes no buffer and no pass.

GPU time at 1920 by 1080, one sample, with flares of the Sun preset and a
nearly empty scene, on the same machine with a debug build and a load average
of 12 to 15 (`lens_flare_cost_timing`, the median of 60 frames):

| Flares in view | Flare passes | Every pass |
| --- | --- | --- |
| None | no pass | 0.7 ms |
| 1 | 0.4 ms | 1.1 ms |
| 8 | 2.4 ms | 3.1 ms |
| 32 | 9.2 ms | 9.9 ms |

The cost is the pixels the shapes cover: large discs cost the most, and a
hidden flare covers none.
