# Direct with a timeline

A **Timeline** component plays keyed motion, events, sounds, camera cuts,
**Animator** states and a model's clips over time, with no script. Each section below says which
sample to open.

## Preview the lift and door

1. Open `lift-and-door.scene.json` from the
   [timeline sample](../../examples/content/timeline/lift-and-door.scene.json).
2. Select **Director** in the **Hierarchy**. Its **Timeline** shows
   **Duration**, **Speed**, **Play On Start** and **Loop**, then a sheet
   with a row for each track and list.
3. Click in the ruler above the rows. The playhead moves there,
   **Time (seconds)** shows its time, and the Scene view shows the lift
   and the door where the timeline puts them at that moment.
4. Choose **Exit Preview**. The objects go back to their places; nothing in
   the scene has changed.

## Move a door or a lift with keys

A Timeline moves doors, lifts, platforms and cameras through poses you
key, with no script.

1. Create an empty object to hold it and choose **Add Component →
   Timeline**. Set **Duration**, and tick **Loop** for motion that repeats.
2. Choose **Add Track** and pick the object to move as its **Track
   Target**. The track starts with one key at 0 holding the object's
   present pose.
3. Move the object in the Scene to where it should be next, then choose
   **Add Key**. The key lands one second after the last; open it to change
   its **Time**. **Use Target's Pose** copies the object's present pose
   into a key you already have.
