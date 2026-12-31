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
`bus_effects.rs` crosses over evenly while a snapshot moves it. Turned on or
off by `set_bus_low_pass` or `set_bus_high_pass` it renders the same samples
as Kira's, so projects without effect snapshots sound as they did. A
snapshot over 0 seconds has no move and counts as such a plain change.

**A filter that comes or goes is blended in.** Even at 20,000 Hz the low-pass
lowers a tone there by 6 dB, and so does the high-pass at 20 Hz. A move
therefore carries how much of the sound goes through each filter: none at
the open end, all of it an octave further on, or over the whole move if that
is shorter. A second snapshot goes on from the blend reached.

**The sound keeps to the snapshot's clock.** Each tick the mixer glides to the
values one tick on, over that tick, so a move is all heard when scripts and
the Audio Mixer read its end. A change by `set_bus_low_pass` and the like
still takes 50 ms, and so does the reverb of a bus in an Audio Reverb Zone.

**An AI app reads a large mixer in pages.** The reply to an edit holds the
buses and snapshots after it, as before, up to 24 KB of each with offsets for
the rest, so an edit that was made can always be answered. `scene_inspect`
holds the start of the lists and `project_audio_inspect` the rest. A single
row over 24 KB (a snapshot of more than about fifty buses with every effect,
or a very long name) is listed by its index and name as `too_large`.

**The strips show more in Play than while stopped.** EQ, compressor, reverb
and echo settings appear read only while they are on. They are edited on the
Audio page as before, so the stopped strips stay short.

**`host.audio.snapshot()` is the last one set.** It is not cleared by a later
change to one bus, goes along through scene changes and is not saved: a new
session starts with the project's effects, so no snapshot is in force.
