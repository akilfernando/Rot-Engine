# Loose bones and wind with a place

Package P5B-299. What was built and why. The choices are the helper's.

## Loose bones

`Animator:set_loose(object, weight, options)` gives a bone and everything
below it to physics while the Animator plays the rest.

- **The scene does not change.** The Rigid Body stays Kinematic in the scene
  and only Rapier's body turns Dynamic, in place, as Net Sync does the other
  way round. No rebuild, no new field, and a body keeps the clip's speed.
- **The clip is still sampled.** What the Animator, its layers, Timelines, IK
  and Look At make of a loose bone is where it is pulled to. The bone is then
  put back where it is drawn, so scripts, IK chains below it, skins and bones
  without a body see one pose.
- **The Joint starts from the pose.** Clips put bones where a Joint would not:
  past its limits, off a Hinge's axis, on a collar bone that has no body and
  moves. The point the bone hangs from follows the clip, limits open as far as
  the pose is past them and close behind the bone as it returns, and a Hinge's
  axis is bent to the pose. A bone released in the worst pose of the test clip
  steps 0.6 mm and 1.8 degrees off its path.
- **The pull is a second joint with only motors.** It is implicit, so any
  strength is stable, and the clip's own turning is fed to it, so a moving clip
  is not trailed. It knows the inertia of all that hangs from the bone about
  its Joint. With each bone's own inertia alone, the test arm at weight 0.05
  strayed up to 0.57 radians from its clip; now it strays 0.07.
- **Coming back** keeps the bone's difference from the clip and its speed, and
  takes both to nothing over a quarter of a second. Fading the difference
  alone stopped a swinging arm dead in one tick. The difference is laid on
  after IK. Easing IK in instead moved the parts of its chain that were never
  loose. Of the last two ticks the slower speed counts, since a clip cut to
  another pose looks like one very fast tick.
- **Its own character is not in the way.** Clips let limbs overlap, and an arm
  let go inside the body would be thrown out. A contact hook leaves those
  pairs out, only while something is loose.
- **A character placed elsewhere takes the arm along.** Over 1 unit off its way
  or 30 degrees in one tick counts as placed. When the next tick goes on the
  same way it was a dash or a stop, and the arm takes on that speed.
- **A lift is not the character.** The nearest body above the Animator belongs
  to the character only if its first bone is held by it or inside of it.
- **A save** holds each loose bone's pose, speed and weight by object ID on
  the saved object above it, as Look At does. The Animator's clip time was
  never saved, so the arm is pulled to wherever the clip is then.
- **Other games** are not told. A bone or Animator another game controls is
  left alone with a warning.

A bone with a body but no Joint to something above falls. A Break Force is
not measured on the Joint of a loose bone.

## Cost

`cost_of_ten_loose_arms`, ten running characters of five bodies each, taking
turns over 600 ticks. Unoptimised test build, load average 8.

| Arms | Median | 95th percentile |
| --- | --- | --- |
| None loose | 2.93 ms a tick | 5.64 ms |
| Ten loose, weight 1 | 3.59 ms | 7.13 ms |
| Ten pulled, weight 0.5 | 3.94 ms | 7.70 ms |

## Wind with a place

A **Wind Zone** component, and one function, `WindField::at`, for the wind at a
point and a moment.

- **One function, no state.** The wind is worked out from the scene's Wind, the
  zones where they are, and the game's clock. Play, the Scene view's preview
  and a replay ask the same question, so they get the same answer. Turbulence
  that needs a texture or a seed was left out.
- **The shaders repeat it.** Plants lean in the vertex stage, so six shaders
  have the same sum in WGSL. A test compares their text and a GPU probe
  compares one of them with the CPU at 12,288 points: the most they differ is
  0.000014.
- **No new binding.** Zones ride at the end of the matrices every view already
  uploads, two each, and a plant's instance tag says where they start. Without
  zones nothing is uploaded, the tag is what it was and the shader returns the
  expression it had, so those pixels stay the same bit for bit.
- **Plants lean, they do not swing.** A zone's wind at the plant's foot leans
  it at once, times Wind Response and height, at most a metre for each metre.
  The scene's own sway keeps its phase for each plant.
- **The scene's Wind for bodies and particles** swells and sinks as it does
  for plants, in waves 8 units apart that travel downwind. Each plant has its
  own phase, so a body follows the breeze as a whole and no one plant.
- **Push is an acceleration.** Wind 1 in wind of strength 1 is 10 units a
  second each second, for a crate and a leaf alike; the amount says how much
  sail a thing has. The push does not lessen as a thing nears the wind's
  speed; its own damping or Drag settles it.
- **Amounts are 0 and not written.** Scenes from before keep their bytes and
  no body or particle asks for the wind.
- **Scripts switch the zone's object** and read the wind with
  `host.wind.at(position)`. A `WindZone` handle, with its saves, can follow.
- **One tick, one moment.** Bodies, particles, plants and `host.wind.at` read
  the clock as the tick began. A Wind a script sets is drawn that tick and
  pushes from the next.

## Cost of wind

`foliage_zone_cost_timing`, 20,000 swaying cubes in one group with zones over
all of them. Intel Iris Xe (RPL-P), Mesa 26.3.2, 1920 × 1080 without
antialiasing, unoptimised test build, load average 6.

| Wind Zones | All GPU passes, median | Frame until the GPU is idle |
| --- | --- | --- |
| None | 8.1 ms | 58 ms |
| One | 8.5 ms | 60 ms |
| Eight | 13.5 ms | 66 ms |

Each vertex adds up every zone. A field with many zones could have them added
up once for each plant instead.
