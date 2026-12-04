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
the bindings, open **Help → Keyboard Shortcuts**.

To reuse a self-contained hierarchy, copy it, open another scene in the same
project, and choose **Edit → Paste** or press your Paste shortcut. Built-in
meshes, plain UI and references to objects copied together can travel with
the hierarchy. Scripts, animators, asset or material dependencies, named
render textures and references to objects outside the copy block the whole
paste. The error identifies the first object and dependency to address.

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

## Navigate the Scene view

Choose an axis on the orientation gizmo or in **View Presets** to start in
**Orthographic**. In this projection, right-drag and Alt+left-drag orbit
the view. Panning, zooming and **Frame Selected** also keep the current
projection.

Use the projection menu or click the center of the orientation gizmo to
switch projections deliberately. **View Presets → Free Perspective** and
**Reset Camera** return to perspective. Use **2D** to keep the view on the
XY plane.

## Browse Undo History

Open **Window → Undo History** or search for **Undo History** in the command
palette. The panel labels editor and AI edits and marks the current state
and actions available to redo. A grouped edit appears as one action.

Click a state to go to it. With the panel focused, use **Up** or **Down** to
choose a row, then press **Enter** to go there. Choose **Initial State** to
return to the state before the first edit. A new edit after Undo replaces
the redo actions. History belongs to the open editing session and starts
fresh when you open another scene.

## Select cameras, lights and sound sources

Click an icon to select its owning object. Hover over it to see the object
name and component type. **View Presets → Scene Icons** controls whether
the icons appear. The setting applies to the Scene view across projects.

## Compare Scene, Game and a camera

Choose **Window → Scene and Game Side by Side** to edit the scene while
watching the game camera. Drag either tab to rearrange the views. To reopen a
closed tab, use **Window → Scene** or **Window → Game**.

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

### Edit a prefab in isolation

Double-click a prefab in **Assets**, focus its tile and press Enter, or
choose **Open Prefab** in its context menu or Inspector. The **Prefab**
section of a linked instance also has **Open Prefab**. Use **Place in Scene**
or drag the asset into the scene when you want another instance.

**Prefab Mode** shows only the reusable assembly in the Hierarchy, Inspector
and Scene view. Add children or edit their components with the usual controls.
The prefab keeps the same root at its local origin. Undo and Redo work on
the open draft. Choose **Back to Scene** and then **Save Prefab**, **Discard**
or **Cancel** if the draft has changes. Ctrl+S saves the asset and keeps the
draft open.

Saving updates open instances while keeping their local overrides. Return to
the scene and choose **Undo Save Prefab** to restore the asset and instances
together. Your scene's previous edits and Undo history are still available.
If the asset changed on disk or a removed part still has instance overrides,
Save keeps the draft open and reports the conflict. Build resolves the
latest prefab assets for every included saved scene without changing the
scene files. Other scenes show the saved prefab when you open them; the
update does not mark them modified or add an Undo step.

### Put a prefab inside a prefab

In Prefab Mode, drag another prefab from **Assets** into the Hierarchy or
Scene view, or choose **Place in Scene**. It goes under the prefab's root
and stays linked, like a door inside a house. When you save the door,
every house in every scene, in builds and in Lua `host.spawn` shows the
new door in the same Undo step. Position, rotation, scale, tint and
material changes you make to the door inside the house are kept.

Inside the open house, the door's **Prefab** section offers **Revert** and
**Unpack Prefab Instance…**. **Apply** is not available there: open the
door prefab to change the door. A prefab cannot contain itself, directly
or through another prefab, and prefabs nest at most eight deep. Saving
a prefab that would push a prefab containing it past that is refused,
naming the outer prefab, and nothing is written. If an
inner prefab file is deleted, the outer prefab keeps the door's saved
objects and the Console says which prefab is missing.

**Save as Prefab** on a selection that contains whole prefab instances
keeps their links inside the new prefab. A selection whose root belongs
to an instance is refused: unpack it first (Prefab Variants are not
available). See `examples/content/nested-prefabs`.

In an approved AI connection, `scene_prefab` with `action: open` accepts a
prefab `asset_id` or a linked `object_id`. Inspect the active `document`
with `scene_inspect` and use its current session token and revision for
ordinary object and component edits. Use `save_stage` to save and keep the
draft open. Supply the active session token and revision. The editor tracks
the prefab source hash. Use `close` to return to the scene. Closing a dirty
draft requires `disposition: save` or `disposition: discard`.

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
with the scene that refers to it: this is not streaming. A room cannot hold
an Application script, Net Sync, a UI Canvas or a Timeline; Play names the
object that has one. A room that refers back to a scene that loads it is
refused. `examples/content/additive-scenes` shows a hub with two rooms.

## Lay out a 2D scene with sprites

1. Choose **Object → 2D → Sprite**. It makes an object with a **Sprite
   Renderer**: a flat picture in the object's XY plane that is not lit and
   is see-through wherever its texture is.
2. In the **Inspector**, pick a **Texture** (any image imported as Base
   Color) and set **Width** and **Height** in scene units. **Color**
   tints it, and its alpha fades the whole sprite. **Flip X** and **Flip
   Y** mirror it.
3. Layer sprites with **Sorting Order**, as Unity's Order in Layer: a
   higher order draws over a lower one wherever they are. Sprites with
   the same order fall back to their Z position, nearer over farther,
   and then to their order in the Hierarchy. Particles count as order 0.
4. For a flat view, choose **Object → 2D → 2D Camera**: an orthographic
   camera 10 units in front of the center of the view, showing 10 units
   of height.
   On any camera, its vertical size is the height of the scene it shows.
