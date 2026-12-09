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
**Echo** from 0 to 1 repeats a bus a third of a second later, each repeat
quieter, as across a canyon; `host.audio.set_bus_echo("SFX", 0.4)` does
the same from a script.

**Window → Audio Mixer** shows the same buses side by side, Master first,
each with its volume fader, its effects, **Mute**, **Solo** and a level
meter. While stopped, the fader and effects change the project as the
Audio page does, and a fader drag is one Undo step. During Play the strips
show the values the game has now, including a script's
`host.audio.set_bus_volume` or `fade_bus`, and cannot be changed; the
meters show each bus's loudest sample, and Master's is measured before
**Mute Audio**. **Mute** silences a bus and **Solo** lets you hear only the
soloed buses. Both are for listening only: they are not saved, scripts and
volumes do not see them, and a built game never uses them. Sounds routed
straight to Master are silent while any bus is soloed. Master's **Mute** is
the Game view's **Mute Audio**. In Harbor Bell, solo **Music** to hear the
pier music without the bell and the footsteps.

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

- **Reverb** and **Echo** have one amount each: no size, decay, delay or
  feedback controls. An **Audio Reverb Zone** sets only a bus's **Reverb**
  amount.
- **Clips** picks evenly at random; there are no weights and no set
  sequence.
- Fades last at most 600 seconds.
- There is no equalizer, no effect on the **Master** bus and no mixer
  snapshots. The **Audio Mixer** cannot change values during Play, its
  meter shows linear peaks with no decibel scale, and built games have no
  meter.