4. Set a key's **Ease** to shape the stretch to the next key: **Linear**,
   **Smooth** to start and stop gently, **Ease In** to start slowly,
   **Ease Out** to stop gently, **Step** to hold and jump, or **Curve**
   to shape it yourself (see [Shape motion with curves](#shape-motion-with-curves)).
5. The sheet under the settings shows when things happen: a ruler in
   seconds, a row for each track and for each list below, a diamond for
   every key and entry, and a bar for each activation, trimmed sound and
   clip. Click or drag in
   the ruler, or choose **Preview**, to see the objects at that moment in
   the Scene view. **Previous Key** and **Next Key** jump between keys.
   The scene is not changed, and physics does not run, so only the
   timeline's targets and their children move. **Exit Preview** or
   Escape ends it.
6. Drag a mark to change its time; a key stays between its neighbours.
   Drag a bar to move it, or one of its ends to resize it. Dragging the
   start of a sound or clip bar trims what it plays: the rest stays
   where it was in time.
   Escape during a drag puts the mark back, and **Undo** reverses a drag
   in one step. The preview stays open while you edit the timeline.
7. Press **Play**. A timeline plays from the start unless **Play On
   Start** is off.

With the keyboard, Tab to the sheet. Left and Right move the playhead
one frame; Ctrl+Left and Ctrl+Right jump to the previous or next mark
and select it. Alt+Left and Alt+Right nudge the selected mark one frame,
and Delete removes it. A track keeps its last key. The lists under the
sheet hold the exact values.

To make something happen at a moment, such as a sound or a line of
dialogue, choose **Add Event** under **Events**, set its time and give it
a name. Scripts on the Timeline's object then get `on_animation_event`
with that name when playback reaches it. Set **Event Value** to
**Number** or **Text** to pass a value with it, such as a height or the
line to show; the script receives it as the fifth argument:

```lua
on_animation_event = function(transform, properties, name, host, value)
    host.log(name .. " " .. tostring(value))
end,
```

`value` is `nil` for an event set to **None** and for Animator events. A
script that takes four arguments still runs. Text holds at most 128
bytes.

Eight more lists under **Events** cover the rest of a cutscene, with no
script:

- **Activation** switches an object on from **Start** until **End** and
  off outside its ranges while the timeline plays. Use it for a lamp, a
  prop or an effect that appears for a moment. Its scripts get
  `on_enable` and `on_disable`. It cannot switch the Timeline's own
  object or a parent of it.
- **Audio** plays an **Audio Source** once at its **Time**, at its
  **Volume**. Tick **Trim** to play part of it instead: it sounds for
  **Length** seconds from **Clip In** seconds into the sound, rising over
  **Fade In** and falling over the last **Fade Out**. A trimmed sound
  follows the timeline: pausing pauses it, stopping stops it, and a seek
  into it starts it at that point.
- **Camera Cuts** makes a **Camera** the active one at its **Time**.
  **Blend** is how many seconds the view takes to move to it; 0 cuts.
- **Animations** starts an **Animator**'s **State** from its beginning
  at its **Time**, so a character can wave at 2 s and walk at 4 s. The
  Animator needs a [state machine](animation.md#switch-clips-with-a-state-machine).
  **Cross-Fade** is how many seconds it blends from the state it was in;
  0 switches at once. The Animator's own transitions carry on from there.
- **Clips** plays one of a model's clips on its **Animator** from
  **Time** for **Length** seconds, with no state needed. **Clip In** is
  where in the clip it starts and **Speed** how fast it plays; a clip
  shorter than its **Length** repeats. While it plays it replaces what
  the Animator shows, and the Animator carries on afterwards. Paused or
  stopped inside a clip, the pose holds. With **Apply Root Motion** the
  clip's travel moves the object. **Clip** lists the clips of the
  Animator's model.
- **Fades** fades the whole game picture to a **Color** (black unless you
  pick one) from **Start** to **End**, Game UI included; see
  [Fade the screen](#fade-the-screen).
- **Effects** plays a **Particle System** from empty at **Start**. Tick
  **Set End** to stop it emitting at **End**; its particles live out.
  Without an End it stops at the Timeline's end. Looping or seeking back
  before **Start** empties it. A seek while paused starts nothing; the
  effect starts when playback goes on.
- **Timelines** plays another **Timeline** inside this one from
  **Start**; see [Play a Timeline inside another](#play-a-timeline-inside-another).

Sounds, cuts and animations happen when playback passes them, once per
loop; trimmed sounds and clips play wherever the playhead is in them.
A seek from a script skips the others, as it skips events. A disabled
Audio Source, Camera or Animator is skipped. If you rename or remove a
state, entries naming it show their **State** in the warning colour and
are skipped until you pick another.

Deleting an object also removes the tracks that move it and the entries
that name it or its components. **Undo** brings them all back.

Give a moving platform a **Kinematic** Rigid Body so it carries what
stands on it. A [script](scripting.md) can play, pause, stop and seek a
timeline through the [Timeline API](../LUA-API.md#timeline). Open the
[timeline sample](../../examples/content/timeline/lift-and-door.scene.json)
for a lift that carries a ball, a door that opens, a script that hears
two events, a lamp switched on while the lift is up, a trimmed chime
that fades, a cut to a second camera and a walker the timeline switches
from idling to walking and back, then plays a clip on it with no state.
Sparks fly from the front post by the door as the lift rises, and the
picture fades in from black over the first second of each loop.

## Fade the screen

A **Fades** entry is a stretch from **Start** to **End**. **Direction**
**Out** fades the picture to its **Color**; **In** fades it back.
**Ease** shapes the fade as it shapes keys, except **Curve**. After an
Out the colour holds until the next In, so a fade to black, a hold and a
fade back are two entries. The fade covers the whole game picture,
Game UI included, in the **Game** view, in **Window → Timeline** while
stopped and in a built game; with split screen it covers the whole
window. **Pixel Size** bars stay black. The Scene view shows no fade.

The fade follows the Playhead: scrubbing back before an Out removes it,
and stopping the Timeline or destroying its object clears it. A paused
Timeline holds its fade. Of two Timelines fading at once, the stronger
fade shows.

To fade only part of the picture, or to keep some Game UI above the
fade, key a full-screen Game UI element's **Opacity** instead, as in
[Dim a light or fade a title](#dim-a-light-or-fade-a-title).

To try it in the timeline sample: press **Play** and watch the picture,
Game UI included, fade in from black over the first second of each
loop. Stopped, select **Director**, open **Window → Timeline** and drag
the Playhead from 1 s back to 0 s: the preview darkens as you scrub.
Under **Fades**, **Add Fade** adds one going Out over the first second.

## Play a Timeline inside another

A **Timelines** entry names another Timeline and a **Start**. From
Start, the other Timeline's time is the time since Start times its own
**Speed**, so pausing, seeking or scrubbing this Timeline moves it too.
It plays to its own end, or to **End** with **Set End** ticked; a
looping one plays until this Timeline ends. Before its entry it waits at
its start, and after it at the time it ended, left as its own settings
say. While it is played this way its **Play On Start** is ignored.

Its events reach the scripts on its own object, and its sounds, cuts
and animations play, once each, as when it plays alone. A Timeline
cannot play itself, directly or through others: such a change is
refused. Play refuses a loop it finds and more than 8 Timelines
inside each other, with a warning in the Console.

## Shape motion with curves

A key whose **Ease** is **Curve** follows a curve you shape, like a key
with tangents in Unity's Curves view or Unreal's Curve Editor. The
sample's door opens on an **Overshoot** curve: it rises past its open
height and settles back.

1. Open a key in the Inspector and set **Ease** to **Curve**. A plot of
   the stretch to the next key appears under it, from its start at the
   bottom left to its end at the top right. The curve starts with the
   shape of the key's old ease, so the motion does not change yet.
2. Drag either handle. Left and right is time, up and down is how far
   along the change it is: above the top line the value passes the next
   key's and comes back, below the bottom line it first moves the other
   way. Escape during a drag puts the handle back.
3. **Preset** sets both handles at once: **Ease In**, **Ease Out**,
   **Ease In Out**, **Overshoot** or **Anticipate**.

To see a whole track, choose **Curves** in the **Window → Timeline**
pane. It replaces the sheet with a plot of one track over the Timeline's
length: a line for each of position, rotation (in degrees) and scale X,
Y and Z, or for a property track's value or colour channels. Pick the
track in the menu at its top, and click a channel's name to hide or show
its line.

- Drag a key's point up or down to change that channel's value at the
  key, or sideways to move the key in time.
- On the line you last dragged, a **Curve** stretch shows its two
  handles; drag one to reshape the stretch.
- Click elsewhere in the plot to move the playhead.

Each drag is one **Undo** step, and Escape during a drag cancels it. The
plot fits the track's time and values. A Timeline file's keys are edited
here too, and each drag writes the file once.

Each handle's time stays in 0 to 1 of the stretch and its value in -1
to 2. Toggles and whole numbers still hold until the next key. Animation
Clip and Timeline files use the same eases and curves.

## Record keys by moving objects

**Record** in the **Window → Timeline** pane keys objects as you pose
them, like Unity's Record button or Unreal's Auto Key.

1. Pin the Timeline in the pane and move the **Playhead** to the moment
   to key.
2. Choose **Record**. It is filled red while on, and pauses **Play
   Preview**.
3. Move, rotate or scale an object that has a track: with the gizmo, in
   the Inspector, with **Move to View**, **Align with View**, the
   Local Transform menu's pastes and **Reset Local Transform**, or
   **Place Selection on Ground**. Its key
   at the Playhead is updated, or a new key is added there. A new key
   takes the ease and curve of the key before it.
4. **Undo** reverses the move and the key in one step.

The Scene view keeps showing the objects as they are saved, not as they
are keyed at the Playhead. Only the numbers you change are keyed: the
rest of the key comes from the track at that moment. So nudging a door
up keys only its height, and its keyed rotation and scale stay.

Changing a field the Timeline can key, such as a light's **Range**, on an
object that is in the Timeline keys it too: the object has a track, a
property track or an Activation, or one of its components has an Audio,
Camera Cut or Animation entry. The field's property track gets a key at
the Playhead, and is added at the end of the list when the field has none.
The change and its key are one **Undo** step. On a Timeline that plays a
Timeline file, the keys go into the file, in that same step.

Objects without a track move as usual and are not keyed; add a track
first to key one. A track that already has 256 keys, or a new field when
the Timeline has 64 property tracks, gets a warning in the Console and the
change is kept. **Record** turns off when you press
**Play**, close the pane or pin another Timeline, and is unavailable
while the Timeline's object is locked. Edits from an AI app never record.

## Dim a light or fade a title

A property track keys one value of one component. Every number, whole
number, toggle and colour a script can set can be keyed, such as a
light's intensity, colour, range, spot angle or area size, a camera's field of view,
clip planes or orthographic size, a sound's volume, a sprite's frame, or
a Game UI element's colour, opacity, position or size, one number at a
time. The [Visual Script guide](visual-scripts.md) lists them all; its
text fields cannot be keyed. The timeline sample dims the sun while the
lift is up, fades its title in over the first second and dims the title's
panel from 2.5 s to 5 s with its Opacity. To fade the whole picture, use
[Fades](#fade-the-screen); a full-screen element's Opacity is the way
to fade under part of the Game UI.

To add a track from the **Window → Timeline** pane, choose **New Track**.
It lists each field under its object and component; type in its search
box, such as `range`, to narrow it. A field that has a track, or that the
component's kind or view does not use, such as a directional light's
range, is greyed out; hover it to see why. The new track starts with one
key at the Playhead holding the field's present value. The sheet shows
each property track's value at the Playhead at the right of its name, so
values the views do not draw, such as a sound's volume, can be read while
scrubbing.

To key a light's range by hand in the timeline sample: select **Director**,
open **Window → Timeline**, set the **Playhead** to 2.5 s (or choose
**Next Key** twice), and choose **New Track**, type `range` and pick
**Range** under the lamp's light (Lamp · Light). The row
Lamp · kind.range appears with a key at 2.5 s holding 8; open it under
the track in the Inspector and set its **Value**. With **Record** instead: choose **Record**, select
the lamp, set its light's **Range** to 12, choose **Next Key** twice and
set **Range** to 2. The track gets a key of 12 at 0 s and 2 at 2.5 s,
and each change is one **Undo** step.

1. Select the object with the **Timeline**. Under **Property Tracks**,
   pick the **Component** to change, such as the sun's light, then its
   **Field**, such as `intensity`. Fields that cannot be keyed are greyed
   out; hover one to see why. Choose **Add Property Track**. The track
   starts with one key at 0 holding the field's present value.
2. Choose **Add Key** under the track. The key lands one second after the
   last and holds the field's present value. Open it to change its
   **Time** and **Value**. **Use Present Value** copies the field's value
   into a key you already have.
3. **Ease** shapes the stretch to the next key, as for transform keys. A
   colour changes each channel on its own. A toggle and a whole number,
   such as a sprite's frame, hold until the next key. A value outside the
   field's range is held to it, as the Inspector holds it.
4. The sheet shows the track as a row named after its object and field.
   Drag its keys as you drag transform keys. Click in the ruler or choose
   **Preview**: the Scene view and the Inspector show the values at that
   moment, and the **Window → Timeline** pane shows them in Game. The
   scene is not changed; **Exit Preview** shows the saved values again.
5. Press **Play**. Each tick the timeline plays, it writes the value where
   the matching script setter writes, such as `Light:set_intensity` or
   `Light:set_range`. A script that calls that setter in the same tick
   wins for that tick.

If the object, the component or the field is removed, the track says
that it does nothing and why, and is skipped in play. Deleting the object or
removing the component removes its tracks with it; **Undo** brings them
back. An AI app edits `property_tracks` through `scene_components_edit`,
which refuses a new track on a field that cannot be keyed.

## Direct a camera sequence

Open [Signal Run](../../examples/content/signal-run/README.md), select the
director and choose **Open in Timeline** in its Inspector. The **Window →
Timeline** pane also has a sequence picker. Selecting the cart or a camera in
Hierarchy keeps the director in the pane.

Choose **Show Game** to see the directed shot. Use **Play Preview** to rehearse the
cuts in Edit mode. Click the ruler or type a time under **Playhead** to seek.
Click **Pause Preview** to hold the shot. With the sheet focused, Space toggles
playback and the Left and Right arrows jump between marks. Scroll over the sheet
to zoom around the pointer, middle-drag to pan, or choose **Fit Sequence**.

Drag a camera cut along its track and use **Edit → Undo** to restore it. An
instant cut changes cameras on the first Play tick that reaches its cue.
Seeking to the cue shows that tick. A blended cut moves between the
outgoing and incoming poses. Signal Run switches to the cart at 1.25 s and
starts the return to the wide view at 3.25 s. **Play** on the main toolbar
runs the full game, including scripts and audio. Closing the Timeline ends the
private Game preview.

An AI app can describe `scene_timeline_shot_inspect` through `rot_tools`.
Pass the current scene guards, the Timeline object and component IDs, and
the desired seconds to read the camera IDs, blend weight and pose. Edit
`camera_cuts` through the shared `scene_components_edit` command. Both
editing workflows share Undo and the ordinary scene build.

## Reuse motion with Animation Clips

An **Animation Clip** is a file of keys, events and property tracks that
any number of objects play, each from where it stands. Open
`examples/content/animation-clips/clips.scene.json` as a project: two
coins share the Spin clip, two platforms share Bob at different
speeds, and two doors share Open. Door B opens on its own; door A
waits until the ball lands on the yellow pad, whose script calls
`play()` on the door's Animation Player and then places a third coin
from `Coin.prefab`, which plays Spin too.

1. In **Assets**, choose **Create → Animation Clip…**, or right-click a
   folder and choose **Animation Clip…**. Name it; the file is
   `<name>.anim.json`.
2. Select an object and choose **Add Component → Animation Player**. Pick
   the clip under **Clip**. **Play on Start**, **Loop** and **Speed** work
   as on a Timeline.
3. The card shows the clip's dope sheet on this object. Drag or add keys
   there: each change rewrites the clip file as one **Edit → Undo** step,
   and every object that plays the clip changes with it.
4. Choose **Preview** to play the clip on this object in the Scene view
   without Play.

To turn motion you keyed on a Timeline into a clip, choose **Save as
Animation Clip** under a track. The track's keys, the Timeline's events
and length, and property tracks on the same object's first component of
each kind go into `Assets/<object name>.anim.json`. The Timeline itself is
not changed. The saved track is the one the scene holds, so let an edit
in the card apply first.

How a clip moves an object:

- Each key's change since the clip's first key is added to the object's
  saved position and rotation, and multiplies its scale. Two objects in
  different places with the same clip each move from their own place.
- A number that every key holds at the first key's value, such as Y in a
  sideways slide, is never written. A script can move that number while
  the clip plays.
- Rotation changes are added as Euler angles. This is exact for a turn
  about one axis; a clip that turns about two axes at once can look
  different on an object that is already turned.
- A property track keys the first component of its kind on the object,
  such as its first Light. When the object has none, that track is
  skipped with one Console warning. A player whose clip file is missing
  plays nothing and warns once.
- Each key keeps its **Ease** and, for **Curve**, its two handles, so a
  clip shapes each stretch as a Timeline does. The card's sheet moves
  keys only; shape the curve on a Timeline track and choose **Save as
  Animation Clip**, or edit the file.
- Events reach `on_animation_event` on the player's object.
- A clip with no keys does nothing.
- On an object whose **Net Sync** follows another game, the received pose
  replaces the clip's.

Scripts open the player with `host.self:component("AnimationPlayer")` and
call `play`, `pause`, `stop`, `set_time` and `set_speed`, as with a
Timeline. Play and builds read the clip files a scene and its prefabs
name, so moving or renaming a clip in **Assets** keeps every player that
uses it, and **Find Uses** on a clip lists them.

An AI app reaches clips through `rot_tools`: `project_animation_clip_inspect`
lists clip files or reads one, `project_animation_clip_create` writes a new
file, and `project_animation_clip_edit` replaces a clip's content as one
Undo step, guarded by the digest the inspect returned. It adds a player
with `scene_components_edit` and the type `animation_player`.

## Use one sequence in several scenes

A *Timeline file* holds a sequence once, for any number of scenes, as a
Timeline Asset does in Unity or a Level Sequence in Unreal. Where a
Timeline names an object, the file names a *slot* such as "Door", and
each scene's Timeline binds the slot to one of its own objects. Open
`examples/content/timeline-files` as a project: the yard binds Door to its
Gate and the dock binds it to its Hatch, and both play
`Assets/Gate.timeline.json`.

1. Key a Timeline as usual, then choose **Save as Timeline File** on its
   card. The tracks and lists go into `Assets/<object name>.timeline.json`
   with a slot for each object they name, called after it, and the
   Timeline switches to play the file with each slot bound to that object.
   **Edit → Undo** reverses both and removes the file.
2. In another scene, add a **Timeline** and pick the file under **Timeline
   File** in the Inspector. A row for each slot appears under **Slots**;
   pick the object in this scene that the slot drives. **Duration** comes
   from the file; **Speed**, **Play On Start** and **Loop** stay on each
   Timeline.
3. Choose **Play**. Changing the file changes every scene that plays it.

How a slot is played:

- A track moves the bound object through the file's keys. Keys are poses
  in the scene, as on any Timeline, so an object bound in another scene
  moves to the same places.
- A sound, camera cut or **Animations** entry uses the first Audio Source,
  Camera or Animator on the bound object. A property track keys the first
  component of its kind there, such as the first Light.
- A slot bound to nothing, or to an object without that component, is
  skipped with one warning in the Console.
- A slot with an activation cannot be bound to the Timeline's own object
  or a parent of it; the Inspector leaves those out.
- Deleting a bound object clears its slot; **Undo** binds it again.

**Window → Timeline** edits the file from any scene that plays it, as a
Timeline Asset is edited in Unity's Timeline window. The pane shows the
file as this scene binds it; its header names the file, says how many
saved scenes play it, and holds the file's **Duration**.

- Drag keys and entries, use **Curves**, delete marks with Delete, add a
  field with **New Track** and use **Record**, as on a scene's own
  Timeline. Each finished edit writes the file once, as one **Undo** step;
  a drag writes when it ends.
- An edit changes the file for every scene that plays it. Another open
  editor that plays the file shows the new keys without reopening.
- Entries of a slot this scene leaves unbound are kept as they are.
- A track for an object without a slot offers a button, Add Slot
  and the object's name: it binds a new slot named after the object and
  makes the edit as one step. That
  step changes the scene too. **Cancel** drops the edit.
- An edit the file cannot hold is refused with the reason, for example a
  second Camera or Light on one object: a slot uses only the first.
- If another program changed the file since the editor read it, the edit
  is refused; the editor reads it again on its next Assets scan.

**Find Uses** on the file in **Assets** lists the scenes and prefabs that
play it, and renaming or moving it keeps them.

An AI app reaches files through `rot_tools`:
`project_timeline_inspect` lists files with their slots or reads one,
`project_timeline_create` writes a new file, and `project_timeline_edit`
replaces one's content as one Undo step, guarded by the digest the inspect
returned. It plays a file by setting a Timeline's `sequence` to the file's
ID and its `bindings` (slot name to object ID) with
`scene_components_edit`.

A scene that uses `sequence` or `bindings` cannot be opened by an editor
from before Timeline files: that editor refuses fields it does not know.

## Save a Timeline as pictures and sound

**Window → Render Sequence** plays the saved scene unseen and saves every
picture of a Timeline as a PNG file, with one WAV of the same length. Each
picture gets the time it needs, so a slow computer gives the same film.

1. Save the scene. The run uses the saved files.
2. Choose **Window → Render Sequence** and pick the **Timeline**. Clear
   **Whole Timeline** to set **From** and **To**.
3. Choose the **Size**, the **Pictures per s** and the **Samples**. More
   samples give smoother edges and motion and take that much longer.
4. Clear **Game UI** to leave out the Canvas on screen and the HUD.
5. Check the **Folder** and press **Render**. When it holds files, the window
   asks first. Only the files of an earlier run are replaced.

You can go on working. The window shows the newest picture and the time left.
**Cancel** keeps the pictures so far, with sound of the same length. The game
starts with no saved data, and its own saves are gone after the run. It has no
network and plays no sound aloud.

The files are `frame_000000.png` and on, and `sound.wav`. When FFmpeg is on the
computer, the window shows the command that joins them into a video. Rot does
not run it.

The run plays the game from its start. A Timeline without **Play On Start** is
started with it, and does not wait for the script that starts it in the game.
The pictures end early when the Timeline loops, the game loads another scene,
or it stops the Timeline. When a script pauses the Timeline, pictures go on
until it plays again, for up to ten seconds.

A built game does the same from a terminal:

```sh
./application --render-sequence Director --output ~/film --size 1920x1080 --rate 24 --samples 8
```

`Director` is the name of the Timeline's object. `./application --help` lists
every option.

## Limits

- Property tracks key the numbers, whole numbers, toggles and colours a
  script can set. A field Play cannot change, such as a body's mass, is
  refused: it cannot change during Play. Text, vectors, references to
  assets and fields inside lists cannot be keyed. A light's shadow
  strength has no field yet.
- A curve shapes all of a key's channels together: there are no
  separate tangents per channel, and no weighted or broken tangents. The
  Curves view does not zoom or pan, and does not select several keys.
- **Preview** plays no sound: a keyed sound's values show only beside its
  track. Values that act on running systems, such as a navigation
  agent's speed, show there too and are not simulated.
- A keyed toggle does not switch the other toggles of its group off.
- Keys are moved one at a time: there is no multi-select.
- **Preview** does not run physics, scripts or sounds, and does not preview
  Animator states. It shows **Clips** poses; sounds are not heard while
  scrubbing.
- An **Animations** entry needs an **Animator** with a state machine; use
  **Clips** for a clip without a state.
- Clips that overlap on one Animator do not blend: the one that started
  last shows. A clip saved as an Animation Clip file cannot go on the
  **Clips** row.
- An event carries a name and at most one number or text. An Animation
  Clip is the reusable form for one object's keys; a Timeline file for a
  whole sequence.
- A slot binds one object, and uses its first sound, camera, Animator or
  component of a kind. The Inspector's sheet of a Timeline file scrubs
  only; edit it in **Window → Timeline**.
- **Record** keys a field only on an object already in the Timeline.
- A fade does not fade sound. **Preview** shows fades, but not
  **Effects** or other Timelines played inside: those show in Play.
- An effect starts and stops its Particle System; its fields cannot be
  keyed. A Timeline can be played inside only one other.
- The Timeline pane's scene count reads saved scenes; prefabs that play the
  file are not counted.