5. Switch the Scene view to **2D** with the **2D** button on its view
   bar. It looks along Z at the XY plane. Orbit and look do nothing; pan
   with the middle button and zoom with the wheel as usual. Turn **2D**
   off to return to the free perspective view. The choice is kept
   between sessions.

### Sprites that fall and collide

Choose **Object → 2D → Physics Sprite**. It adds a Sprite Renderer, a
Box Collider the size of the sprite with a depth of 1, and a Dynamic Rigid
Body that is frozen on Position Z and on every rotation, so it stays in
the XY plane whatever a script does. To give another sprite a collider,
add a **Box Collider** and press **Fit to Mesh**: with no Mesh Renderer
on the object it fits the sprite's width and height, scaled with the
object, at a depth of 1. See [Freeze axes](physics.md#freeze-axes) to
constrain any other body.

### Sprite sheets and animation

A sheet is one texture holding a grid of equal cells. Set **Columns** and
**Rows** to its grid, and **Frame** to the cell to show. Cells count from
0, left to right, then top to bottom.

To play the cells without a script, tick **Animation**. It plays from
**First Frame** to **Last Frame** at **Frames per Second** when Play
starts (**Play on Start**), and starts over at the end when **Loop** is
on; otherwise it stops on Last Frame. Animation runs in Play and in the
built game; in edit mode the sprite shows Frame.

A script can drive the same sprite through
`host.self:component("SpriteRenderer")`: read `frame` and `is_playing`,
and call `set_frame`, `play`, `stop` and `set_flip`. See the
[Lua reference](../LUA-API.md#sprite-renderer).

The [sprites samples](../../examples/content/sprites/) show both:
`overlap.scene.json` has two overlapping sprites under an orthographic
camera, and `sheet.scene.json` has an animated sheet and a farther sprite
drawn on top by its Sorting Order. The
[2D platformer](../../examples/content/platformer-2d/) puts it together:
a Physics Sprite runner that moves, flips and jumps from a script, a
painted Tilemap level with three platforms, and three coins, seen through
a 2D Camera.

### Paint a level with a Tilemap

1. Choose **Object → 2D → Tilemap**. It makes an empty 16 by 8 map of
   1-unit cells, its bottom-left corner at the object's position.
2. In the **Inspector**, pick the tile sheet as **Texture** (a Base Color
   texture) and set **Columns** and **Rows** to its grid. **Cell Size**
   is the size of one cell in the scene; **Width** and **Height** count
   cells, up to 256 each. Painted cells keep their place when the map
   grows or shrinks.
3. Under **Tile Palette**, click a tile. That arms **Paint Tiles**: drag
   in the Scene view to paint it, with an outline on the cell under the
   pointer. **Erase Tiles** clears cells the same way. Both are also in
   the Scene view's **Tools** menu and in the command palette, where you
   can give them shortcuts. One drag is one Undo step, written when you
   release the button; Escape drops the drag, and Escape again puts the
   brush away. The brushes work in edit mode only.
4. Tick **Collision** to make painted cells solid. Neighbouring cells merge
   into a few boxes one unit deep, so a body lands on painted cells and
   falls through gaps. **Sorting Order** orders the map among sprites,
   and **Color** tints it.

A script reads the map with
`host.self:component("Tilemap"):get_cell(x, y)`, which returns 0 for an
empty cell. See the [Lua reference](../LUA-API.md#tilemap). An AI app
paints through `scene_components_edit` with one `paint_tiles` edit: up to
4096 `cells` as `[x, y, tile]`, and a `fill` rectangle as
`[x0, y0, x1, y1, tile]`. Tile 0 erases. `scene_components_inspect` with
the Tilemap's component ID returns its rows, bottom row first, paged with
`placements_offset`.

## Add a particle effect

1. Select an object and choose **Add Component → Particle System** in the
   **Inspector**. In **Main**, set the lifetime, speed, size, simulation
   space and maximum particle count. Local particles follow the object.
   World particles stay where they were emitted as the object moves.
   **Drag** makes particles lose speed as they go, so smoke hangs and
   sparks stall; with **Gravity Modifier** they settle to a steady fall.
   **Force** is a steady push in any direction, for wind or lift: it
   follows the object's axes in Local space and the world's in World.
2. In **Emission**, set a rate or add timed bursts. Choose a cone, sphere
   or box in **Shape**. Use **Color over Lifetime** and **Size over Lifetime**
   to fade particles or change their size.
3. In **Renderer**, choose Alpha or Additive blending and an optional
   Base Color texture. With the default texture setting, particles render
   as soft billboards.
4. To make particles land on the level, open **Collision** and turn on
   **Collide With World**. In Play they hit solid colliders: **Bounce** is
   the share of speed kept after a hit, and **Lifetime Loss** the share of
   a particle's life each hit costs, so 1 ends it on contact. **Radius
   Scale** is the share of a particle's drawn size that collides: at 1 its
   edge rests on the surface, at 0 its centre does. Triggers do
   not stop particles, and the Scene preview does not collide. The
   [fountain sample](../../examples/content/particle-collision/fountain.scene.json)
   bounces sparks on a floor.
5. Select the object to preview its particle systems in **Scene**.
   **Pause** holds the current frame and **Restart** starts the effect
   from time zero. Use **Play** to see the effect with the rest of the
   game. Temporary changes made in **Play Values** can be applied to the
   scene from the Inspector.

A Script can play, stop or manually emit from a
[Particle System](../LUA-API.md#particle-system).

Next, [work with assets](assets.md).
