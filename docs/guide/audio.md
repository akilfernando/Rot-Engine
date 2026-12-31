# Add sound

Rot plays WAV, OGG, MP3 and FLAC files from **Audio Source** components,
through buses you set up for the project.

## Look at the harbor bell

1. Open `harbor-bell.scene.json` from the
   [Harbor Bell sample](../../examples/content/harbor-bell/harbor-bell.scene.json).
2. Select **Harbor Cue** in the **Hierarchy**. Its **Audio Source** shows
   the **Audio Clip** it plays, its **Bus**, **Volume** and **Pitch**,
   **Loop** and **Play On Start**.
3. **Spatial Blend** is 0, so the cue plays at the same volume wherever
   the listener is. **Min Distance** and **Max Distance** take effect as
   **Spatial Blend** rises toward 1.
4. Press Play. **Walker** walks the pier with a footstep every half second,
   into the boathouse and back. Its **Audio Source** picks from three
   **Clips** and varies each step's pitch and volume. When it walks in,
   the pier music crossfades into the boathouse music, and the
   **Audio Reverb Zone** on **Boathouse** makes the footsteps ring.
5. Listen to **Motorboat** as it crosses the harbour: its engine is higher
   while it comes toward the Walker and lower as it goes away. **Radio**
   sits behind **Sea Wall**, so it sounds quiet and dull until the Walker
   passes the end of the wall, about a metre past the bell.

## Import a sound

Drop a WAV, OGG, MP3 or FLAC file into **Assets**. Select it to see its
duration, sample rate and channel count or to preview it. **Load Type**
defaults to **Automatic**, which decompresses clips shorter than ten seconds
into memory and streams longer clips from disk. Choose **Streaming** to
stream a short clip, or **Decompress On Load** to keep a longer clip ready
in memory. The override follows the asset's `.rotmeta` file into other
projects when you copy both files.

## Play a sound from an object

Choose **Add Component → Audio Source** on the emitting object and select
the imported sound in **Audio Clip**. Use **Preview**
to hear the clip with its current volume and pitch. **Play On Start** starts
the sound when the source becomes active. Enable **Loop** for ambience.
For music that plays on from one scene into the next, add **Keep Across
Scenes** to its object; see [Play and build](play-and-build.md).

Set **Spatial Blend** to 1 for 3D sound. The **Min Distance** sphere marks
where falloff begins and **Max Distance** marks where fully 3D sound becomes
silent. Intermediate blend values mix 2D and 3D sound. Add **Audio Listener**
to a moving character or leave it off to listen from the active Game camera.

## Mix with buses

In **Edit → Project Settings → Audio**, set the volume of **Master**,
**Music**, **SFX** and **UI**, or add your own buses. The **Bus** field on
an **Audio Source** chooses where it plays. Renaming a bus preserves its
assignments. Sources assigned to a removed bus route to Master. Tick
**Low Pass** on a bus to muffle it above a cutoff, or do it from a script
with `host.audio.set_bus_low_pass("Music", 600)` when a menu opens and
`host.audio.set_bus_low_pass("Music", nil)` when it closes. **High
Pass** thins a bus out below a cutoff, and with Low Pass makes a radio or
telephone voice; `host.audio.set_bus_high_pass("SFX", 500)` does the same
from a script. **Reverb**
from 0 to 1 makes a bus ring on, as in a cave or a hall;
`host.audio.set_bus_reverb("SFX", 0.4)` does the same from a script.
**Echo** from 0 to 1 repeats a bus, each repeat quieter, as across a
canyon; `host.audio.set_bus_echo("SFX", 0.4)` does the same from a script.

While a bus has reverb, **Size** sets how long it rings, from a small room
at 0 to a long hall at 1, and **Damping** how quickly its tail loses its
highs, so a stone cave can ring long and bright and a curtained room short
and dull. While it has an echo, **Time** sets the gap between repeats (20
to 1000 ms, 330 by default) and **Feedback** how much quieter each repeat
is than the one before (-40 to -1 dB, -7 by default). Changing **Time**
during Play crosses over to the new time in 50 ms, so it does not click;
repeats already in the echo come at the new time. Buses without these
fields sound as they did before they existed.

