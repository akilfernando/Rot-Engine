# Runner Wave

Open `run-and-wave.scene.json` and press Play. Click **Wave**, press Space or use the south gamepad button to cycle between half, full and zero gesture weight. Watch the runner’s right hand and both feet.

Select **Runner** and open **Animator → State Machine → Layers**. The Run state supplies the stride. The Wave clip controls the right shoulder and its descendants. The clip also contains an intentionally extreme left-leg key that the shoulder mask excludes.

The skinned character, texture and Run clip come from Kenney’s [Animated Characters 1](https://opengameart.org/content/animated-characters-1), released under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/), via Rot’s [Canopy Crossing sample](../../rot-platformer/README.md). Rot authored the Wave clip for this scene.
