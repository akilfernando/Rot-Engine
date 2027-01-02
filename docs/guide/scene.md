# Build a scene

Start with the **Basic 3D** project from [Getting started](getting-started.md).

## Organize objects

1. Select **Cube** in the **Hierarchy**. The **Inspector** shows its
   **Transform** and **Mesh Renderer**.
2. Right-click **Cube** and choose **Create Child → Create Empty**. The
   **Empty Object** appears under the cube. Its transform is relative to
   the cube, so the two move together when you move the parent.
3. Select the parent again. Use **Frame Selected** from its context menu
   to center the Scene view on the assembly.
4. To put a primitive directly in the scene, open **Object → 3D Object**
   and choose a shape. A new object appears at the center of the Scene
   view, where it orbits. Use the Hierarchy search field to find an object
   by name when the list grows.

With a Hierarchy object row or the Scene view focused, use **Ctrl+C** to
copy, **Ctrl+X** to cut, and **Ctrl+V** to paste. Use
**Command** in place of **Ctrl** on macOS. Copy and Cut include children
and components. Undo reverses each Cut or Paste in one step. To change
the bindings, open **Help → Keyboard Shortcuts…**.

To reuse a self-contained hierarchy, copy it, open another scene in the same
project, and choose **Edit → Paste** or press your Paste shortcut. Built-in
meshes, plain UI and references to objects copied together can travel with
the hierarchy. Scripts, animators, asset or material dependencies, named
render textures and references to objects outside the copy block the whole
paste. The error identifies the first object and dependency to address.

### Find objects by type or tag

The Hierarchy search matches names and IDs. Add a token to filter:

- `t:<type>` keeps objects with a component of that type. Type the
  Inspector name without spaces (`t:SpotLight`) or the component's wire
  name (`t:mesh_renderer`), in any case. A type matches by its start, so
  `t:light` finds Point, Spot and Directional Lights and Light Probes.
- `tag:<tag>` keeps objects with that tag, in any case.

Other words still match the name or ID, and an object must match every
part, so `t:light lamp` finds lights named Lamp. When no component type
starts with the text after `t:`, the word is searched as part of a name,
so an object called `t:rex` is still found. The **Type** menu beside the box
lists **All Types** and the types in the scene; choosing one writes its
`t:` token into the box. Escape or the clear button removes it.

### Put objects in folders

A folder sorts the objects at the top of the scene: lights in one, trees in
another. It is not an object. It has no transform and no components, scripts
cannot see it, and Play and builds leave it out.

1. Select objects at the top of the scene and choose **Object → Folder from
   Selection**, also in the Hierarchy's context menu. A new folder holds them
   and its name is open to type.
2. Or choose **New Folder** in the Hierarchy's **Create** menu or in
   **Object**, and drag objects onto it. With a folder chosen the new one is
   inside it.

| To | Do this |
| --- | --- |
| Rename a folder | Click it, then press **F2** |
| Take an object out | Drag it onto the scene's own row at the top, or beside an object that is in no folder |
| Put a folder in another | Drag it onto the middle of the other |
| Change the order of folders | Drag one onto the upper or lower edge of another |
| Delete a folder | Click it, then press **Delete**. What is in it stays and goes to the folder above |

Folders come first in each place, then the objects. The number at the right
is how many objects are inside, those in inner folders included and children
not. Click a folder to select those objects; **Ctrl**-click adds them to the
selection. Its eye and lock act on everything below, also on what you put in
later, and only in the Scene view. They and the closed folders are kept with
the editor's settings, not in the scene file.

Children follow their parent. An object that gets a parent leaves its folder,
and a child dropped on a folder leaves its parent and stays where it is in
the world. Dropped beside an object, it joins the folder that object is in.
A folder never changes the order of objects in the scene, which is the order
they are drawn and started in. Each of these is one **Undo** step.

- **Duplicate** keeps the copy in the same folder. A paste goes into the
  chosen folder, or into the folder of the selected object.
- **Group Selection** puts the group in the folder all its objects were in.
- **Save as Prefab** leaves the instance in its folder. A prefab file has no
  folders. **Export Package…** copies a scene file as it is, folders included.
- **Move to Scene** keeps the folder: one with the same name is used in the
  other scene, or made.
- By **Name**, folders are listed A to Z before the objects.
- Search finds folders by name and shows the folder of each object.

