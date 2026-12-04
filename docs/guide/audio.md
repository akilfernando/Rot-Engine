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

## Limits

- **Reverb** and **Echo** have one amount each: no size, decay, delay or
  feedback controls.
- There is no equalizer, no effect on the **Master** bus, no mixer panel
  and no mixer snapshots.
