# Save a Timeline as pictures and sound

Package P5B-300. What was built and why.

**Where a run lives.** In a windowless mode of `rot-player`
(`--render-sequence`). The command line starts it on a built game; **Window →
Render Sequence** cooks the saved project into `.rot-cache/render-sequence`, as
Play does for extra players, and starts the same program. The editor stays
usable, a game that fails cannot take it along, and there is one path to
trust. A run shares the game's runtime, renderer and sound mix with a built
game; only the window, the sound device and the clock are left out.

**Time comes from numbers, never the clock.** `rot-app/src/sequence.rs` counts
a picture's moment from its index and rate, a tick's from its number and a
sound sample's from its place, in whole-number fractions. The renderer reads
`rot_scene::presentation_clock`, which a run holds at the picture's moment:
exposure, camera blends and the sound listener follow it. While it is held,
shader workers are waited for, so no picture shows a stand-in.

**Between ticks.** The game ticks at its own rate. A picture between two ticks
is drawn from both, blended by `SceneDrawFrame::between`. The player itself
shows the latest tick; a run must do better, or 24 pictures a second would
stutter over 60 ticks. Particles have no identity to blend by and hold.

**Samples** are averaged in linear light, after exposure and bloom and before
colour grading and the display curve. They cover half the time to the next
picture, as a film shutter does, and move inside the pixel. With more than one,
TAA, FXAA and Motion Blur are off, as the samples do their work.

**Sound** is rendered offline by the game's own mixer. Each picture's share is
written after that picture is in place, so a run that ends early leaves a WAV
as long as its pictures.

**The range** starts at the first tick that shows the Timeline at From, and ends
at To, a loop, a stop, a scene change or a quit. The game runs before the
range, and views settle before the first picture. A paused Timeline is waited
for, and saved, for ten seconds of the game.

**What the game cannot reach.** Saves are kept in memory, so a script finds none
and its own last for the run. There is no network, no rumble and no sound
device. `host.randomize` repeats.

**Files.** A picture is written to a `.part` name and renamed. Two finished
pictures at most wait for a slow disk; then the renderer waits. A folder with
files is refused unless the user agrees, and only an earlier run's own files
are replaced. A script error, a full disk or Cancel keeps whole pictures with
their sound. A killed process leaves whole pictures and `sound.wav.part`.

**Same again.** Two runs on one machine give the same bytes, with 1 and with 8
samples. Copies of the timeline, lens, dive, foliage and graded-look samples were
compared, the last four with TAA, auto exposure and Motion Blur on. Another adapter or
driver may round pictures differently; their times and the sound's length are
the same everywhere.

**Cost** of ten seconds at 1920 × 1080 and 30 pictures a second, Intel Iris Xe,
debug build, load 10 to 15: 134 s with 1 sample and 166 s with 8, so about 15 ms
a sample. The rest is mostly unoptimised pixel and PNG code. The process held at
most 129 and 145 MB, without the adapter's own memory, and did not grow. 3840 ×
2160 with 16 samples and 8192 × 8192 with 1 worked too.

**Left out:** video files, layers, and a tool for AI apps, as that list is full.
