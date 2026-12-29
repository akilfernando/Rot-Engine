# Kept Music

Open [First Room](first.scene.json) and press **Play**. **Music** plays a
looping 220 Hz tone on the Music bus, and **Fan** hums a higher one. Click
**Next Scene**, or press N or the gamepad's bottom face button, to load the
Second Room. Music has a **Keep Across Scenes** component, so it goes into
the Second Room and its tone plays on without a gap or a restart. The Fan
stays behind and stops. **Back** loads the First Room again: the kept Music
replaces the room's own copy and plays on, and the Fan starts again.

The tone is [Tone.wav](Assets/Tone.wav), one second of a sine wave made with
Python's `wave` module. [Next.lua](Assets/Next.lua) and
[Back.lua](Assets/Back.lua) load the other scene with `host.load_scene`
when their button is clicked or the Next action is pressed.
