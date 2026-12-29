# Music on the Beat

Open [Beat](beat.scene.json) and press Play. **Dancer** jumps on each beat of
the calm loop, higher on the first of a bar, and the label shows the bar and
beat. Press **Space** (or the south button) to play a drum: it sounds on the
next beat, whenever you press. Press **B** (or the west button) to change
between the calm and the battle music: the change comes on the next bar,
with a crossfade of a second, and the beat takes the battle loop's faster
tempo there.

**Music** has two Audio Sources, `calm` and `battle`, both with **Sets
Beat** on, so whichever plays runs the scene's beat clock at its clip's
tempo. [Dancer.lua](Assets/Dancer.lua) does the rest: `on_beat` for the
label, `host.audio.beat()` for the height of the jump, and
`{ on = "beat" }` and `{ on = "bar" }` for the drum and the change.

The sounds are rendered by the Music Composer from the scores in
[Music](Music): [Calm](Music/Calm.rotsong) at 96 beats a minute,
[Battle](Music/Battle.rotsong) at 150 and [Drum](Music/Drum.rotsong).
**Render Sound** writes each score's tempo into the sound's import settings.