Tick **EQ** to shape a bus's tone with three bands: **Low**, a shelf that
raises or lowers everything below its frequency, **Mid**, a band around
its frequency as wide as **Mid Width** in octaves, and **High**, a shelf
above its frequency. Gains run from -24 to 24 dB; a band at 0 dB changes
nothing and costs nothing. Cut **Low** on SFX to take the rumble out of
effects, or raise **High** on Music to brighten it. Tick **Compressor** to
keep a busy bus from jumping in loudness: above **Threshold** the level
rises by one decibel for each **Ratio** decibels that go in, **Attack** and
**Release** set how quickly it turns down and lets go, and **Makeup** adds
gain back afterwards. Master may have an EQ and a compressor too, which
act on everything you hear; it has no filters, reverb or echo. Scripts set
them with `host.audio.set_bus_eq` and `host.audio.set_bus_compressor`.

On every bus the sound passes through High Pass, Low Pass, EQ, Echo,
Reverb, Compressor and Duck, in that order, then the bus volume. Master's
EQ and compressor come before Master's volume.

**Window → Audio Mixer** shows the same buses side by side, Master first,
each with its volume fader, its effects, **Mute**, **Solo** and a level
meter. While stopped, the fader and effects change the project as the
Audio page does, and a fader drag is one Undo step. During Play the strips
show the values the game has now, including a script's
`host.audio.set_bus_volume` or `fade_bus`, and cannot be changed; the
meters show each bus's loudest sample, and Master's is measured before
**Mute Audio**. A bus with a compressor shows a second, sideways bar and
the number of decibels it is turning the bus down now. **Mute** silences a bus and **Solo** lets you hear only the
soloed buses. Both are for listening only: they are not saved, scripts and
volumes do not see them, and a built game never uses them. Sounds routed
straight to Master are silent while any bus is soloed. Master's **Mute** is
the Game view's **Mute Audio**. In Harbor Bell, solo **Music** to hear the
pier music without the bell and the footsteps; Music has an EQ that
lowers its lows and lifts its highs, and Master a compressor whose
reduction shows under Master's fader while the bell rings.

## Lower music while a voice plays

Choose a bus in **Duck Under** to make this bus drop while that one is
loud, as Unity's Duck Volume does. Put voice lines on a Voice bus and
set Music's **Duck Under** to Voice: while Voice is louder than
**Threshold** (-30 dB by default), Music drops by **Drop** (10 dB), taking
**Attack** (50 ms) to go all the way down and **Release** (500 ms) to come
back once Voice is quiet. It changes only what you hear: scripts read the
same bus volumes, saves keep the same values, and a game with sound muted
or no audio device runs the same. A bus cannot duck under itself or
Master, buses cannot duck under each other in a ring, and a bus cannot be
removed while another ducks under it; change that bus's **Duck Under**
first. The Duck listens to the bus after its own volume, so the editor's
**Mute** and **Solo** do not change it. During Play, **Window → Audio
Mixer** shows a second bar under a ducked bus's fader with how many
decibels its Duck is holding it down.

## Switch the whole mix with snapshots

A snapshot stores the volume of every bus under a name, such as Calm
or Combat, and its effects too if you ask for them. In **Window → Audio
Mixer**, type a name under **Snapshots** and choose **Capture** (with no
name it is called Snapshot 1, and capturing an existing name replaces it).
Tick **Effects** first to store each bus's filters, reverb, echo, EQ and
compressor as well; those snapshots are marked **FX**. **Apply** sets the
buses to what a snapshot holds, the name field renames it and **Remove**
deletes it; each is one Undo step, and none can be changed during Play.