An older Rot Engine does not open a scene that has folders. See
[Upgrade a project](upgrading.md#scenes). If two versions of a scene are
merged by hand and the result names a folder or an object that is gone, the
scene is refused with a message that names it: take that line out of
`folders` in the file.

### Sort the list by name

The menu at the right of the Hierarchy's header switches between **Scene
Order** and **Name**. By **Name**, the objects under each parent are listed
A to Z, ignoring case, with numbers in names read as numbers, so `Crate 2`
comes before `Crate 10`. Objects with the same name keep their scene order.
Objects the game creates in Play are sorted the same way among themselves.
Search results follow the order shown.

Sorting changes only the list. The scene file, the order objects are drawn
in and what scripts see stay in scene order, and the scene is not marked
changed. While sorted, dragging onto an object still makes it the parent,
and Shift-click selects the rows as shown. Dropping between rows and
**Move Up** and **Move Down** are off, because a sorted list cannot show
where the object would go; switch back to **Scene Order** to arrange
objects. The choice is kept with the editor's settings.

### Expand or collapse a branch

Alt+click an arrow to open or close that object and everything under it.
With a row focused, **Alt+Right** and **Alt+Left** do the same. The row's
context menu has **Expand Branch** and **Collapse Branch**, and
**Object → Expand All** and **Object → Collapse All** act on the whole
tree. They are also in the command palette and can be given a shortcut in
**Help → Keyboard Shortcuts…**.

### See objects the game creates

During Play, with the Inspector on **Play Values**, the Hierarchy also lists
the objects the running game made: copies from `host.spawn`, network spawns,
and the objects of scenes loaded with `host.load_additive`. Each sits under
its parent, after the parent's own children, or at the top level when it has
none. Its name is in italics with a **Runtime** tag; hover it for details. A
spawned prefab shows the prefab's name.

Click a runtime row, or reach it with the arrow keys, to see its components
and live values in the Inspector, read-only, and its outline in the Scene
view. **Frame Selected** works on it. It cannot be renamed, dragged,
duplicated, deleted or saved as a prefab; its context menu says why. When
the game destroys it, or Play stops, its row goes and the selection clears.
The search box finds runtime objects by name, ID, `t:` type and `tag:` tag
and lists them after the scene's own. **Scene Values** shows the scene's
objects alone. The Hierarchy lists the first 2,000 runtime objects; one row
counts the rest, and search still finds them.

## Position the assembly

1. Select an object and choose **Move**, **Rotate**, or **Scale** on the
   toolbar to change the gizmo in the **Scene** view.
2. Use the transform fields in the Inspector for precise edits.
   **Position** and **Scale** are relative to the parent, and
   **Rotation** is in degrees.
3. Open **Snap** and enable **Snap While Dragging**. **Distance** sets
   the move increment, and **Angle** sets the rotate increment. The toolbar
   reads **Snap On** while snapping is enabled.

4. Choose **Snap Selection to Surface** in **Snap** or the viewport's
   **Tools** menu, or press **V**. Drag in the Scene view and release on a
   visible surface. The selected geometry rests against that surface, and
   **Undo** restores the entire selection in one step. Press **Escape** to
   cancel while dragging, or release over empty space.
5. To line objects up corner to corner, choose **Snap Vertex to Vertex**
   in **Snap** or the viewport's **Tools** menu, or press **Shift+V**.
   The vertex of the selection nearest the pointer shows as a handle.
   Drag it onto a vertex of another object and release: the selection
   moves so the two vertices meet, as one Undo step. Vertices of Mesh
   Renderers (built-in shapes, imported meshes at the level of detail on
   screen, and the Cube's corners) and of sprites count; skinned meshes,
   foliage, tilemaps, decals, water and locked objects do not. In 2D each object keeps
   its depth. Release away from a vertex to try again, or press
   **Escape** to stop.
6. To bring an object to the part of the scene you are looking at, choose
   **Object → Move to View** or **View Presets → Move to View**. The
   selection keeps its rotation and scale, and its center lands on the
   point the Scene view orbits. **Align with View** also gives one object
   the view's position and rotation, so a camera placed this way sees what
   the Scene view sees. Each is one Undo step, and both wait for Stop
   during Play.

## Find a property in the Inspector

Type part of a property's name in the **Search Inspector** field at the top
right of the Inspector, beside the object's name, or press **Ctrl+I** to go
to it. Only rows whose names
contain the text stay, in any case, and a component with no matching row is
hidden. When a component's title matches, all of its rows show. Collapsed
components with a match open while the search is on and close again when it
is cleared. Escape or the clear button brings every row back.

The text stays when you select another object, so you can compare one
property across objects. It works with several objects selected and with
Script properties. A field you are typing in is never hidden while you type.
Buttons and other controls that are not property rows stay in any component
that is shown. **Add Component** still works; a component added during a
search shows if it matches.

## Drag a number and watch the scene

Drag a number in the Inspector, such as a light's **Intensity** or a
collider's size, and the Scene view follows the pointer: the picture, the
wires, the ranges and the boxes. A camera's **Vertical FOV** shows in the
Inspector's Camera Preview. Letting go saves the value as one Undo step.
Press **Escape** before that to put it back.

Some things change only when you let go:

- The **Game** view and a running game.
- Any number, when the editor needs more than 16 ms for each movement, as
  it can in a scene with a large terrain or thousands of objects.
- Numbers in a clip, a Timeline or a curve, and every number while a clip or
  Timeline preview is open.
- The previews of a Particle System and a Sprite Animator, the outlines of
  Navigation Areas, **Walkable Ground** and the gizmos of editor scripts.
- Numbers in windows outside the Inspector, such as Project Settings.

A value the scene cannot use is not drawn: the last good picture stays.

## Edit several objects at once

Select several objects and the Inspector shows the components they share.
A field whose values differ reads **Mixed**. Type a value to set it on
every object, or type `+=1` to add to each one's own value. Each edit is
one Undo step, and fields you leave alone keep each object's own value.
Drag a number's label to scrub it on every object; the Scene view follows
and the change is saved when you let go. A number out of range is refused, and the field names
the range, such as "Enter 0 to 16."

A multi-selection can edit these components:

- **Transform**, **Collider**, **Rigid Body**, **Light** (not
  Directional), **Audio Source**, **Particle System** with Noise and the
  Trigger and Count of each Sub Emitter, and the Game UI **Canvas**,
  **Text**, **Image** and **Button**.
- **Camera**: Priority, Projection, Vertical FOV or Size, and the
  orthographic clip planes.
- **Sprite Renderer**: Texture, Color, Flip X and Y, Sorting Layer and
  Sorting Order.
- **Animator**: Playback Speed, Apply Root Motion and Include Height.
- **Animation Player**, **Character Controller** and **Nav Agent**: their
  numbers and switches.
- **Script**, when every object runs the same script at the same place in
  its component list. Numbers, switches, text, choices, vectors and
  references are shared; a property an object never changed shows the
  script's default. Lists, curves and groups say **Edit one object at a
  time**.

Other components, and scripts that differ, show only their Enabled switch.

## Drop assets into the Scene view

Drag a model, mesh or prefab from **Assets** and release it over the
Scene view. It lands on the first surface under the pointer, with its
lowest point resting on that surface. On a slope it touches the slope
without tilting. With nothing under the pointer, it lands on the ground
at height 0 when the ground is within 1,000 units, and otherwise floats
at the depth of the point the view orbits. Hidden and locked objects are
not surfaces. With **Snap While Dragging** on, or **Ctrl** held, the drop
point snaps to the **Distance** increment across the ground and keeps its
resting height. One **Undo** removes the dropped object. Dropping on the
**Hierarchy** still places the object at the scene origin.

## Navigate the Scene view

Choose an axis on the orientation gizmo or in **View Presets** to start in
**Orthographic**. In this projection, right-drag and Alt+left-drag orbit
the view. Panning, zooming and **Frame Selected** also keep the current
projection.

Use the projection menu or click the center of the orientation gizmo to
switch projections deliberately. **View Presets → Free Perspective** and
**Reset Camera** return to perspective. Use **2D** to keep the view on the
XY plane.

**Frame Selected** also works during Play. It frames the selection where
the running game has it in the current frame. Objects removed by the game
are skipped, and objects the game creates do not appear in the Hierarchy,
so they cannot be selected.

### See the scene from several sides

Choose **Window → Four Views** to see the level from **Top**, **Front** and
**Right** around the view you have, and choose it again to go back to the
one view. **Window → Add Scene View** opens one more, up to four; the first
new one looks from the top, the next from the front and the last from the
right. Each is a panel of its own, **Scene 2** to **Scene 4**: drag its tab
to dock it elsewhere, or right-click the tab and choose **Pop Out**. Close
the tab, or uncheck the view in **Window**, to end it.

Each view has its own camera, projection, 2D setting, draw mode and
overlays. The selection, the tool, snapping, Undo and Measure are the same
in all of them. Click, box select, drag a gizmo, paint, drop an asset or
use a shortcut such as **F** in any view, and it acts in the view under the
pointer. A drag stays with the view it began in. The other views show the
move while you drag.

Menu commands, the command palette, **Frame Selected** from the Hierarchy,
**Play From Scene View**, saved views, an AI app's screenshots and
**Set Game Camera from View** use the view you last clicked, scrolled or
chose by its tab. The scene remembers where each view was, as it does for
the first, and layouts keep the views they were saved with.

A view you do not use is drawn again only when what it shows changes, and
a closed or covered one frees its graphics memory. Each view still costs
its own drawing when objects move, so close the ones you do not need in a
very large scene.

### Come back to a view

Each scene remembers its Scene view camera. Close the scene, switch to
another or quit, and the scene opens again where you left it. The editor
also writes the camera when it next draws once the view has been still for
a second. A scene you have never opened starts with the default view.

To keep a view by name, choose **View Presets → Saved Views → Save View…**,
type a name and press **Enter**. A scene keeps up to ten saved views. Choose
a name under **Saved Views** to go back to it at once, or use **Rename View**
and **Remove View** there. **Shift+F1** to **Shift+F4** go to the first four
saved views, in the Scene view and during Play. Change these keys under
**Help → Keyboard Shortcuts…**. Saving, renaming and going to a view are not
Undo steps and do not mark the scene changed. Saved views are not offered
while you edit a prefab in isolation.

### Measure a distance

Choose **Measure** in the viewport's **Tools** menu, then click two points.
The Scene view draws a line between them and shows the distance with its X,
Y and Z parts. A point sits on the surface under the pointer. Press
**Shift+V** (**Snap Vertex to Vertex**) while measuring to snap points to
the nearest corner instead, and press it again to turn that off. A third
click starts a new measurement.

The measurement stays until you press **Escape** or choose another tool.
Measuring never selects, moves or changes anything, and you can still orbit,
pan and zoom.

In **Orthographic**, a click where there is no surface uses the point on the
plane facing you through the view's center. In perspective, such a click
places no point. During Play, Measure reads the running game's surfaces;
vertex snapping is not offered then.

## Isolate the selection

Select one or more objects and choose **View Presets → Isolate Selection**,
**Isolate Selection** in the Hierarchy context menu, or press **Shift+H**.
The Scene view then shows only those objects and their children, and
**Isolation View** appears in its lower-left corner. Other objects are not
drawn and cannot be clicked or box-selected, but their lights still light
the view. Objects you create, paste or drop while isolating join the
isolated set. Selecting something else keeps the set you isolated.

Choose **Exit Isolation** beside the notice, in **View Presets** or in
the Hierarchy context menu to show everything again. Isolation also ends
when you delete the last isolated object, open or reload a scene, or enter
Prefab Mode. Undo and Redo do not change it. **Hide in Viewport** still
hides objects inside the isolated set. Isolation only changes the Scene
view while editing: the scene file, the Game view, Play and builds stay
the same.

## Browse Undo History

Open **Window → Undo History** or search for **Undo History** in the command
palette. The panel labels editor and AI edits and marks the current state
and actions available to redo. A grouped edit appears as one action.

Click a state to go to it. With the panel focused, use **Up** or **Down** to
choose a row, then press **Enter** to go there. Choose **Initial State** to
return to the state before the first edit. A new edit after Undo replaces
the redo actions. History belongs to the open editing session and starts
fresh when you open another scene.

## Select cameras, lights, decals and sound sources

Click an icon to select its owning object. Hover over it to see the object
name and component type. **View Presets → Scene Icons** lists each kind
of icon: **Camera**, **Point Light**, **Spot Light**, **Area Light**,
**Directional Light**, **Light 2D**, **Lens Flare**, **Decal** and **Audio
Source**. Clear a kind to hide its icons, or use **Show All** and
**Hide All**. A hidden kind cannot be hovered or clicked.
The setting applies to the Scene view across projects.

## Compare Scene, Game and a camera

Choose **Window → Scene and Game Side by Side** to edit the scene while
watching the game camera. Drag either tab to rearrange the views. To reopen a
closed tab, use **Window → Scene** or **Window → Game**. Press
**Shift+Space** over the Scene view to fill the editor with it, and again to
restore the panels.

Select an object with a **Camera** component to see its view in the
**Inspector**. The preview follows the selected camera. The **Game** view
uses the active gameplay camera. **Stats** appears above the Game image so
you can read it alongside the authored HUD.

## Set up a third-person camera

Select an object with a **Camera** component. In **Camera Mode**, choose
**Third Person Follow**, open **Target**, and search for the object to
follow. Enter picks the first match when you are typing. Tab reaches
individual matches. Escape cancels the choice. Picking the target applies
the mode in one Undo step.

Set **Pivot Height** in world units and **Arm Distance** for the clear
view. **Elevation** tilts the arm above or below horizontal in degrees.
**Probe Radius** sets how much space the camera needs around it, and
**Recovery Speed** is how fast the camera moves back out in world units
per second. The camera stays behind the target as it turns and looks at
the pivot. Camera priority and output determine where it appears in **Game**.

### Try a different framing

The **Examples** list beside **Arm Distance** offers two starting points.
**Closer framing** (3 units) shows more of the target. **Wider framing**
(6 units) shows more of its surroundings. Each list entry shows its
distance. Choosing one sets only **Arm Distance**, as typing the value
would, and Undo reverses it. Escape closes the list without a change.
Type any other distance, such as 5.2, when neither suits the shot.
Compare the same Game view, then press **Play** to check how walls pull
the camera in. The Cart Course authors 4.5.

A connected AI app can describe `topic:camera_framing` using `rot_tools`.
That reference lists the same values and edits only `view.arm_distance`
on the camera's complete inspected component.

While stopped, **Game** and **Camera Preview** show the clear arm length.
During **Play**, solid obstacles pull the camera closer, and it extends
at the recovery speed once there is room. Open
[Cart Course](../../examples/content/chase-camera/) and press **Play**
to see the camera pass a wall and follow the cart through a turn.

### Let the player look around

Under **Player Look**, pick an **Axis** action for **Yaw Action** and
another for **Pitch Action**. An action that binds both the mouse and a
gamepad stick turns the view with either; set the mouse's **Sensitivity**
on the action. **Look Speed** is degrees per second at full stick. The
mouse turns by how far it moves: each pixel times Sensitivity turns Look
Speed ÷ 60 degrees, the same at any tick rate.
**Pitch Min** and **Pitch Max** limit how far the view tilts. After
**Recenter Delay** seconds without look input the view returns behind
the target at **Recenter Speed**; a delay of 0 leaves it where the player
put it. With no actions picked the camera stays behind the target. The
probe keeps the turned camera clear of walls as before.

To keep the mouse in the Game view, call `host.set_cursor_locked(true)`
from a script's `on_start`, as the Cart Course does. Scripts can aim the
view with the Camera's `look_yaw` and `look_pitch`. Play stops with an
error naming the action when a picked action is missing or is a Button,
and a connected app's `scene_components_edit` that picks one is refused
with the same message.

For a connected AI app, describe `topic:components` using `rot_tools`.
Read the Camera with `scene_components_inspect`, then pass its complete
component to a guarded `scene_components_edit` replacement with the
`third_person_follow` view. For the active gameplay camera,
`player_view_inspect` reports the stopped pose and the current Play
pose. The selected rig's detail in `scene_components_inspect` reports
its committed Play camera even when another camera is active.

## Aim a camera at a moving object

Select a camera whose **Camera Mode** is **Transform**. Open **Look At**,
search for the object to aim at and pick it; **None** turns the option
off. The camera keeps its own position, and its parent still carries it,
but it turns every tick so the object stays in the centre of the picture,
with the picture upright. **Look At Offset** moves the aim point in the
target's own axes, for example 0, 1, 0 to aim one unit above a
character's origin. **Look At Damping** is how many seconds the view takes
to turn most of the way when the target moves; 0 aims at once. While
stopped, **Game** and **Camera Preview** aim at once.

A Look At camera takes part in priorities, blends and outputs like any
other camera. Looking straight up or down keeps the picture's top where
the camera's back pointed. When the target is destroyed in **Play**, the
camera keeps facing where it last looked; a disabled target is still
aimed at where it stands. Deleting the target while a camera aims at it
is refused with a message naming the camera; pick another target or
**None** first.

A connected AI app sets it with `scene_components_edit`: replace the
Camera with its complete `view`, adding
`look_at: {target, offset, damping}`. `describe topic:components` through
`rot_tools` lists the fields.

An orthographic camera can instead slide across and up to keep an object
in view, with a dead zone and level bounds: see
[Follow the player with the camera](2d.md#follow-the-player-with-the-camera).

## Move a camera along a path

A **Path** is a line through points you place in the scene, like a Unity
spline or a dolly track. Add a **Path** component to an empty object, then
add child objects under it: each enabled child is a point, in Hierarchy
order. Move the points with the Move tool and reorder them in the
Hierarchy to change the line. Every enabled Path is drawn in the Scene
view, brighter while its object or one of its points is selected; the
Game view never shows it. **Smooth** curves through every point; untick it
for straight lines between them. **Closed** joins the last point back to
the first; an open path ends at its first and last points. A disabled
child is skipped. A child that has its own components, a camera or
another Path, is still only a point. A Path takes up to 1000 points and
needs two to have a line; the card says how many it has.

To put a Transform camera on it, open the camera's **Path** and pick the
Path's object. With no **Path Target**, the camera sits **Path Position**
world units along the line from its first point, facing along it. Pick a
**Path Target** and the camera moves along the line to the place nearest
that object every tick, so it keeps level with it; it never leaves the
line, and stops at an end when the object goes past it. **Path Offset**
places it that far ahead along the line, or behind with a negative
number. **Path Damping** is how many seconds it takes to cover most of
the way when the target moves; 0 keeps up at once. A camera that keeps
level with a target follows its own stretch of the line and does not jump
to another stretch that passes close by. Add **Look At** as well to turn
the camera toward the target while it rides; without it, the camera faces
along the line. A Path and an orthographic **Follow Target** do not go
together: picking one clears the other.

Only the drawn view moves along the line: the camera object's Transform
stays where it was authored, as with **Look At**. If the Path's object is
missing or has fewer than two points, the camera stays where its object
is and the Console shows one warning.

Scripts read and set the position: `camera.path_position` and
`camera:set_path_position(distance)`. A Timeline property track on the
camera's **Path Position** moves it along the line over time, like a
dolly shot. `host.find("rail"):component("Path")` measures the line:
`length`, `position_at(distance)`, `direction_at(distance)` and
`nearest_distance(point)`; see the [Lua reference](../LUA-API.md#path).

A connected AI app adds a Path with `scene_components_edit`, `type:
"path"` with `smooth` and `closed`, and creates the points as child
objects. It puts a camera on it by replacing the Camera with its
complete `view`, adding `path: {object, position, target, offset,
damping}`.

## Make a road along a path

A **Path Mesh** makes a road, a track, a kerb or a wall along the
[Path](#move-a-camera-along-a-path) on the same object. The object's first
**Mesh Renderer** draws it in place of its own **Geometry**, so **Material**,
**Tint** and **Cast Shadows** work as usual. **Static** and the levels of
detail do nothing on it.

**Object → 3D Object → Road Along Path** makes all of it in one Undo step: a
smooth Path with three points, a Path Mesh that follows the ground, a dark
grey Mesh Renderer and a Mesh Collider. Move the points with the Move tool,
duplicate one to add another, and reorder them in the Hierarchy. On a path
you already have, add **Path Mesh** and **Mesh Renderer** from **Component**,
and a **Collider** with the **Mesh** shape to stand on it.

| Setting | What it does |
| --- | --- |
| **Width** | Metres from edge to edge, 0.05 to 100. |
| **Thickness** | Metres from the top down to the underside, up to 50. 0 makes a sheet with a top only, which is not seen or stood on from below. |
| **Texture Length** | Metres of path one copy of the material's texture covers. The texture goes once across the width. |
| **Follow Ground** | Lies on the terrain under the path, at the middle and at both edges. |
| **Height Offset** | Metres above the ground, or above the path without Follow Ground. A little keeps the ground from showing through. |

Corners keep the road's width without folding. The outer edge of a sharp
corner is cut short at twice the half width, and a turn of 150 degrees or
more starts a new piece. A closed path has no seam: its texture is
stretched a little so that a whole number of copies fits. A road
never banks in a bend: across, it is level, or as the ground is with Follow
Ground. Very long paths get fewer points; the Inspector says so.

**What counts as ground.** Only terrains do: the enabled Mesh Renderers of
enabled objects that show a `.terrain`, wherever they stand and however they
are turned or scaled. Boxes, models, water and other roads do not. Where
two terrains overlap the road takes the higher. Over a [hole](terrain.md#cut-holes)
or past the edge of a terrain it runs straight from the ground on one side
to the ground on the other, so it bridges the gap; with no terrain at all it
keeps the path's own height. A coarse terrain can still show through a road
between its samples: raise **Height Offset**.

A **Mesh Collider** on the object uses the road as it is drawn, so cars and
characters drive and walk on it, and [navigation](physics.md) treats it as
ground. The road is made again when a point, the path or a terrain changes,
at most once a frame, and is the same in the editor, Play and a built game.
In Play a script can move the points: the road and its collider follow in
the same tick, at a cost that grows with its length. The walkable ground
follows a few ticks later, as with
[any other moved scenery](physics.md#change-the-level-during-play).

A connected AI app adds one with `scene_components_edit`, `type:
"path_mesh"`, beside a `path` and a `mesh_renderer`.

**Component → Flatten Along Path** levels the terrain under the
selected road and blends it back over half the road's width, in one Undo
step. A road that follows the ground gets its own height, evened out; one
that does not brings the ground up or down to the path. It changes the one
terrain under most of the road, which may be moved, turned about Y or scaled
but not tilted. Paint and holes stay.

The [Hill Road sample](../../examples/content/hill-road/README.md) has a car
driving round a closed road over hills, beside a hole into a cellar.

## Frame several objects with one camera

A **Target Group** stands for several objects, like Unity's Cinemachine
Target Group, for a couch co-op or fighting game where one camera shows
every player. Add a **Target Group** component to an empty object at the
top of the Hierarchy (it cannot have a parent, a Rigid Body, a Collider
or a Character Controller, since it moves its object), then press **Add
Member** for each object it stands for, up to 16, and pick the object in
each member's row. **Weight** is how hard a member pulls the centre
toward itself; 0 leaves it out. **Radius** is the room around a member
that a camera fitting the group keeps in view. **Remove Member** takes
one out. Each change is one Undo step.

In **Play**, each fixed tick after scripts and physics, the group's
object moves to the weighted centre of its members that are in the
scene and enabled. A member that is destroyed, disabled or weighs 0 is
left out; with none left the object stays where it was. The move is not
saved into the scene and does not mark it changed; Stop puts the object
back. Name the group's object as any camera's target: a Look At, a 2D
follow, a Path target, Third Person Follow or an orbit's anchor follows
the centre as it would follow one object.

To widen and narrow the view so every member stays in it, turn on **Fit
Group** under a 2D follow, which changes the orthographic size, or under
**Look At** on a perspective camera, which changes the field of view.
**Fit Min** and **Fit Max** are the smallest and largest view it uses;
**Fit Margin** is the world units kept clear beyond each member's
radius; **Fit Damping** is how many seconds the view takes to cover
most of a change. A 2D follow with **Level Bounds** never fits a view
larger than the bounds, so it stays inside them; at an edge a member
may leave the view before the view leaves the level, and a **Fit Min**
larger than the bounds wins, centring the view on them. A view without
its own aspect ratio is fitted for a 16:9 window. A size or field of
view a script or a Timeline sets wins over the fit for the Play
session. With **Snap to Pixels** or a project **Pixel Size**, pixel art
shimmers while the size changes, since the drawn pixel changes size;
give a pixel-art camera a fixed size or a high **Fit Damping**.

Scripts change the members during Play:
`host.find("pair"):component("TargetGroup")` has `add(object, weight,
radius)`, `remove(object)` and `members()`; a change counts from the
next tick. See the [Lua reference](../LUA-API.md#targetgroup).

## Keep a camera inside a box

**Confine To** holds a camera's position inside a box, like Unity's
Cinemachine Confiner: it stops at the walls of a room while its target
walks on. It works on every **Camera Mode**. Pick the object the box
belongs to, often an empty object placed in the room, and set **Confine
Size**, the box's width, height and depth; the box is centred on that
object and turns and scales with it. While the camera is selected the
Scene view draws the box, and a 2D follow's **Level Bounds** as a
rectangle at its target's depth.

In **Play** the position is held inside the box each tick after
everything else that moves the camera: its parent, 2D follow, Path,
Look At, the Third Person Follow arm and its collision probe, an orbit,
and shake. At a face the camera slides along it and comes back with its
target. A camera that looks at something, a Look At target, an orbit's
anchor or the Third Person Follow pivot, turns to keep looking at it
from where it is held; others keep their turn. While stopped, **Game**
and **Camera Preview** show the camera where it would be without the
box. A blend between two cameras eases between their held views; two
cameras held in different boxes can pass outside both while it eases.
Deleting the box's object while a camera names it is refused.

A connected AI app sets both with `scene_components_edit`: add a
component `type: "target_group"` with `members: [{object, weight,
radius}]`, and replace a Camera with its complete `view`, adding
`fit: {min, max, margin, damping}` under `follow` or `look_at`, and
`confine: {object, size}`.

The `examples/content/camera-tools` sample's `group-and-box.scene.json`
shows both: two characters walk apart and together, a third joins the
group from its script for a while, the main camera widens to keep them
in view and stops at the back of the arena box, and the top view in the
corner changes its size to fit them.

## Click the world and pin labels to objects

Scripts convert between pixels of **Game** and the world through a
Camera component. `camera:screen_ray(host.mouse_position())` returns the
ray under the pointer; pass it to `host.raycast` to find what was
clicked. `camera:world_to_screen(point)` returns the pixel where a world
point is drawn, with a flag that is false when the point is behind the
camera or off screen. `label:set_screen_position(x, y)` on a UI Text or
Image centres its object on that pixel. To keep a name or health bar over
a moving object without a script, use **Follow**
([Keep a bar or a name over a character](ui.md#keep-a-bar-or-a-name-over-a-character)).
Pixels are measured from the top left of the
picture, as `host.mouse_position()` measures them, and follow split
viewports, bars and **Render Scale**.

## Shake a camera

`camera:shake({ strength = 3, seconds = 0.6 })` shakes a Transform or
third-person camera's picture for the given time, fading to nothing.
Strength runs from 0 to 10; shakes started together add up to 10 at most.
Only the drawn picture moves: the camera's Transform, physics, sound and
clicks keep the steady view. A shake pauses with the game and ends at
**Stop**. Players who prefer no shake can turn it down:
`host.set_shake_scale(0)` stops all shake, 1 is full strength, and the
choice is saved with the other player settings.

The `examples/content/camera-tools` sample clicks the ground to move a
marker, keeps a label over a moving cart with **Follow**, aims a second camera at the cart
with **Look At**, rides a third along the curved **Camera Rail** beside the
cart (see [Move a camera along a path](#move-a-camera-along-a-path)), and
shakes on Space; C turns shake off or on.

## Split Game or show a camera on a monitor

To split **Game**, set **Camera → Output** to **Viewport** on both cameras.
For two side-by-side views, start with **X** and **Y** at 0, **Width** at
0.5 and **Height** at 1. Then set the right camera's **X** to 0.5. The
coordinates start at the bottom left and scale with the Game window.
Keep **Primary** on for the gameplay camera and turn it off for the
independent camera. Higher **Order** draws on top where rectangles overlap.
**Automatic** uses the full Game view when the camera is selected by
gameplay priority. If the camera already has **Prefer on Tie** set,
use **Clear Preference** before giving it an independent output.

For a monitor, add a separate camera and set its **Output** to **Render
Texture**. Keep its generated name or enter a unique name. It starts at
512×512 pixels and keeps that size when the window resizes. In its
**Exclude Object** picker, choose the monitor object. In the monitor
material, choose the camera's named target under **Base Color Map**.
An exclusion removes that object's geometry and shadows from the camera.
Add children separately when they draw their own geometry. If the editor
reports a cycle, exclude the display objects that would make a camera
sample its own image, directly or through another camera.

## Hide layers from one camera

A camera can leave out whole layers, for example a minimap that skips the
player's weapon. Name a layer under **Edit → Project Settings → Physics**
and choose it in each object's **Layer** row. Then select the camera and
untick the layer under **Culling Layers**. The camera, its **Viewport**
region, its **Render Texture** and **Camera Preview** stop drawing those
objects, their shadows and their particles.
Other cameras and the **Scene** view still draw them. A World Canvas is
hidden with its object's layer. Lights, the screen's Canvas and debug
shapes are never hidden; a hidden object's own light still
shines. To keep a light off some objects, see
[Light only some objects](look.md#light-only-some-objects).

Each Culling Layers change is one Undo step. The camera stores the layers
it hides, so a layer you add later is drawn until you untick it. Deleting
a layer shows its objects again everywhere and clears it from cameras in
the open scene, and its lights reach that slot again. In **Play**,
`object:set_layer` moves an object between layers from the next frame. A render texture's cycle check still reads
only **Exclude Object**: hiding a monitor's layer does not stop a cycle
report, so exclude the monitor itself.

A connected AI app sets `hidden_layers` on the Camera with
`scene_components_edit`: bit `n` hides layer `n`, and a replacement that
leaves it out keeps it. The `examples/content/camera-looks` sample's right
view hides one layer.

## Switch cameras when the player enters an area

A **Camera Area** shows its own camera while the player is inside a box,
for example a fixed view of a room, and hands back when they leave. Add
one with **Add Component** on an object placed in the room. The box is
centred on the object and turns and scales with it; while the object is
selected, the **Scene** view draws it. Set its **Size**, choose the
**Camera** to show, then the **Target**: an object, or **Object with Tag**
and a **Target Tag** such as `player`. Render texture cameras are not
listed, since they never become the Game view.

In **Play**, each fixed tick tests the target's position against every
enabled area; no collider is needed. While the target is inside, the
area's camera is shown over every camera **Priority**, blending in over
**Blend In** seconds. When it leaves, the camera beneath comes back,
blending over the area's **Blend Out** seconds. The camera beneath is the
one priorities and `host.set_active_camera` choose; scripts keep changing
it while an area holds, and `host.active_camera()` reports it. Where areas
holding the target overlap, the highest **Priority** wins, then the first
in the Hierarchy. A game that starts with the target inside an area shows
that area's camera at once. A selected camera's **Active Camera** row
reads *A Camera Area holds its target* while one does. Deleting an area's
target or camera is refused while the area names it; a target or camera
destroyed in **Play** is cleared from the area.

A connected AI app adds `camera_area` with `scene_components_edit`:
`size`, `camera`, `target` or `tag` (not both), `priority`, `blend_in` and
`blend_out`. The `examples/content/platformer-2d` sample switches to a
fixed camera in its back room.

## Reuse the assembly as a prefab

1. Right-click the assembly's root in **Hierarchy** and choose **Save as
   Prefab**, or select it and choose **Object → Save as Prefab** or find
   it with Ctrl+K. The file appears in **Assets** and the assembly becomes
   its first linked instance.
2. Select the prefab in **Assets** and choose **Place in Scene** in the
   Inspector to add another instance.
3. Select a linked child. In its **Prefab** section, click **Select
   Prefab Root** to find the instance it belongs to.
4. Use **File → Save** to keep your scene changes. Keep the prefab's
   `.prefab` file and its `.rotmeta` file together.

A prefab keeps the scale its object had when you saved it. **Place in
Scene**, a drop on the Hierarchy or in the Scene view, and a new variant all
start at that scale, and a parent's scale applies on top. To change it for
later copies, set the root's Scale in Prefab Mode; copies already placed
keep their own. A script gives the whole scale itself: see
[`host.spawn`](../LUA-API.md).

An AI app that places a prefab with `scene_prefab` gets the same scale when
it leaves out `transform`. A `transform` is used as given, all three
vectors, so `[1, 1, 1]` places the copy at unit scale.

### Add and remove objects on one instance

Hang a lantern on one house and take the door off another. Both houses stay
linked to their prefab.

- **Add.** Create, drag in, paste, duplicate or move an object under any
  object of the instance, as anywhere in the Hierarchy. A prefab you drop
  there stays an instance of its own. The row shows **Added** and its name
  is not in italics.
- **Remove.** Delete one of the prefab's objects. Everything under it goes
  too, and the Console names each child you had added there. Undo brings
  it all back.

The **Overrides** list has a row for each: `Lantern · Added` and
`Door · Removed`. **Revert** deletes the lantern, or puts the door back with
the objects under it, at the end of its parent's list. They keep the IDs
they had. **Apply** puts the lantern in the prefab, or takes the door out of
it, for every instance.

When the prefab changes, an added object stays on its parent. If the prefab
no longer has that parent, the object moves to the nearest one above that
is still there and keeps its place in the scene; the Console says so. A
removed object the prefab no longer has is forgotten.

- A prefab's own object cannot move to another parent on an instance. Move
  it in the prefab, or unpack the instance.
- A Timeline loses its tracks for a deleted object, and Scripts on the
  instance lose their references to it. If another component needs it, such
  as a Joint or a model's Skin, the deletion is refused and the message
  names the component. Revert restores the tracks and references.
- An added object cannot be applied while it points at an object outside
  the prefab, has a camera that draws to a texture, or has a script without
  a file. Hover **Apply** for the reason.

A scene or prefab with such changes does not open in a version of Rot from
before they existed. Without them the file is the same as before.

### Change an instance's prefab

Select an instance's root. The **Prefab** row in the Inspector names its
prefab: pick another one there, or drop a prefab on it from **Assets**. A
crate becomes a barrel in the same place. With several instances selected,
the row changes them all in one Undo step.

- The root keeps its ID, name, parent, place in the Hierarchy and
  Transform, and any tags or layer you changed on it.
- An object inside carries over when the new prefab has the same object,
  as a variant of the same base does, or one at the same path of names,
  such as `Lantern/Flame`. When two objects have that path, neither is
  matched: Rot does not guess.
- A matched object keeps your changes, the components you added, and
  everything that points at it: Joints, Script properties, Timelines,
  cameras and the rest.
- Objects you added stay. An object you removed stays removed when the new
  prefab has a match for it.

If something cannot carry over, **Change Prefab** lists it and asks first:
changes to objects or components the new prefab does not have, and fields
elsewhere in the scene that point at an object that goes. It also names an
added object that moves because its parent goes. Those fields
become empty. A field that must point at something, such as a follow
camera's target, points at the instance's root instead. The Console shows
the same list afterwards. A renderer that gets another mesh loses its
baked light until you bake again.

An object that comes with a larger prefab has no row of its own: open that
prefab and change it there, and its placed copies follow when you save. A
prefab that contains the open one is refused, and the root of an open
Prefab Variant keeps its base. Stop Play and finish other edits first.

### Edit a prefab in isolation

Double-click a prefab in **Assets**, focus its tile and press Enter, or
choose **Open Prefab** in its context menu or Inspector. The **Prefab**
section of a linked instance also has **Open Prefab**. Use **Place in Scene**
or drag the asset into the scene when you want another instance.

**Prefab Mode** shows only the reusable assembly in the Hierarchy, Inspector
and Scene view. Add children or edit their components with the usual controls.
The prefab keeps the same root at its local origin; the root's Scale can
change. Undo and Redo work on the open draft. Choose **Back to Scene** and
then **Save Prefab**, **Discard** or **Cancel** if the draft has changes.
Ctrl+S saves the asset and keeps the draft open.

Saving updates open instances while keeping their local overrides. Return to
the scene and choose **Undo Save Prefab** to restore the asset and instances
together. Your scene's previous edits and Undo history are still available.
If the asset changed on disk or a removed part still has instance overrides,
Save keeps the draft open and reports the conflict. Build resolves the
latest prefab assets for every included saved scene without changing the
scene files.

Other scenes take the saved prefab when you open them, or at once when they
are open beside this one. That is no Undo step, but the scene's file still
holds the old copies. So the scene gets the `*` of unsaved changes, and the
Console names it and suggests Save. **Save** or **Save All Scenes** writes
the new copies. Save before you run Play Checks: they compare the scene with
its file, and ask for it. If another program changes the file of a scene
open beside this one, the scene is read again and takes the prefab again, as
long as you have not edited it yourself.

### Put a prefab inside a prefab

In Prefab Mode, drag another prefab from **Assets** into the Hierarchy or
Scene view, or choose **Place in Scene**. It goes under the prefab's root
and stays linked, like a door inside a house. When you save the door,
every house in every scene, in builds and in Lua `host.spawn` shows the
new door in the same Undo step. Position, rotation, scale, tint and
material changes you make to the door inside the house are kept.

Inside the open house, the door's **Prefab** section offers **Revert** and
**Unpack Prefab Instance…**, and its **Prefab** row changes it to another
prefab. **Apply** is not available there: open the door prefab to change
the door, or apply from an instance in a scene. A prefab cannot contain
itself, directly or through another prefab, and prefabs nest at most
eight deep. Saving a prefab that would push a prefab containing it past
that is refused, naming the outer prefab, and nothing is written. If an
inner prefab file is deleted, the outer prefab keeps the door's saved
objects and the Console says which prefab is missing.

**Save as Prefab** on a selection that contains whole prefab instances
keeps their links inside the new prefab. A selection whose root belongs
to an instance is refused: unpack it first, or make a Prefab Variant of
its prefab. See `examples/content/nested-prefabs`.

### Make a Prefab Variant

A Prefab Variant takes everything from another prefab, its base, and
keeps only the values you change: a red lantern made from Lantern.

1. Right-click the base in **Assets** and choose **Create Prefab
   Variant…**. Name it and choose **Create**. The new `.prefab` file goes
   beside the base. Creating it is not an Undo step.
2. Open the variant. Its root's **Prefab** section reads **Variant of**
   and the base's name, and the root shows **Variant** in the Hierarchy.
3. Change any value in the Inspector: a Light's range, a Collider's size,
   a tint or a Script value. Add components with **Add Component** and
   remove the base's own with the component's menu. Each change shows in
   the **Overrides** list, where **Revert** sets it back to the base.
   [Add and remove objects](#add-and-remove-objects-on-one-instance) as on
   a placed prefab. The base's own objects cannot move to another parent.
4. Choose **Save Prefab**. Place the variant like any prefab.

When you save the base, the variant and every placed copy of it take the
change and keep their own values, in one Undo step. A field the variant
did not change follows the base. An object the base gains is added after
the variant's other objects under its parent, and a component it gains
goes before the variant's added ones. If the base deletes a component the
variant removed, the variant forgets it. If the base no longer has a field
the variant changed, the change is dropped and the Console names it.
Removing a base object whose values a variant changes is refused, naming
the variant. If the base changes outside the editor so that the variant
no longer fits it, the variant keeps its saved objects and the Console
says which variant and base; a build says the same. A deleted base works
the same way. A variant can be the base of another variant. A base cannot
be made a variant of its own variant: the prefab cannot contain itself.

A placed variant has the usual Overrides, **Revert** and **Unpack Prefab
Instance…**. **Apply** asks whether the variant or its base takes the
value. In an approved AI connection, `scene_prefab` with
`action: variant`, a base `asset_id` and an optional `name` creates the
file and returns its `asset_id` and `source`.

In an approved AI connection, `scene_prefab` with `action: open` accepts a
prefab `asset_id` or a linked `object_id`. Inspect the active `document`
with `scene_inspect` and use its current session token and revision for
ordinary object and component edits. Use `save_stage` to save and keep the
draft open. Supply the active session token and revision. The editor tracks
the prefab source hash. Use `close` to return to the scene. Closing a dirty
draft requires `disposition: save` or `disposition: discard`.

### See instances, their overrides and every use

In the **Hierarchy**, an instance's name is in italics and its root shows
**Prefab** at the right of the row, or **Nested Prefab** for a prefab
inside the prefab open in Prefab Mode. Its other objects are in italics
too. A row whose values differ from the prefab adds **Changed**. If the
prefab file is missing from Assets the root shows **Missing Prefab** and
the objects stay as they are. An object added to an instance shows
**Added**, and a root whose prefab objects were removed adds **Changed**.
Hover a row for the prefab's name and how
many values differ. The marks also appear in Hierarchy search results.

Select any object of an instance. Under its **Prefab** section, the
**Overrides** list names every value the instance keeps apart from its
prefab, by object and field, such as `Flame · Scale` or `Post · Tint`. A
changed component field shows the prefab's value and the instance's, as
`Fire · Point Light Range 3 → 8`. A component you add reads
`Fire · Particle System · Added`, one you take away
`Fire · Mesh Renderer · Removed`. A child object reads
`Lantern · Added` or `Door · Removed`.

- **Revert** sets one value back to the prefab's. **Apply** writes it to
  the prefab file, so every instance of the prefab, in every scene, takes
  it. Each is one Undo step.
- **Apply** is a menu when more than one prefab could take the value. See
  [below](#choose-which-prefab-takes-a-change).
- **Revert All** and **Apply All** do every row in one Undo step.
  **Apply All** first lists the saved scenes and prefabs that use the
  prefab and their instances, and asks before it writes the file.
  **Apply All** writes to the instance's own prefab and leaves the rows
  that need a choice.
- Hover a disabled **Apply** for why. It is not available in Prefab Mode
  or for a value that points at another object.

#### Choose which prefab takes a change

A flame can come from a Lantern, inside a Market Stall, whose variant is
the Blue Stall you placed. Its **Apply** menu names all three, the inner
one first, and says under each how many other prefabs and copies in the
open scene use it.

A value belongs to the outermost of these prefabs that changes it, or to
the innermost one when none does. Applying to a prefab clears the same
value in the ones around it, because theirs would hide it; the menu says
when it does. Your instance looks the same afterwards and no longer has
the override.

An added or removed object works the same way: the menu names each prefab
its parent comes through.

A prefab that cannot hold the value is not in the menu. A Lantern has no
say over where a stall puts it, or over a component the stall added.
Everything that uses the chosen prefab follows, and one Undo step puts the
scene and every file back. If any of the prefab files changed on disk, or one
cannot be written, nothing changes. Saved scenes that are not open show the
new value when you open them.

To find the instances of a prefab, select it in **Assets** and choose
[**Find Uses**](assets.md#find-where-an-asset-is-used). Under each saved scene and prefab
the list names the instance roots and where they sit in the Hierarchy,
such as `Lantern · Market Stall · inside Market Stall` for a lantern that
comes with a stall. Click one to open that scene and select it; unsaved
changes are asked about first. An instance in a prefab opens that prefab
in Prefab Mode. Under **Open scene**, **Select All Instances** selects
the instances in the scene you have open. If the search is incomplete,
**Select Listed Instances** selects only the matches Rot could check.

In an approved AI connection, `scene_inspect` gives an instance object's
`prefab_root_id` and, when its values differ, `prefab_overrides`.
`scene_components_inspect` lists the instance's overrides, and
`asset_find_uses` lists a prefab's instances in each file. On a placed
prefab or in an open variant, `scene_components_edit` `replace`, `add` and
`remove` record changed fields and added or removed components the same
way; `scene_prefab` `revert` and plain `apply` take the other kinds only.
`scene_prefab` `change` takes the instance roots as `object_ids` and the
new prefab's `asset_id`. Its reply lists what was `dropped`; with
`preview: true` it changes nothing. An override in `prefab_overrides` with
a choice of prefabs lists them under `apply_to`: pass one's `prefab_id`
with `apply`, which then takes every kind. The instance's own prefab ID
works there too. Creating, pasting, moving and deleting objects under an
instance records them as added and removed. `scene_inspect` gives an added
object's `prefab_added_to`. In `prefab_overrides` it is an `added_object`
with its own `object_id`; a `removed_object` has the root's `object_id` and
a `removed_id`. `scene_prefab` takes both with `revert`, and with `apply`
and a `prefab_id`.

## Open several scenes together

Choose **File → Open Scene Beside…**, pick a scene of the project and choose
**Open Beside**. The scene you were editing stays the active one, at the top
of the Hierarchy. The other scene is listed below it under its file name and
drawn in the Scene view where its file places it. Use the arrow to fold it
away and the **×** to close it. Up to eight scenes can be open together, and
each only once.

Only the active scene's lights, sky, fog, post-processing and other scene
settings are used; the line above the other scenes names it. The other
scenes are drawn without their own lights, reflection and light probes,
baked light, cameras and particles.

### Edit each open scene in turn

One scene is active: the Inspector, new objects, Play and AI apps all work
with it. Click an object of another scene, in the Hierarchy or the Scene
view, to make its scene active and select the object. Click a scene's name to
make it active with the selection it had. The Scene camera stays where it is.
A box selection takes objects of the active scene only.

Each scene keeps its own selection, folds, search, Undo History and unsaved
mark (**\***). Finish or cancel a drag, a rename, a dialog or Play before you
change scenes. A value being typed is applied to its own scene first.

**Save** writes the active scene. **File → Save All Scenes** writes every
unsaved one to its own file. When one cannot be written, the others still
are, and the message names the scene that stays unsaved. Closing a scene, the
project or the editor, opening another scene and building ask once and name
every unsaved scene. After a crash, Recovery lists each unsaved scene by
itself. **Save Scene As** replaces only the active scene.

### Move objects to another open scene

Drag an object of the active scene onto another scene's name in the
Hierarchy, or choose **Move to Scene** in its menu. The selected objects move
with everything under them, stay in the same place in the world and are at
the top of the other scene. Prefab instances stay linked and keep their
changes. An object keeps its ID unless the other scene has that ID already.

One scene cannot refer to objects of another. If something that moves names
something that stays, or the other way round, the editor lists each such
reference first. **Move and Empty** moves the objects and empties what is
listed; **Cancel** changes nothing. A child of a prefab instance moves only
with the whole instance.

The move is one step in the Undo History of both scenes. Undo in either
scene puts both back. If one of the two was changed after the move, Undo
changes nothing and asks you to undo those later changes first. If you close
the other scene without saving it, Undo brings the objects back here. If it
was saved, move the objects back by hand. Save both scenes after a move: the
Console names a scene that still has moved objects to save. **Undo** by an AI
app does not take back a move.

An AI app always works with the active scene. When you change scenes, it has
to read the open scene again before its next edit, as with Prefab Mode.

### Play with several scenes open

**Play** runs the active scene and adds every other open scene when it
starts, unsaved changes included. Each is added as `host.load_additive`
would add it: its objects come under one new object named after the file, at
their own places, and the active scene keeps its own sky, camera, gravity and
input. The scenes' own lights and cameras are part of the game, so Play can
be brighter than the Scene view. A Script that loads one of these scenes
itself adds a second copy: close the scene beside, or leave the loading to
the editor while you test.

A scene that has an Application script or Net Sync cannot be added this way.
It is marked with **!** in the Hierarchy, and Play does not start until you
close it or make it the active scene.

Only the editor's own Play adds the open scenes. **File → Build…**, Play
Checks (also while one is recorded) and the extra players of **Players** use
the active scene's saved file and the scenes its Scripts load. In a game, a
Script has to load the others.

### Which scenes come back

The editor remembers which scenes were open together. They come back when
you next open one of them, until you open a scene that was not among them.
The list is kept with the window's settings, never in a scene file.

When another program changes the file of a scene listed below the active
one, the editor reads it again within a second or two, and its Undo History
starts again. A scene with unsaved changes is never replaced: it is marked
with **!**, and Save refuses to write over the newer file. A scene whose file
is gone or cannot be read keeps showing its last version and is marked the
same way.

## Load another scene beside this one

A level can be split into scenes: a hub that loads a room when the player
nears its door, or one level built from several scene files. Give a Script
a scene property (`room = "scene"` in its `properties`), and choose the
room's `.scene.json` file in the Inspector. In Lua,
`host.load_additive(props.room, pose)` adds the room's objects under one new
object named after the file; `host.destroy` on that object removes them
again. The same room can be loaded twice.

The running scene keeps its own sky, lighting, camera and gravity. The
room's cameras, lights, sounds, colliders and scripts work as in a prefab
spawned with `host.spawn`. A room is read from its saved file when Play
starts or the game is built, and its meshes, textures and scripts are packed
with the scene that refers to it: this is not streaming (see
[Large worlds](#large-worlds-in-parts)). A room cannot hold
an Application script or Net Sync; Play names the object that has one. A
room that refers back to a scene that loads it is refused.

A room's UI Canvas is drawn over the game and its Buttons take clicks while
the room is loaded; it is sorted with the running scene's canvases by Sort
Order. A room's Timeline plays on that copy's own objects, so two copies of
one room play apart, and a prefab with a Timeline does the same when it is
spawned. Removing the room removes its canvas and its Timeline.

When a room's Timeline cuts to one of the room's own cameras, that camera
takes the view from the running scene's gameplay camera, as any camera cut
does, and keeps it after the Timeline ends. The view returns to the
gameplay camera when the room is removed. Loading a room with a camera does
not by itself take the view from the gameplay camera.

`examples/content/additive-scenes` shows a hub with two rooms; the garden
has a label and a Timeline that flies a butterfly across it.

## Large worlds in parts

Split a large level into scenes and let each come when the player is near.

1. Save each piece of the level as its own scene.
2. In the scene that holds the world, add an empty object for each piece and
   choose **Add Component → World Part**.
3. Choose the piece in **Scene File**. Set **Center** and **Size** so that the
   box holds it. The piece stands where the object stands, so with all the
   objects at 0, 0, 0 every piece keeps its own coordinates.
4. **Load Distance** is how near to the box the scene comes, **Unload
   Distance** how far it leaves. Keep some room between them, so that walking
   along the edge does not bring and remove it again and again. Allow for how
   fast the player moves: a scene is there one second after it is near.
5. Leave **Measure From** empty to measure from the active camera, or choose
   an object, such as the player.

The Scene view draws every part's box with the name of its scene. Select the
object to see the two distances as rings. **Open Beside** in the Inspector
shows the part's scene below the active one, to look at or edit; Play uses it
as it is shown, and it still comes and goes with the distance. It is drawn at
its own coordinates, so a part whose object was moved or turned is shown
elsewhere than in Play.

A built game reads the meshes, textures, sounds and animation clips that only
a part uses when the part comes near, and frees them when it leaves. An
object that stays when its part leaves keeps its own. What the world, a prefab
or a scene in a Script property uses too is in memory from the start. The
part's objects are always in memory, and Play in the editor holds everything.

Play starts with everything near the camera. To start in another part, select
its object, use **Frame Selected** to move the view to its box, and choose
**Edit → Play From Scene View**.

The objects of all parts that are in the game, with their components, count
toward the 100,000 that scripts may spawn. A part that would go over the limit
is left out and named in the Console.

In a network game, every game brings parts by its own camera. The host does
not bring the part that another player walks into. Keep the ground that
synced objects stand on in the scene itself. Split screen counts one camera
too. See [Networking](networking.md#large-levels).

A part that left starts again as its file when it comes back. To keep what
the player did there, save those objects with `host.save.objects`: they come
back as they were saved. See
[World Parts](../LUA-API.md#world-parts) for that, for objects that stay when
their part leaves, and for what scripts can rely on.

Sprites, sprite sheets and Tilemaps have their own page: [Make a 2D game](2d.md).

Particle effects have their own page: [Add particle effects](particles.md).

Next, [work with assets](assets.md).
