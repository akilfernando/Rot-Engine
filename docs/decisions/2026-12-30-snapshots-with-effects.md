# Mixer snapshots with effects

Package P5B-308. What the brief left open and how it was settled. These are
the building agent's choices, not the user's.

**All of a bus's effects, or none.** A snapshot holds every effect of a bus
or leaves the bus's effects alone. One of volumes only is therefore the same
in the file as before, and does the same. The price: going back from a mix
with a filter needs a snapshot that holds effects too. The guide says so, and
the Audio Mixer marks such snapshots **FX**.

**Capture asks each time.** The **Effects** box starts at what the snapshot of
the typed name holds, and off for a new name, so capturing again over a
snapshot does not drop its effects unseen.

**The bus holds the target.** As with volumes, the bus holds where a move ends
and the move is kept beside it (`effect_fades`). `AudioMixerState::effects`
gives what is reached, and scripts, the mixer, the reverb zones and the Audio
Mixer all read that.

**A call takes over one effect.** `set_bus_low_pass` and the like set both
ends of the move for their own effect, so it stands still while the others go
on. A change to some fields of an EQ or compressor starts from the values
reached and stops the whole of that effect. Changes in one tick count in the
order they were made, and a snapshot drops those made before it on its buses.

**The engine's own bus filter.** Kira's filter fades in with a mix that keeps
the power of two unlike sounds. An open filter gives nearly the sound it
takes, so the bus swelled by 3 dB as a move began and ended. The filter in
`bus_effects.rs` crosses over evenly and renders the same samples as Kira's
once it is on. It also takes the swell out of `set_bus_low_pass` and
`set_bus_high_pass`.

**`host.audio.snapshot()` is the last one set.** It is not cleared by a later
change to one bus, goes along through scene changes and is not saved: a new
session starts with the project's effects, so no snapshot is in force.
