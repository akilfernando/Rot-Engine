# Harbor Bell

Open [Harbor Bell](harbor-bell.scene.json) and press Play to hear the
six-second cue through an ordinary nonspatial Audio Source. The source plays
once at startup and leaves a rest in each measure.

**Walker** walks the pier and back with a footstep every half second
([Walk.lua](Assets/Walk.lua)). Its Audio Source picks from three clips,
[Step1](Assets/Step1.wav), [Step2](Assets/Step2.wav) and
[Step3](Assets/Step3.wav), never the same twice in a row, and varies each
step's pitch by up to 8% and volume by up to 25%. When the Walker enters the
boathouse, [Boathouse.lua](Assets/Boathouse.lua) crossfades the looping
[Pier](Assets/Pier.wav) music into the [Boathouse](Assets/Boathouse.wav)
music over a second and a half, and back when it leaves. The Audio Reverb
Zone on **Boathouse** gives the SFX bus a reverb of 0.7 inside, fading out
over a metre outside, so the footsteps ring while the Walker is indoors.
The five new sounds are rendered by the Music Composer from the scores in
[Music](Music).

**Motorboat** crosses the harbour at 15 m/s behind the pier
([Boat.lua](Assets/Boat.lua)) and starts again from the far side. Its
engine ([Motor](Assets/Motor.wav)) has a **Doppler** of 2, so it sounds
higher as it comes toward the Walker and lower as it goes away; the jump
back to the start makes no chirp. **Radio** plays
[Radio](Assets/Radio.wav) from beyond **Sea Wall** with an **Occlusion** of
1: quiet and dull while the wall is between it and the Walker, and clear
once the Walker passes the end of the wall on its way to the boathouse.

In **Edit → Project Settings → Audio**, **Music** has an EQ that lowers its
lows by 4 dB below 200 Hz and lifts its highs by 3 dB above 5000 Hz, and
**Master** has a compressor (threshold -20 dB, ratio 3, 2 dB makeup) that
keeps the bell, the music and the footsteps together from jumping in
loudness. **Window → Audio Mixer** shows the compressor's reduction under
Master's fader during Play.

The bell plays on the **Voice** bus, and **Music** ducks under Voice by
9 dB, so the pier music dips while the bell rings and comes back over 0.8
seconds. Press **B** to ring the bell again. [Mix.lua](Assets/Mix.lua)
switches the mixer between the **Calm** and **Lively** snapshots over a
second and a half when you press **M**. Press **N** to muffle everything, as
if heard from under the water, and **N** again to go back: the **Muffled**
snapshot puts low-pass filters on Music, SFX and Voice and moves them there
over a second. Calm and Lively hold effects too, so that going back takes the
filters off. The Audio Mixer lists all three under **Snapshots**, each marked
**FX**.

Open **Window → Music Composer**, choose **Harbor**, and play the arrangement
to hear A4, then C5 and E5, then A4 again. The [editable score](Music/Harbor.rotsong)
uses two one-bar patterns at 120 BPM. Editing the A pattern changes both
occurrences.

Save the score and use **Render Sound** with the output name `Harbor` to
update [Assets/Harbor.wav](Assets/Harbor.wav). The Audio Source keeps the same
Sound asset. **Export MIDI** writes the notes, timing, velocity and General
MIDI lead program. An external MIDI player supplies its own timbre.
