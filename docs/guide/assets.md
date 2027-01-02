# Work with assets

Use the project’s `Assets/` folder for your original mesh, texture,
material and script files. Keep any `.rotmeta` file alongside its asset
when moving or backing up the project.

On Linux and Windows, the editor picks up external changes under
`Assets/`, including new subfolders. When moving an asset in your file
manager, move its `.rotmeta` file to match so scene references keep
working. If an edit fails to import, check the asset's error details.
The last successful import stays available while you fix the source.

## Create a script

On Linux or Windows, open a folder in **Assets** and choose **Assets →
Create**. You can also right-click the destination folder. Choose a file
to start with.

- [Lua Script](scripting.md) gives you a file to edit in your code editor.
- [Walk Controller](walk-controller.md) moves a character using input actions.
- [Visual Script](visual-scripts.md) turns the object you attach it to when
  you press Play.

Type a name. Check the path shown below it. Press Enter to create the file
or Escape to cancel. Rot adds the extension and selects the new file after
import. If the name is taken, choose another one.

Select an object in the Hierarchy, choose **Add Component**, type
**Script** in the search field and pick the new file. Save the scene to
keep the attachment. Undo can remove the attachment. The file stays in
**Assets**.

## Bring in a model or texture

1. On Linux or Windows, open the destination folder in **Assets**.
   Choose **Assets → Import…** and select your files, or drop them onto the
   editor window. Rot copies the files into the open Assets folder and
   adds a number if a name is taken. Files already in this project's
   `Assets/` folder keep their location. The status bar shows progress and
   lets you cancel the remaining copies.
2. Locate the imported file in the **Assets** panel. Select it to see
   its import status and settings in the **Inspector**.
3. For a model, click **Place in Scene** in the Inspector. The model's
   objects appear in the **Hierarchy**.
4. For a color texture, check **Import Settings**. PNG, JPEG and TGA color
   textures use sRGB. HDR textures show **Base Color (Linear HDR)** and
   keep highlights above display white for **Lit** shading with **Surface HDR**.
   To use TGA transparency in a material, export straight alpha and set the
   material's alpha mode to **Mask** or **Blend**. Gray images import as gray
   color. On Linux, **Asset Actions → Import as Roughness** reads an
   image as a roughness map instead.
5. If import fails, select the file and read **Error Details**. Repair or
   replace the source at the same path. Choose **Assets → Refresh** to
   pick up the change. On Linux, **Asset Actions → Reimport** also
   retries a single file.

Try a self-contained GLB for a model, or PNG, JPEG, TGA or Radiance HDR
for a texture. For glTF and FBX files with external buffers or textures,
copy the model and its dependencies into `Assets/` together with your file
manager. Keep their paths relative to the model. The picker and drop
copy the files you select.

To hand off placement to a connected app, import the external files in
the editor first. The app can find ready project assets with
`asset_inspect` and place the model with `scene_model_place`. Save the
scene after placement to keep the new objects when you reopen it.

Tab to an asset tile to see its full filename, type and project path. For
an imported model mesh, **Mesh Renderer → Geometry** shows the model file
and node name. Hover over a shortened name to read it in full. **Reveal in
Assets** selects the model file.

The Assets grid shows a preview of each visible mesh, model, texture and
material. A material's swatch updates when Rot accepts a new version of a
referenced texture. Adjust **Thumbnail Size** to make the previews larger
or fit more assets in the panel. Each tile shows its asset icon while its
preview is loading or when a preview is unavailable.

## Bring in an FBX model

Copy a binary `.fbx` file into `Assets/` and place it like a GLB. Rot
reads FBX with its own importer and turns the file the right way up and
into metres, whichever axes and units it was exported with. As in Unity,
a Z-up file's turn sits on its top-level objects as a rotation, so every
object and bone keeps the axes it had in the source tool.

- **Verified sources.** Files exported by Blender's FBX exporter are
  checked against Blender's GLB export of the same scene. Files from Maya,
  3ds Max, Mixamo and other tools are not yet verified. If one imports
  wrongly, export it as GLB instead and report the file.
