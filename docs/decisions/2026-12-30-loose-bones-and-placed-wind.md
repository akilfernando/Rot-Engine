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
  alone stopped a swinging arm dead in one tick.
- **Its own character is not in the way.** Clips let limbs overlap, and an arm
  let go inside the body would be thrown out. A contact hook leaves those
  pairs out, only while something is loose.
- **A character placed elsewhere takes the arm along.** Over 1 unit or 30
  degrees in one tick counts as placed.
- **A save** holds each loose bone's pose, speed and weight by object ID on
  the saved object above it, as Look At does. The Animator's clip time was
  never saved, so the arm is pulled to wherever the clip is then.
- **Other games** are not told. A bone or Animator another game controls is
  left alone with a warning.

A bone with a body but no Joint to something above falls. A Break Force is
not measured on the Joint of a loose bone.

## Cost

`cost_of_ten_loose_arms`, ten running characters of five bodies each, taking
turns over 600 ticks. Unoptimised test build, load average 11.

| Arms | Median | 95th percentile |
| --- | --- | --- |
| None loose | 3.42 ms a tick | 7.35 ms |
| Ten loose, weight 1 | 4.16 ms | 9.00 ms |
| Ten pulled, weight 0.5 | 4.55 ms | 9.82 ms |