From a script, `host.audio.set_snapshot("Combat", 1.5)` moves the whole
mix there over a second and a half. Volumes move as one `fade_bus` a bus,
and effects move with them; an effect that is off comes in from, or goes
out to, a setting that changes nothing. A filter that comes in or goes out
blends with the unfiltered sound while its cutoff is within an octave of
the end of its range, so the highest and lowest sounds do not jump. With 0
seconds the change is the same as setting each bus from the script.
During Play the Audio Mixer shows the values on the way: each strip gains
the bus's EQ, compressor, reverb and echo settings, read only, while that
effect is on. A later `fade_bus` or `set_bus_volume` on one bus
takes over its volume, and a call such as `set_bus_low_pass` takes over
that effect alone. A bus added after the snapshot was captured is left
alone, and a bus removed since is passed over.
`host.audio.snapshots()` lists the names and `host.audio.snapshot()` gives
the last one switched to.

A snapshot of volumes only leaves effects as they are. If one snapshot
puts a low-pass on the music, as for a pause menu or a dive, the snapshot
you go back to must be captured with **Effects** ticked as well, or the
filter stays on. Volumes a script sets are remembered for the player's
next session, and effects are not: each session starts with the project's.

In Harbor Bell, the bell plays on Voice and Music ducks under it by
9 dB, so the pier music dips while the bell rings and comes back over
0.8 seconds. Press B to ring it again. M switches between the
Calm snapshot (Music 0.6, SFX 0.5) and Lively (everything at 1). N muffles
the mix with low-pass filters, and N again goes back to the mix before;
all three snapshots hold effects.

An approved AI app reads the mixer as `project_audio` on the first
`scene_inspect` page. A mixer with many snapshots does not fit there: when
`next_snapshot_offset` or `next_bus_offset` is not null, call
`project_audio_inspect` through `rot_tools` with it for the next page. A
snapshot of more buses than one reply holds, dozens with effects, is
listed with its `index`, its name and `too_large`; it still applies. A name
too long to send is cut short as `name_start`. `project_audio_edit` answers
with the mixer after the edit in the same form, and with the changed bus as
`bus` if it is past the rows that fit.

## Check reverb during Play

An approved AI app can read `project_audio` in `scene_inspect` for the
bus ID and read `run_id` in `behavior_runtime_inspect`. Ask it to use
`rot_tools` to describe and call `behavior_runtime_audio_inspect` for
that bus. The result identifies the committed Play tick, the listener's
position, the base reverb and the target after applying zones.

In Harbor Bell, compare SFX on the pier and inside Boathouse. A paused
Step gives a steady reading and plays silently. The target describes the
mixer's setting. Output status reports the audio device's state, and the
reverb can take time to fade to its target during Play.

## Play a sound when something happens