- **What imports.** The object hierarchy, polygon meshes with normals,
  the first UV set, vertex colors and per-face materials, and Lambert and
  Phong materials: diffuse color, opacity, emission, and a diffuse and a
  normal map that are embedded or stored beside the model as PNG or JPEG.
  Rot sets roughness from Phong shininess as `1 - sqrt(shininess / 100)`,
  which round-trips Blender exports.
- **Skinned meshes.** A rigged mesh imports with its skeleton, bind pose
  and vertex weights, and gets a **Skin** component when placed, so it
  bends with its bones in Play and in a built game. Rot keeps the four
  largest bone influences on each vertex and warns once per mesh when it
  drops any. Up to 256 bones per mesh.
- **Animation.** Each animation take (FBX animation stack) imports as a
  clip with the take's name and length, and the placed model gets an
  **Animator**, as with a GLB ([Animate a model](animation.md)). Clips
  move objects and bones by translation, rotation and scale. Curved keys
  are resampled at the file's frame rate, and rotation keys are added
  where a turn between two keys would otherwise cut across the source's
  Euler curves; each is named once per clip in **Import Warnings**.
  The shape between curved keys is checked only against files Rot's own
  tests write, since Blender exports linear keys: compare such a clip
  with its source.
  Only a take's first animation layer imports; further layers and curves
  on anything else, such as material colors or visibility, are skipped
  with a warning. A clip fails with its name when a curve is damaged or
  the clip goes beyond what a Rot clip holds: 600 seconds, 1,024 keys on
  one object property, 768 animated properties or 65,536 keys in all.
- **What does not import yet.** Blend shapes, lights and cameras. Each
  one is named in **Import Warnings**; light and camera
  objects stay as empty objects. Dual-quaternion skinning imports as
  ordinary linear skinning, and a skinned mesh with a geometric offset
  imports unskinned, each with a warning. Text (ASCII) FBX and files
  older than FBX 7.0 are refused with a message. Re-export them as binary
  FBX 7.4 or later.
- **What fails by name.** A mirrored (negative-scale) object, or a
  transform Rot cannot hold, fails with the object's name. Apply scale in
  the source tool and export again. A skin fails with the mesh's name when
  a bone is missing, a weight or bind matrix is broken, a vertex has no
  weights, or the mesh has more than one skin.

## Label assets and find them

On Linux or Windows, select an asset in **Assets**. Under **Labels** in the
Inspector, type a label such as `enemy` and press Enter, or click one of the
suggestions, which are the labels the project already uses. The **×** beside
a label removes it. Each change is one step in **Edit → Undo** and does not
import the asset again.

An asset can have 8 labels of up to 32 bytes: 32 plain letters, fewer in
scripts whose letters take more than one byte. Labels ignore case, so
`Enemy` and `enemy` are the same label, and keep the spelling you typed
first. Spaces are fine inside a label; quotes are not.

Once the project has labels, a **Label** filter appears beside **Type**. It
shows every asset with the chosen label, from all folders. The search field
does the same with `label:enemy`. Put a label with a space in quotes:
`label:"red brick"`. Search text, several `label:` terms and both filters
work together. `label:` on its own finds everything that has a label.

Labels are kept in the asset's `.rotmeta` file, sorted, and follow the asset
when you move, rename, duplicate or package it. You can edit them there:

```json
{ "id": "asset-0f3a", "labels": ["enemy", "red brick"] }
```

Rot reads them in any order. A label that is empty, too long or listed twice
makes the file fail to import with a message that names the label; the last
good import stays available. A `.rotmeta` file is at most 4,096 bytes, and a
label that would take it past that is refused.

**Older editors.** An editor from before labels refuses a `.rotmeta` file
that has them, and shows the asset as failing to import. Update every copy
of Rot that opens the project before you add labels. A file whose labels
are all removed reads in older editors again.

## Give an asset an address

An address is a name by which a script finds an asset while the game runs. On
Linux or Windows, select a prefab, mesh, texture, material, sound or Animation
Clip in **Assets**, type a name such as `enemies/ogre` in **Address** in the
Inspector and press Enter. Clear the field to remove it. Each change is one
step in **Edit → Undo**. A model file cannot have an address; make a prefab
from it.

An address is at most 128 bytes. Slashes divide it into parts, and each part
needs a name without spaces around it; spaces inside a part are fine. Quotes
and backslashes are refused. Addresses ignore case: `Enemies/Ogre` and
`enemies/ogre` are the same address.

