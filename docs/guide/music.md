# Compose a music cue

Open **Window → Music Composer** or search for **Music Composer** in the
command palette. Choose **New**, enter a score ID, and **Save** to create
`Music/<score-id>.rotsong`. Use **Open** to return to any score in the project.
The score is separate from its audio and MIDI exports.

## Write and arrange patterns

Each pattern is one bar in 4/4, divided into sixteen steps. Click an empty
cell to add a note. Click an existing note to select it, then change its
**Duration (steps)** or **Velocity**, or click **Remove Note**. Right-click
also removes a note. Notes on different pitches can play together. Empty
steps are rests.

Tab to the piano roll and use the arrows to select a cell. Space or Enter
adds or removes its note. Delete removes an existing note. Use **Octave Up**
and **Octave Down** to move through the pitch range. Enter commits a field
and Escape cancels it. **Undo** and **Redo** work inside the score.

Choose **Add Pattern** to make another bar. Pick a pattern and choose
**Add to Arrangement** to use it in the cue. Select an occurrence to move
it earlier or later, or remove that occurrence. Repeated occurrences all
use the same pattern. To delete the pattern itself, remove its occurrences
first.

## Listen and use the cue

Set the tempo and choose **Pulse Lead** or **Saw Lead**. **Play** auditions
your draft. **Stop**, closing Music Composer, or playing the scene ends the
preview.

Save the score, then choose **Render Sound**. Rot writes a mono 48 kHz WAV
under Assets and imports it as a Sound. Assign that Sound to an Audio
Source. Render again to the same output ID to update the same Sound asset.
The sound gets the score's tempo and four beats in a bar as its import
settings, so other sounds can
[play on its beat](audio.md#play-sounds-on-the-beat).
Music Composer shows which saved revision was exported. To exchange the
melody with another music app, choose **Export MIDI**. The external app
chooses how to play the MIDI lead program and supplies its own timbre.

The editable cue in [Harbor Bell](../../examples/content/harbor-bell/)
uses two bars arranged A–B–A at 120 BPM. After editing the score, render
again to the existing Sound output to update the cue played by the sample
scene.

If another editor or AI app saves the score while you are working, Rot
keeps your draft and asks whether to reload the latest saved score or keep
editing.

## Compose with a connected AI app

Use `rot_tools` with **list** or **describe** to find the Music Composer
commands. `project_music_list` gives score IDs and the current session and
revision. `project_music_create` starts a score with pattern `a`.
`project_music_inspect` reads the saved tempo, instrument, and score digest.
Its views page patterns, arrangement bars, or the notes of one pattern.
Pass `next_offset` as `offset` to continue, and compare the score digest
across pages if someone else is editing.

`project_music_edit` applies up to 16 edits in one save. Pass the inspected
session, revision, and score digest. To set the first note of pattern A,
include this edit in `edits`:

```json
{
  "action": "set_note",
  "pattern_id": "a",
  "pitch": 69,
  "start": 0,
  "duration": 4,
  "velocity": 96
}
```

A note is addressed by its MIDI pitch and starting step. To arrange bars,
`splice_arrangement` removes a range and inserts an ordered list of pattern
IDs at that index. You can include the splice and the pattern deletion in
the same save.

With the latest score digest, `project_music_render_sound` writes
`Assets/<output_id>.wav` and returns the imported Sound asset ID.
`project_music_export_midi` writes `Music/<output_id>.mid`. If a reply is
lost, reconnect and inspect the same score with view `sound` or `midi`
and the output ID. The receipt includes the source path and both digests.
`current` tells you whether that file was exported from the latest saved
score.