In a script on the source object, use
`host.self:component("AudioSource"):play()` to start the assigned sound.
Use `play_one_shot()` for clips that may overlap, such as footsteps.
See the [Lua Audio Source API](../LUA-API.md#audio-source).

Canopy Crossing in `examples/rot-platformer` plays a footstep on each
`Footstep` animation event, alternating the pitch:

```lua
local footsteps
local right_step = false

return {
    on_start = function(_, _, host)
        footsteps = assert(host.self.parent:component("AudioSource", "player-footsteps"))
    end,

    on_animation_event = function(_, _, name)
        if name == "Footstep" then
            right_step = not right_step
            footsteps:set_pitch(right_step and 1.05 or 0.92)
            footsteps:play_one_shot(1)
        end
    end,
}
```

To play a sound at a set moment without a script, add an **Audio** entry
to a [Timeline](timeline.md).

## Vary a repeated sound

A footstep or impact that plays the same clip each time soon sounds
mechanical. On the **Audio Source**, choose **Add Clip** under **Clips** to
add more sounds. Each play picks the **Audio Clip** or one of these, and
never the same one twice in a row. **Pitch Variation** changes each play's
pitch by up to that share, up or down, so 0.1 plays between 0.9 and 1.1
times the pitch. **Volume Variation** lowers each play's volume by up to
that share. The picks follow the same order every time you press Play, so
a recorded run sounds the same when you play it again. A source without
these fields saves exactly as before.

## Shift pitch with motion

Set **Doppler** on a spatial **Audio Source** to raise its pitch while it and
the listener close in and lower it while they part, as a passing car does. 1
is true to life and higher values exaggerate the shift; 0, the default, turns
it off. The shift follows each tick's movement along the line between the
two, glides over a tenth of a second, and stays between half and twice the
pitch. A source that jumps more than 2.5 metres in one tick at 60 ticks a
second, such as a respawn, keeps the shift it had, and a source seen for
the first time has none. Only the spatial share moves, so **Spatial Blend**
0 leaves the pitch alone.

## Muffle a sound behind a wall

Set **Occlusion** on a spatial **Audio Source** to make it quieter and
duller while a collider stands between it and the listener. At 1 a blocked
sound is 12 dB lower and loses the tones above about 500 Hz; smaller values
do less. The change eases in and out over 0.15 seconds, so walking round a
corner clears the sound smoothly. **Blocking Layers** picks which collision
layers count, as **Culling Layers** does on a camera. Sensors never block,
nor do the listener's object, the source's object, or the Rigid Body
either one moves with.

Each tick tests at most 32 sources, and only those playing within **Max
Distance**. With more, the rest wait their turn and keep their last
result; a source not yet tested plays clear. A source with **Occlusion**
has its own filter on its spatial share; with **Spatial Blend** below 1 the
2D share is not muffled. Raising **Occlusion** from 0 while a source plays
takes effect from its next play.

Doppler and Occlusion only change what you hear: no script, save or Play
Check sees them, and a game plays the same ticks with them on or off.
**Preview** on the **Audio Source** plays the clip without either; press
Play to hear them.

## Fade and crossfade

From a script, `fade_in(seconds)` starts a source from silence and raises
it to its **Volume**, `fade_out(seconds)` lowers it to silence and then
stops it, and `fade_to(volume, seconds)` moves it to a new volume. Each
fade starts from the level the source has reached, so a fade that
interrupts another does not jump. To swap music, use
`host.audio.crossfade(from, to, seconds)`; both sources follow equal-power
curves so the loudness stays level while they cross. Fade a whole bus with
`host.audio.fade_bus("Music", 0.2, 2)`.

`play`, `stop` and `set_volume` end a fade. Pausing a source pauses its
fade, and playing it again carries on from there. Fades count real time
and wait while the game is paused, except on the **UI** bus. See the
[Lua Audio Source API](../LUA-API.md#audio-source).

## Play sounds on the beat

A scene can have one beat clock, which counts the beats of its music so
that other sounds and music changes land on them.

1. Select the music in **Assets** and tick **Has a Beat** under its import
   settings. Set **Tempo**, or click **Tap** in time with the music: the
   tempo is set to the nearest whole number of beats a minute, and saved
   two seconds after the last tap. Set **Beats in Bar**, and **First Beat**
   if the sound does not start on one. A sound rendered from a score in
   [Music Composer](music.md) has these already.
2. Tick **Click Track** and choose **Preview Sound** to hear a click on each
   beat, higher on the first of a bar.
3. On the **Audio Source** that plays the music, tick **Sets Beat**. Playing
   it starts the clock at the sound's tempo, times the source's **Pitch**.
4. In a script, ask for a beat or a bar:

```lua
drum:play_one_shot({ on = "beat" })
host.audio.crossfade(calm, battle, 1, { on = "bar" })
```

`on_beat(transform, properties, bar, beat, host)` runs in the tick after
each beat, and `host.audio.beat()` gives the bar, the beat and how far
through it the music is. A script can also run a clock of its own with
`host.audio.start_clock(120)`. The [Beat clock](../LUA-API.md#beat-clock)
reference has every function and rule. **Window → Audio Mixer** shows the
bar, beat and tempo during Play. The
[Music on the Beat sample](../../examples/content/music-on-the-beat/beat.scene.json)
has a drum on the next beat and a change of music on the next bar.

### Sounds asked for too late

A request takes the next beat at
least 60 milliseconds away; one made closer to a beat, or on it, takes the
one after. If the game stalls and the beat passes before the mixer hears of
the request, the sound takes the next beat there is, never the middle of
one.

### Tempo changes, pauses and scenes

Sounds that wait keep their beat, not their time,
through a change of tempo, a pause and a pause of the music that sets the
beat. Pausing that music holds the clock; stopping it stops the clock.
Another source with **Sets Beat** that starts on a beat takes the clock over
there, with its own tempo and a new bar. Music kept across scenes takes its
clock along; any other clock ends with its scene. A clock is not saved.

### How exact it is

Scripts count beats in ticks and the mixer counts them
in samples. A sound starts within one sample of its beat in the music. The
two counts are compared every tick. A frame or a buffer of difference, up to
30 milliseconds, is left alone. When a stall leaves more, the mixer runs the
music and its own count 1% slower or faster until 5 milliseconds are left:
half a second takes 50 seconds, and no sound jumps. When no music goes with
the clock, the mixer's count moves to the game's at once. Bars are counted
alike to within half a bar at most.

### Loops that stay in step

Two loops of one length that start together stay
together, through repeats and pauses of the game. Pause and play layers in
the same tick to keep them so. The clock takes a loop's length to be a whole
number of beats when it is within 5 milliseconds of one. A loop that is not
drifts from the beat a little more at each repeat. MP3 and OGG files can
have a little silence at their ends, and then do not loop on the beat: use
WAV or FLAC, or a score.

## Add reverb to an area

Choose **Add Component → Audio Reverb Zone** on the object that marks the
room, cave or tunnel. Pick a **Shape** of **Box** with a **Size**, or
**Sphere** with a **Radius**, and the **Bus** it affects. While the
listener is inside, the bus's **Reverb** becomes the zone's. Across
**Blend Distance** outside, it moves back to the bus's own amount, so
walking out of a hall lets the ring fade. Where zones overlap, the zone
with the highest **Priority** wins, then the one whose centre is nearest.
Select the object to see the zone's outline in the Scene view.

The bus's own amount is the one in **Project Settings → Audio**, or the
last one a script set with `host.audio.set_bus_reverb`. It applies outside
every zone and is where a zone's blend ends. A zone cannot use **Master**,
which has no reverb.

## Limits

- An **Audio Reverb Zone** sets only a bus's **Reverb** amount.
- **Master** has only an EQ and a compressor: no filters, reverb, echo or
  Duck.
- A Duck listens to one whole bus, by its loudest sample in each short
  block; it has no ratio or knee, and a single sound cannot duck on its
  own.
- Snapshots hold bus volumes only, not filters, reverb, echo, EQ or
  compressor settings, and two snapshots cannot be blended by a weight.
- **Clips** picks evenly at random; there are no weights and no set
  sequence.
- Fades last at most 600 seconds.
- **Has a Beat** holds one tempo for the whole sound; Rot does not listen
  for it. Other Time Scales than 0 change neither sound nor the clock.
- Music on the **UI** bus plays on while the game is paused and the clock
  waits, so it is out of step afterwards. A source's **Doppler** does not
  move the clock.
- An editor older than the beat clock refuses a scene with **Sets Beat** on
  and a sound with a beat. Files without them are the same as before.
- Occlusion has one amount for every collider: sound does not bend round
  corners or through doorways, and walls of different materials muffle it
  the same. Reverb does not change with it.
- Doppler does not apply to music or other 2D sound.
- The **Audio Mixer** cannot change values during Play, its meter shows
  linear peaks with no decibel scale, and built games have no meter.