One address belongs to one asset. The Inspector refuses an address that
another asset has and names that asset. When a file you edit or merge gives
two assets the same address, the Console names both and neither can be found
by it until you change one.

The address is kept in the asset's `.rotmeta` file and follows it when you
move or rename it. A duplicate starts without one. Play uses the addresses
the project has when it starts. An editor from before addresses refuses a
`.rotmeta` file that has one, as with [labels](#label-assets-and-find-them).

A build holds every asset with an address and what it uses, also when no
scene names it. The [pictures and sounds of other
languages](localization.md#change-pictures-and-sounds-with-the-language) come
with it. The build's report has a line for each one that came in only
for its address, with its size.

A script loads an asset by its address with
[`host.assets.load`](../LUA-API.md#assets-by-address), and lets it go when it
is done with it.

To see what a game has loaded by address, open **Memory** in the Profiler and
take a snapshot: each has a **By Address** row with the size of its files. A
file that two of them use counts in both rows. The editor has the whole
project in memory, so in Play the rows show what a build would hold. A build
leaves out of a row the files that the scene has itself.

The [model gallery sample](../../examples/content/model-gallery/README.md)
shows twenty models one after another with two in memory.

## Select several assets

In **Assets**, click one asset, then **Ctrl**-click others to add or remove
them, or **Shift**-click to take everything shown between the two. With
**Ctrl** and **Shift** together the range is added to what is selected.
After you click an asset, **Ctrl+A** or **Edit → Select All** selects every
asset shown: the open folder, or the search and filter results. A plain
click selects one asset again.

The Inspector then shows how many assets are selected and of what kinds. On
Linux and Windows it also shows their labels. A label only some of them have
shows as `enemy · 3 of 40`. The **+** beside it adds it to the rest and the
**×** removes it from all of them. Either is one step in **Edit → Undo**.

To drag, place, move, rename, duplicate or delete an asset, or to find its
uses, select just that one: with several selected, these do nothing and the
menu says so. The **Delete**, **Duplicate**, **Cut** and **Rename** commands
also leave the scene's objects alone then.

## Rename, duplicate or delete an asset

On Linux, click a file in **Assets**, or press **Tab** until its tile is
outlined. Then use the same keys as for objects:

| To | Press |
| --- | --- |
| Rename the file | **F2**, type the name, **Enter** |
| Duplicate it | **Ctrl+D** |
| Delete it | **Delete**, then choose **Move to Trash** |

The keys act on the asset while **Assets** is the pane you used last, even
with an object selected in the scene. The outlined tile counts before the
selected one. Click a row in the **Hierarchy** or click in the **Scene**, and
they act on objects again. In another pane, such as the Inspector, they do
nothing while an asset is selected.

**Edit → Duplicate**, **Rename** and **Delete** follow the same rule, and so
does the command palette. Right-click a file for the same commands with their
keys. To change the keys, open **Help → Keyboard Shortcuts…**.

Renaming keeps the asset's ID, so scenes still find it. **Delete** lists
where the file is used first, and moves it with its import settings to the
project's `.rot-trash`. **Escape** closes either dialog and changes nothing.
**Edit → Undo** does not reverse these file changes.

## Set a texture's size, filter and edges

Select a texture in **Assets**. The **Inspector** shows its
**Imported Size**, its **Build Format** and **Build Size**, and four
settings that every material, sprite, UI image and particle system using
it follows:

- **Max Size** limits the longest edge. Rot drops whole mip levels until
  the texture fits, so a 256 × 96 texture at 64 becomes 64 × 24 and keeps
  its shape. The built game and the editor both use the smaller texture.
- **Compression**: **Automatic** block-compresses the texture when you
  build the game; **None** keeps every pixel exact, for pixel art and
  smooth gradients that compression would band or blur.
- **Filter**: **Smooth** blends neighbouring pixels; **Pixel** keeps each
  pixel sharp, for pixel art.
- **Edges**: **Repeat** tiles the texture; **Clamp** stretches its edge
  pixels instead.

A change re-imports only that texture and is one step in **Edit → Undo**.
A material whose own filter is nearest or whose own edges clamp keeps its
choice. A sprite and a particle system always clamp; a tilemap is always
pixel-sharp and clamped.

**Build Format** is what a built game gives the GPU. With **Automatic** it
depends on the **Texture Role**:

| Texture Role | Build Format |
| --- | --- |
| Base Color | BC1, or BC3 (with alpha) if any pixel is transparent |
| Emissive | BC1 |
| Roughness, Metallic, Occlusion | BC4 |
| Normal | BC5 if every pixel is a unit-length normal, else uncompressed |
| Data, and HDR images | Uncompressed |

**Build Size** is the GPU memory of all its mip levels, with the
uncompressed size beside it. A GPU without block compression support, or a
texture whose width or height is not a multiple of 4, gets the
uncompressed size instead.

Play in the editor always uses the uncompressed texture, so check how
compression looks in a built game. With **None**, the build copies the
source file as it is. If **Max Size** is also set, the built game still
ships the full-size file and drops the larger mip levels when it loads.

If Rot cannot confirm a texture or sound setting, choose **Assets → Refresh**
and check the file in the Inspector. A second edit may have arrived during
import. Your first change may already be on disk. If the setting is right,
keep it. Otherwise, fix any import error and apply the setting again. An
unconfirmed change adds no Undo step.

## Change several textures or sounds at once

On Linux or Windows, [select several](#select-several-assets) textures, or
several sounds. The Inspector shows the import settings they share, and
**Mixed** where they differ. Choose a value, such as **Max Size** 512, to
set it on all of them. Their other settings stay as they are. Models and
selections of mixed kinds have labels only.

- Every file is written, or none is. If one was changed on disk since the
  editor read it, cannot be written or no longer imports with the new
  value, the files already written are put back and a message names it.
- The status bar shows how many are done, and you can go on working.
  **Cancel Change** stops between files and puts every file back as it was.
- The change is one step in **Edit → Undo**. Undo gives each asset its own
  old values back. It is refused as a whole if one of the files has changed
  since.
- If the editor or the computer stops in the middle, every `.rotmeta` file
  is whole, but some have the new value and some the old one, and there is
  no Undo step. Select the assets again: **Mixed** shows a setting that was
  left half done. Choosing the value again finishes it.

## Scale a model at import

A model made in centimetres comes in 100 times too large. Select the OBJ,
GLB, glTF or FBX file in **Assets** and set **Import Scale**, for example
0.01. Its meshes, node offsets, bones and animated movement scale
together, so a skinned, animated model moves the same way at the new size,
and its colliders and bounds follow. The change is one step in
**Edit → Undo**.

A placed model keeps the offsets it was placed with, so before a model's
scale changes Rot checks the open scene and every saved scene and prefab.
While it checks, the Inspector shows **Checking saved scenes and prefabs
for this model…**. If any of them place the model, the change is refused
with **Remove this model from** and the first file's name (**and 2 more**
when there are others); the Inspector lists every file below the message.
Delete those placements, save each file, change the scale, then place the
model again. If a scene or prefab cannot be read, the message is **Import
Scale not changed:** with the file and the reason; fix or remove that file
and try again. OBJ meshes have no offsets and update in place.

## Generate LODs for a model

Select a GLB, glTF or FBX model in **Assets** and set **LOD Count** below
**Import Scale** to 1, 2 or 3. Rot makes that many lower-detail meshes for
each mesh in the model. **LOD 1 Triangles** to **LOD 3 Triangles** set how
much of the original each level keeps: 50%, 25% and 12.5% to start with.
Each level keeps only vertices the model already has, so UVs, colours and
seams stay where they were, and open edges and the bounding box do not
move. A level that cannot get below 90% of the level before it is left
out, with a warning under the model. Skinned meshes get no levels.

The new meshes appear under the model as **LOD 1**, **LOD 2** and so on.
Placing the model fills each **Mesh Renderer**'s **Level of Detail** list
with them; for a renderer placed earlier, open **Level of Detail** and
choose **Use Model LODs**. Both start the levels at Screen Heights of
30%, 15% and 7%. These are starting values, not measured ones: adjust
them while looking at the Scene view.

A change re-imports only that model and is one step in **Edit → Undo**.
Rot makes the meshes once and keeps them in the project's cache, so
opening the project again does not make them again; a build includes
the levels its scenes use. Setting **LOD Count** to 0 removes the
meshes, and a renderer that still lists them uses the nearest level it
has. `examples/content/auto-lod` places one rock near the camera and one
far away.

## Check a model's blend shapes

A GLB or glTF model keeps its morph targets as blend shapes, up to 64 on a
mesh. The names come from the file; a target without one is called
**Shape 1**, **Shape 2** and so on. Each is stored for only the vertices it
moves, and generated LODs carry them too.

Select the model in **Assets** and open **Blend Shapes** in the Inspector.
The model is shown from the front, with a slider for each shape. This only
tries them out: nothing is saved. **Reset Preview** goes back to the
weights the model starts with. To set a face in the scene, see
[Move a face with blend shapes](animation.md#move-a-face-with-blend-shapes).

A target that is damaged, or that moves nothing, is left out and named in
the model's import warnings. Changes to tangents, UVs and vertex colours
are not read. FBX blend shapes do not import yet: export the model as GLB.

After a reimport, weights follow the shapes by name, whatever their order.
A weight whose shape is gone stays in the scene, moves nothing and is
listed in the Mesh Renderer as **Not on this mesh**, with **Remove
Weight**. A model imported before Rot read blend shapes gains them when it
is reimported.

## Move an asset to another folder

On Linux or Windows, right-click the file in **Assets** or open **Asset Actions**
in the Inspector. Choose **Move to Folder…** and pick an existing
folder. Check **Destination**, then choose **Move**. With the folder list
closed, press **Tab** to focus **Move** and **Enter** to confirm.
**Escape** closes the list first and then cancels the dialog.
Move the file back the same way to reverse the change.
**Edit → Undo** still applies to scene edits. Scenes stay at the project root.

Rot moves the source and its import settings together. References by ID keep
working, including material variants, prefab instances and different imports
of the same texture. For example, you can move a lantern prefab into
`Assets/Lights` and keep all the lanterns in the market.

Some links use a path instead. Save your work first. If Rot names a file,
update the link before moving. For example, change an editor script’s
`read_asset("Tools/map.lua")` to use the new path relative to **Assets**.
A script named only by its filename in an Inspector or gizmo binding can
still match in the new folder. The check reads saved files and literal
paths. Check paths assembled by code yourself.

Rot also checks the game icon and model resources. Embed external textures
and buffers before moving a model. A move stops if it would break an image
link or fill a missing one with the wrong image. Repair unreadable files or
redirected folders, then try again. If an old asset still owns an empty
destination, restore that asset or choose a different folder.

Avoid editing either file in another program during a move. If another
program takes both names, Rot may leave the original settings in a hidden
`.rot-move-….recovery` file. Close the project and back up both folders.
Match the recovery file to the original source before restoring its
`.rotmeta` name. Keep any conflicting files until you have checked them.

## Find where an asset is used

On Linux or Windows, select an imported asset in **Assets** and choose
**Assets → Find Uses**.
You can also right-click the asset, or press **Ctrl+K** with the asset
selected and run **Find Uses**. You can assign the command a shortcut.

The **Open scene** row reflects unsaved changes. Rot skips its saved copy.
A lantern that appears once on its own and inside three stalls has four
instances and one direct reference. Scroll to see more results.
Choose a scene to open it or an instance to select it. Rot asks
about unsaved changes first. **Escape** cancels. Choose a material or
prefab file to select it in Assets. In Prefab Mode, the list covers the
host scene and saved files. Return to the scene to open a result.

Rot looks for exact asset IDs and project paths, including paths stored as
keys and paths with backslashes. It checks the project's settings and
top-level scenes named `scene.json` or ending in `.scene.json`, regardless
of capitalization. It also checks the startup scene and Start Transition
destination even if they have custom filenames. Under `Assets`, it checks
visible `.prefab` and `.material.json` files. It skips hidden folders,
hidden files except `.rot-project.json`, and the asset's own definition.
It cannot follow references constructed in scripts.

If two files have the same asset ID, resolve the conflict before choosing
a result. On Linux you can still move a failed import to the project trash.
If Rot can’t check its references, review the file before confirming.

**An incomplete search can miss uses.** Check the listed files, refresh
Assets and search again before removing a file. Rot flags unreadable,
invalid, linked or changed files. A search checks up to 16,384 directory
entries, 16 folders deep, and reads up to 4,096 files including prefab
sidecars. It reads up to 256 MiB overall, 32 MiB per file, 8 MiB of project
settings and 4 KiB per prefab sidecar. It keeps up to 32 MiB of prefab
data for nested instances and lists up to 512 matching files and 512
instances.

An approved app can use `asset_find_uses` while edits are paused. Check
`partial` and `unreadable` before treating an empty list as a complete
answer. The live scene appears once in `open_scene`. The other matches
appear in `files`. You can keep editing while Rot searches. If your scene
or asset changes, run the search again.

## Share assets between projects

1. In the **Assets** panel, open the folder you want to share, then choose
   **Assets → Export Package…** and pick where to save it. The folder and
   everything in it go into one `.rotpackage` file. With **Assets** itself
   open, the whole of it is packaged under the project's name.
2. In the other project, choose **Assets → Import Package…** and pick the
   file. The folder appears in **Assets** with its models, textures,
   sounds, scripts, materials and prefabs, and the references between
   them still work, because the package carries each asset's identity.

A package can be imported into a project once: a second copy would give
two assets the same identity, so it is refused, as is a package whose
folder name is already taken in **Assets**. Rename the folder in one of
them first. Assets the folder uses from outside it are not packaged;
keep what belongs together in one folder. On Linux only for now.

## Choose how sound is packaged

Import a WAV, OGG, MP3 or FLAC and select it in **Assets**. Under **Import
Settings**, **Compression** defaults to **Preserve Source** and packages the
original file. Select **FLAC** to compress the clip during Build. **Precision**
sets how many bits are retained per sample. **Economy** uses 8, **Balanced**
uses 12, and **High** uses 16. The cook preserves the clip's channel count,
sample rate and duration. Compare the package sizes with your own source files.

**Load Type** controls playback independently of compression. **Streaming**
reads from disk, **Decompress On Load** keeps decoded samples in memory, and
**Automatic** streams clips at least ten seconds long. Settings follow the
asset's `.rotmeta` file. Each Inspector edit can be undone through **Edit →
Undo**, and a failed Reimport keeps the last accepted clip. Repair the source
before building again.

Connected apps can read these settings with `asset_inspect`. On Windows,
change them in the Inspector and ask the app to check again. On Linux,
the app can call `asset_refresh` with current scene and asset guards. The
settings change together in one Undo step. Pass `sound_compression` as
`preserve_source` or `flac`. With FLAC, set `sound_quality` to `economy`,
`balanced`, or `high`.
Use `sound_load_type` to change how the clip is loaded, and `sound_tempo`,
`sound_beats_in_bar` and `sound_first_beat` in `asset_texture_settings` to
give it a beat (`sound_tempo` null removes it).

## Make and assign a material

1. On Linux or Windows, open the destination folder in **Assets**.
   Choose **Assets → Create → Material…** or right-click the folder and
   choose **Material…**. Type **Clay** and check the path. Enter creates
   the file and Escape cancels. If the name is taken, choose another one.
   Rot selects `Clay.material.json` in **Assets**.
2. Select the new material file and click **Edit Material…** in its
   Inspector. In **PBR (Standard)**, use **Base Color Map** to pick
   your imported texture. **Metallic** and **Roughness** set the surface response.
3. Click **Done**. Select **Cube** in **Hierarchy** and choose the new
   material under **Mesh Renderer → Material**. Inspect the result in
   **Lit** shading with [Surface HDR](look.md) enabled.
4. Assign the same file to another renderer to share its appearance.
   Edits to a shared material affect the renderers that use it.
5. Select **File → Save** to save the scene's material assignment.

For a green version of Clay, select the file and choose **Assets → Create →
Material Instance…**. Type **Clay Moss** to replace the suggested name.
Open **Edit Material…**, choose **Override** beside **Tint**, click the
color swatch and choose a green. Assign **Clay Moss** to the cube and
save. Other objects that use **Clay** keep their original color.
[More about material instances](look.md#make-variants-of-a-material)

To share a material that exists only in a scene, select an object using it
and open **Mesh Renderer → Edit Material → Save as Asset…**. Rot saves
the new file under `Assets/` and updates its scene users. It adds a number
if the name is taken. Undo can restore scene assignments. The new file
stays in **Assets**.

A compatible GLB can bring in its own materials. Look in **Import Warnings**
when a model's textures or finish differ from the source.

Rot imports dense glTF and GLB vertex colors from `COLOR_0` as linear RGB
or RGBA. Export them as floats or normalized unsigned 8-bit or 16-bit
values. Vertex colors multiply the material tint and Base Color texture.
Vertex alpha affects **Mask** and **Blend** materials. If your exporter
uses sparse colors, export a dense color stream to retain the paint.

On Linux, select a model imported before vertex color support in **Assets**
and choose **Reimport**. Existing placements pick up the paint and keep
their scene edits and material assignments. To try it, import
[`VertexPaint.gltf`](../../examples/vertex-colors/VertexPaint.gltf) and choose
**Place in Scene**. You can Undo the placement in one step.

A glTF material marked with `KHR_materials_unlit` becomes an
[Unlit](look.md) material when you place the model. It keeps its base
color, Base Color map, vertex paint, opacity and sidedness, and ignores
the lights. Other materials on the same model stay lit. Try it with
[`UnlitPaint.gltf`](../../examples/vertex-colors/UnlitPaint.gltf).

A glTF material with `KHR_materials_emissive_strength` sets
[Emission Intensity](look.md#make-a-surface-glow) on the placed material.
Try it with [`EmissiveSign.gltf`](../../examples/vertex-colors/EmissiveSign.gltf).
Models imported before this support keep an intensity of 1. On Linux,
choose **Reimport** and place them again to pick up the new value.

A glTF material with `KHR_materials_clearcoat` sets **Coat**, **Coat
Roughness** and their maps on the placed material
([Add a clear coat](look.md#add-a-clear-coat)). The coat's own normal map
is left out, and **Import Warnings** says so. A model imported before this
support keeps its look until you choose **Reimport** and place it again.
Sheen and transmission are not read: a file that lists them as optional
imports without them, with a warning, and one that requires them is
refused.

For a model imported before Unlit support, **Reimport** on Linux updates
the model and its thumbnail. Copies already in the scene belong to the scene
and stay lit, with any edits you made. Place the model again to get the
Unlit material, or set **Shading** to **Unlit** on the existing copy.

## Working with Git

When the project folder is inside a Git repository, Rot shows what you
have changed since your last commit. The project may be the repository
itself or a folder inside one.

- Each changed tile in **Assets** has a letter in its top-left corner:
  **M** modified, **N** new, **C** in conflict, **D** deleted and **R**
  renamed. The tooltip names the status. An asset counts as changed when
  its file or its `.rotmeta` file has changed.
- The **Project Scenes** list from **File → Open Scene…** marks scene
  files with the same letters.
- The current branch appears in parentheses after the project name at the
  top of the window, or `detached at` and a commit ID.

Rot uses your own `git`. The marks update after you save, when assets
change and when you return to the editor window. Turn them off with
**Show Version Control Status** in **Edit → Preferences → General**.
Nothing is shown when Git is not installed or the folder is not in a
repository. Push, pull, branches and merges stay in your usual Git tool.

### See what changed

**Window → Version Control** opens the pane with two tabs.

**Changes** lists the files changed since the last commit. An asset and its
`.rotmeta` file are one line, and so is an asset you moved. Choose a line,
or press the up and down arrow keys, to see the difference:

- A scene or prefab lists the changed objects, components and fields with
  their values before and after. **Lines** shows the file's text instead.
- Text shows the removed and added lines, and says when line endings changed.
- A file with the same text says what else changed: whether it can be run as a
  program, or only what is staged.
- A submodule is listed when it stands at another commit. Rot does not commit
  it, and does not look for changes inside it.
- Pictures stand side by side.
- Text over 2 MiB, scenes over 24 MiB and pictures over 32 MiB show only
  their size, and so do other files.

**History** lists the commits of the project, 1,000 at a time. Choose one to
see its message, its files and what it changed in each. **File History** in
**Changes** lists the commits of one file. The commits of a repository around
the project appear only when they changed the project. When reading took too
long, press **Read Again**.

### Commit

1. Tick the files in **Changes**. Space ticks the chosen line, **All** ticks
   every line.
2. Write a message. Its first line is the title.
3. Press **Commit**.

Only the ticked files go in, as they are saved. Other files you staged in
another Git tool stay staged; if you staged part of a ticked file, the commit
takes the whole file. Rot names scenes with unsaved changes first and offers
**Save All**.

A file you took out of Git with `git rm --cached` is listed as deleted. The
commit takes it out and leaves your file in the folder. When a file took the
place of a folder, or the other way round, tick both or neither. A link goes
in as a link, never as the files it leads to. Two kinds of files cannot go in,
as the commit would drop their staged text: one that you staged and then
deleted, and one whose staged text differs while the file is as in the last
commit. Discard them, or leave them out.

The commit goes to the branch the pane shows. If another one was chosen since,
in a terminal for example, nothing is committed. Look at the list, then commit
again.

A tick goes away when the line turns into another change, for example when a
modified file is deleted.

You cannot leave the project while a commit runs. Wait for it or press
**Stop** at the top of the pane.

Name and e-mail come from your Git settings. Without them Rot says so and
commits nothing. It also commits nothing during a merge, a rebase or a
cherry-pick, and while another Git program holds the repository's lock.

A repository can have hooks: programs Git runs with a commit. Rot names them
and asks before the first run. If you cancel, nothing is committed.

- For a script in the hooks folder, or a command that is just one script of
  the repository, Rot asks again when that script changes. It does not watch
  other files that the script uses.
- For any other command, such as `sh check.sh` or `./a.sh && ./b.sh`, Rot asks
  at every commit.
- When a hook adds other changes to the commit, nothing is committed. Look at
  the files, then commit again.
- Hooks need Git 2.36 or newer. With an older Git, commit in another tool.

**Stop** ends a hook that takes too long; Rot stops it after 10 minutes. Some
hooks put changes that are not part of the commit aside and put them back when
they end. Rot interrupts them as Ctrl+C does and gives them 16 seconds for it.
A hook that still runs is ended by force, on Windows at once. Rot says so then:
look for missing changes where that hook keeps them, before you go on.

On Windows, a stopped commit can leave `.git/index.lock` behind. Rot names the
file; delete it when no Git program is running. Then look at `git status`. If
it lists files of the last commit as staged changes, run `git reset`, or the
next commit undoes that one. `git reset` keeps your files and unstages
everything.

If Git does not say whether a commit was made, Rot tells you so. Look for it in
**History**. When it is not there, the ticked files are staged; commit again.

### Discard changes

**Discard…** takes the ticked files back to the last commit. Rot names the
files and the unsaved scenes among them first. A new file is removed, a
deleted one comes back, and an open scene opens again from its file. A file
you took out of Git but kept is replaced by the last commit's.

Before it changes anything, Rot copies the files to a folder outside the
project and checks the copy. If a step fails, the project is as it was. Rot
does not replace links, or a folder that still has other files in it.
**Discarded Files** lists the copies. **Put Back** returns the files of one,
and removes the files that the discard brought back, unless you changed them
since. **Open Folder** shows the copies. Unsaved scenes and staged text that the
folder's file did not have are in the folders `unsaved` and `staged` beside the
files. Rot never deletes these copies; delete them from the folder when you no
longer need them.

The copies belong to the place of the project. After you move or rename it, the
list is empty, and **Open Folder** shows the copies of all projects: look for
the old name. A copy whose list is damaged is counted above the others; its
files are still in the folder.

If the computer stops while files are replaced, use **Put Back**. A folder
named `.rot-discard-…` can be left in the project. It can hold a file that
another program was still writing to, so look into it before you delete it.

### Repositories Rot does not use

A repository's own configuration (`.git/config`, an include or a worktree
config) can name programs for Git to run. Rot does not use a repository that
sets a clean filter, a Git LFS extension, an fsmonitor program or an include
there. It does not commit or discard in one that sets
a smudge filter or a signing program. The pane names the setting. Filters
and signing you set up in your own Git settings, such as Git LFS, work as
usual. Rot also does not use a repository that belongs to another user of
the computer.

Reading never downloads anything. When Git LFS keeps a file elsewhere, fetch
it with Git LFS first; Rot says so instead of showing or restoring it.

**New Project** writes a `.gitignore` listing the editor's local files,
such as the `.rot-cache/` import cache and lock files. Rot never changes
an existing project's `.gitignore`.

Next, [set the look](look.md).
