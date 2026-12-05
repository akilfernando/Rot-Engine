# P5B-AI-AUDIO-MIX-READBACK — Inspect the audio mix during Play

**Outcome.** An approved app can read a bus's base and effective reverb
target at the listener's position on a committed Play tick. A creator can
compare the room and pier without guessing from the scene settings.

**Facts on `225d3cbf`.** Harbor Bell's Walker carries the Audio Listener.
An Audio Reverb Zone on Boathouse targets SFX at 0.7, with a 1 m blend.
`behavior_runtime_inspect` reports audio output status and the latest
committed cue batch. `rot-app` supplies the mixer, zones and listener to
`rot_scene::audio_zone::zone_reverbs`. The runtime API has no effective
reverb readout. Paused Step is silent.

**Do, in order.**

1. In a disposable Harbor Bell copy, start Walker inside Boathouse.
   Ask fresh docked Codex to verify the live SFX reverb using Rot in
   paused Play. Record its reads, result, refusals and any inference
   from authored settings. Keep the authored files intact.
2. Expose one read-only bus at a time behind `rot_tools`. Discover it
   from the existing runtime inspection description. Report the owning
   run, committed tick, output status, listener position, and the bus's
   base and effective reverb target. Use the same zone calculation and
   mixer inputs as audio playback. Answer only for the current run and
   committed mix, with a clear reply for missing bus or unavailable
   audio state. Keep the advertised tool list under its cap.
3. Repeat the task in the docked client. Compare fixed Steps inside,
   past the zone's blend distance, and just outside within its blend.
   Check exact values against the offline mixer, a stale run after Stop
   and another bus. Measure any changed per-tick work in release before
   and after. Record what the output status and target establish, and
   update the audio guide. Run the gate.

**Sample.** Use [Harbor Bell](../../examples/content/harbor-bell/README.md).
Move only Walker's initial pose between disposable fixtures. The Audio
Reverb Zone and mixer settings stay as authored. Ask for the live SFX
reverb target inside the boathouse, then compare the pier and the blend.

**Done when.** The same plain request discovers a current guarded
readout and distinguishes the three positions with the expected values.
The sample and other buses are unaffected. A stopped run cannot supply
a live readout. The evidence distinguishes the mix target from sound
heard through a device.
