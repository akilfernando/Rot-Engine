# Add your own Tools commands

An editor script is a Lua file in your project's `Editor/` folder. It adds a
command to the **Tools** menu and the command palette. Running it edits the
open scene, and one **Undo** reverses the whole run. Unity's `[MenuItem]`
editor scripts and Unreal's Editor Utilities serve the same purpose.

The Rot Yard sample has six:
[`examples/rot-yard/Editor/scatter_copies.lua`](../../examples/rot-yard/Editor/scatter_copies.lua).
Select an object and choose **Tools → Scatter Copies…**. A dialog asks for
**count** and **radius**; press **Enter**. The copies appear in a ring
around the object, and they are selected. Press **Ctrl+Z** once to remove
them all.
[`examples/rot-yard/Editor/sliding_gate.lua`](../../examples/rot-yard/Editor/sliding_gate.lua)
puts **Open** and **Close** buttons in the Inspector: open `lift.scene.json`,
select **Sliding Gate** and click **Open** in its **Script** section, whose
**Source** is **Sliding Gate Motion.lua**. [`scene_report.lua`](../../examples/rot-yard/Editor/scene_report.lua)
is a tool in a panel; see [Keep a tool open in a panel](#keep-a-tool-open-in-a-panel).
[`save_kit.lua`](../../examples/rot-yard/Editor/save_kit.lua) writes files:
select a few objects, choose **Tools → Save Kit…**, enter a name and press
**Enter**. The first object becomes `Assets/Kits/<name>.prefab`, and
`Assets/Kits/<name>.csv` lists every selected object's position; see
[Write files in Assets](#write-files-in-assets).
[`gate_gizmos.lua`](../../examples/rot-yard/Editor/gate_gizmos.lua) draws a
line from the gate to where it opens in the Scene view, with a label, and an
**open** handle you drag to set how far it opens; see
[Draw gizmos in the Scene view](#draw-gizmos-in-the-scene-view) and
[Drag handles](#drag-handles).
[`archive_kits.lua`](../../examples/rot-yard/Editor/archive_kits.lua) moves
the kits Save Kit made that the open scene does not place into
`Assets/Kits/Archive/`; see [Copy, move and delete assets](#copy-move-and-delete-assets).

## Write a script

Make a folder called `Editor` next to `Assets` and add a `.lua` file. The
file returns a table with a `name` for the menu and a `run` function:

```lua
return {
    name = "Raise Selection",
    run = function(editor)
        for _, id in ipairs(editor.selection()) do
            local found = editor.call("scene_inspect", { search = id })
            for _, object in ipairs(found.objects) do
                if object.id == id then
                    local t = object.transform
                    t.translation[2] = t.translation[2] + 1
                    editor.call("scene_transform", { object_id = id, transform = t })
                end
            end
        end
    end,
}
```

The editor reads `Editor/` when the project opens and each time you open
the **Tools** menu or the command palette, so a new or changed file shows up
there. When you save a script from another editor, Rot reads it again
within about a second of the save, without opening a menu; see
[Reload when saved](#reload-when-saved). **Tools → Reload Editor Scripts**
reads every file again and reports in the Console. The palette lists each
script as **Tools: \<name>**, with **…** at the end if the script has
`arguments`.

Scripts in `Editor/` are not part of your game. A build includes only the
scripts under `Assets/`. A script can still
[check a build or add files to it](#check-a-build-and-add-files).

## Give a command a shortcut

Add `shortcut`, and those keys choose the command as **Tools** does, like a
`[MenuItem]` hotkey in Unity. A command with `arguments` opens its dialog.
The keys show beside the command in **Tools** and the command palette, and
under **Editor Scripts** in **Help → Keyboard Shortcuts…**.

```lua
return {
    name = "Raise Selection",
    shortcut = "Ctrl+Alt+R",
    run = function(editor) end,
}
```

- Write the keys as the **Shortcuts** page in **Preferences** does: `Ctrl`,
  `Alt` and `Shift` joined with `+`, then one key. Ctrl or Alt is required, so
  typing and the Scene view's own keys are never taken. Case and order do
  not matter.
- The key is a letter, a digit, F1 to F20, Space, Enter, Tab, Backspace,
  Delete, Insert, Home, End, PageUp, PageDown, or one of `,` `.` `=` `;`
  `/` `\` `[` `]` and `` ` ``.
- A built-in shortcut on the same keys wins, and between two scripts the
  file whose name sorts first wins. The other script still runs from
  **Tools**; the Console says once what holds its keys, and the
  **Shortcuts** page shows it beside the script. Change a script's keys in its
  file. Rebinding a built-in command onto a script's keys takes them.
- Script shortcuts follow the built-in ones: nothing happens while you
  type in a text field, while Preferences are open or while another window
  has focus. During Play the keys do nothing and the Console says why.
- A script with a `panel` and no `menu = true` may declare a shortcut too;
  it opens **Window → Script Panels** on that script.
- A shortcut the editor cannot read, such as `"G"` or `"Shift+G"`, is
  ignored with a Console warning that names the file. The command stays in
  **Tools**.
- A new or changed shortcut takes effect when the editor next reads
  `Editor/`: when you open **Tools** or the palette, or choose
  **Tools → Reload Editor Scripts**.

The Rot Yard sample's **Scatter Copies** uses **Ctrl+Alt+S**.

## Ask for values

Add an `arguments` table, and the command asks for values before it runs,
like an editor window in Unity or an Editor Utility Widget in Unreal. Its
name in the menu ends in **…**. Each field takes its type from its default,
the same way Script `properties` do: a number, a Boolean, text, three
numbers, a list of text, or `"object"`, `"asset"`, `"prefab"` or `"sound"`
for a reference. A script declares up to 16.

```lua
return {
    name = "Scatter Copies",
    arguments = { count = 20, radius = 4, around = "object" },
    run = function(editor, args)
        print(args.count, args.radius, args.around)
    end,
}
```

A range and a choice work as they do for Script properties:
`count = { 20, min = 1, max = 100 }` shows a slider with the number beside
it, and `shape = { "ring", options = { "ring", "grid" } }` a dropdown, in
the dialog and in **Script Panels**. A run with a value outside the range
or options stops before it changes anything, and the Console names the
range or the options.

The dialog opens with the values you entered last time in this session,
or the defaults. **Enter** runs the command and **Escape** cancels it.
`run` gets the values as `args`. A reference is the object or asset id, or
`""` when the field is empty.

## Add buttons to the Inspector

An `inspector` table puts buttons on every object with a Script that uses
the named file, under that Script's fields, in a row labelled with the
command's name:

```lua
return {
    name = "Door",
    inspector = { script = "door.lua", buttons = { "Open", "Close" } },
    run = function(editor, args, context)
        print(context.object, context.button)
    end,
}
```

A click finishes any edit you were making in the Inspector, then runs the
script with `context.object` set to the object's id and `context.button`
to the label. `args` holds the declared defaults. A script declares up to 8
buttons. `script` is the file name, or a path that ends the file's path,
such as `"Doors/door.lua"`. From **Tools**, `context.object` and
`context.button` are `nil`. Each click is one **Undo** step.

The editor reads these tables when it reads the file, and never runs the
script to draw them. If the file changed since then, choosing the command
reads it again and asks you to run it again.

## Draw gizmos in the Scene view

A `gizmos` table draws lines, boxes, spheres and labels in the Scene view
for every object with a Script that uses the named file, like Unity's
`OnDrawGizmos`:

```lua
return {
    name = "Spawn Radius",
    gizmos = {
        script = "spawner.lua",
        selected_only = false,
        draw = function(draw, object)
            draw.sphere(object.position, object.properties.radius, { color = { 0, 1, 0 } })
            draw.text(object.position, object.name)
        end,
    },
}
```

`draw` is called once for each such object, at most 256. `object` holds
`id`, `name`, `component` (the id of the Script that uses the file),
`selected`, the world `position`, `rotation` and `scale`, and
`properties`, the Script's values over its declared defaults. A
reference is its id. With `selected_only = true` only selected objects
are drawn for. `draw.line`, `draw.ray`, `draw.box`, `draw.sphere` and
`draw.text` take the same values and `color` option as
[`host.debug`](../LUA-API.md#debug-drawing); a bad value skips that shape
with one Console warning. Gizmos are drawn on top of the scene.

### Drag handles

A gizmo can also draw handles that you drag in the Scene view, like
Unity's `Handles` or an Unreal component visualizer. Add `on_handle` to
`gizmos`; it runs when you release a handle you dragged:

```lua
return {
    name = "Spawn Radius",
    gizmos = {
        script = "spawner.lua",
        draw = function(draw, object)
            draw.handle_radius("radius", object.position, object.properties.radius)
        end,
        on_handle = function(editor, object, id, value)
            editor.call("scene_components_edit", { edits = { {
                operation = "set_script_number", object_id = object.id,
                component_id = object.component, name = id, value = value,
            } } })
        end,
    },
}
```

| Call | Draws | `value` on release |
| --- | --- | --- |
| `draw.handle_position(id, point)` | A round grip you drag in the plane facing the camera. | The new point, `{ x, y, z }`. |
| `draw.handle_slider(id, origin, axis, value)` | A line from `origin` and a square grip at `origin + axis * value`, dragged along `axis`. | The new number. |
| `draw.handle_radius(id, center, radius)` | A circle facing the camera and a square grip on it. | The new radius, 0 or more. |

- `id` is a text of 1 to 64 bytes, different for each handle of one
  object; `on_handle` gets it back. Points and axes are `{ x, y, z }`,
  as in the shapes above; a bad value skips that handle with a warning.
- A grip brightens under the pointer, and while you drag it a label shows
  its id and value. The scene does not change until you release.
- `on_handle(editor, object, id, value)` runs like a command: it has the
  `editor` table, and its changes are one **Undo** step named after the
  script. If it fails, its changes are undone and the Console says why.
  A release where the value did not change runs nothing.
- **Escape**, Play, another edit to the scene or switching Script Gizmos
  off cancels a drag, with no change.
- A handle under the pointer wins over the transform gizmo, a collider's
  handles and clicking to select.
- A pass draws at most 64 handles in all; over that, the rest are not
  drawn and the Console says so once. Without `on_handle`, handles are
  not drawn and the Console says why once.

The Rot Yard sample's
[`gate_gizmos.lua`](../../examples/rot-yard/Editor/gate_gizmos.lua) draws
an **open** slider on the gate in `lift.scene.json`. Drag it along the gate
to set how far the gate opens; the gate's Script's `open_x` and the Gate
Beacon follow, and one **Undo** puts both back.

A file with `gizmos` needs no `run`. Without `run` it is not a command and
may not declare `inspector`, `panel` or `shortcut`. With both, it is a
command that also draws.

The gizmos are drawn while editing, never in Play. The editor draws them
again when the scene, an asset, the selection or the script changes, and
hides them while you drag an object or a Transform number. **View Presets → Script Gizmos** in the Scene
view switches them off. The function has no `editor` table and cannot
change anything. Each file gets 1 million instructions, 16 MiB and 16
printed lines each time, and all files together 1,024 shapes; over a limit,
the rest is not drawn and the Console says so once. An error turns that
file's gizmos off, with one Console error, until you save it again.

## Keep a tool open in a panel

A `panel` table turns a script into a tool you keep open beside the scene,
as you would an EditorWindow in Unity or an Editor Utility Widget in Unreal.
Open it with **Window → Script Panels**. The pane docks like any other: drag
its tab wherever you want it.

```lua
return {
    name = "Scene Report",
    panel = { buttons = { "Refresh", "Select Them" } },
    run = function(editor, args, context)
        for _, object in ipairs(editor.call("scene_inspect").objects) do
            editor.report_object(object.id, object.name)
        end
        editor.report("Pressed " .. context.button)
    end,
}
```

The Rot Yard sample
[`examples/rot-yard/Editor/scene_report.lua`](../../examples/rot-yard/Editor/scene_report.lua)
lists the objects that draw a mesh but have no collider. Open
**Window → Script Panels** and click **Refresh**; click a row to select that
object, or **Select Them** to select them all.

- The choice at the top lists every script with a `panel`. The pane keeps
  your choice until the editor closes.
- The script's `arguments` appear as fields above the buttons. A button runs
  with the values in the fields, and the Tools dialog remembers them too.
- A button runs the script with `context.button` set to its label and
  `context.panel` set to `true`. A script declares 1 to 8 buttons, as for
  the Inspector.
- `editor.report(text)` adds a line under the buttons, and
  `editor.report_object(id, text)` adds a line that selects the object when
  you click it. `editor.report_heading(text)` adds a bold heading,
  `editor.report_row(label, value)` a row with the label in a column on the
  left, `editor.report_separator()` a line across, and
  `editor.report_progress(label, fraction)` a bar filled to `fraction`, 0
  to 1. They are drawn in the order the script adds them. A report holds up
  to 500 lines of 512 bytes, of every kind together; past that the run goes
  on and the report ends with a note. Outside a panel each prints as one
  line to the Console: a row as `label: value`, a progress bar as
  `label: 50%`.
- A run that succeeds replaces the report. A run that fails is undone as
  usual and leaves the last report, with the error above it.
- Each click is one **Undo** step, or none if the script changed nothing.
  The buttons are disabled during Play, with the reason in their tooltip.
- A script with a `panel` is not in the **Tools** menu unless it also sets
  `menu = true`.

The report is plain text. The editor shows it and never runs it.

## Draw in a panel or the Inspector

A `draw` function beside `panel` or `inspector` draws a chart, a gauge or a
small map in a box, as Unity's `OnGUI` drawing or an Unreal Slate paint
does. A panel draws its box under its buttons:

```lua
panel = {
    buttons = { "Refresh" },
    height = 64,
    draw = function(canvas, context)
        for n, line in ipairs(context.report) do
            if line.kind == "row" then
                canvas.rect(120, n * 20, tonumber(line.value), 14, { fill = true })
                canvas.text(4, n * 20 + 7, line.text, { color = "weak" })
            end
        end
    end,
},
```

An Inspector drawing goes at the end of every Script section that uses
`script`, after any buttons. It needs no buttons and no `run`:

```lua
return {
    name = "Range Preview",
    inspector = {
        script = "turret.lua",
        height = 80,
        draw = function(canvas, object, properties)
            local scale = canvas.width / 2 / 50
            canvas.circle(canvas.width / 2, 40, properties.range * scale, { color = "accent" })
            canvas.text(4, 10, object.name)
        end,
    },
}
```

The Rot Yard sample's **Scene Report** panel draws a bar for each count
Refresh reported. In `examples/content/script-layout`,
[`Editor/drone_path.lua`](../../examples/content/script-layout/Editor/drone_path.lua)
draws each drone's path in its Inspector; choose **fly** and it rises.

- The box is the pane's width and `height` points tall, 16 to 240 (120
  when left out). `canvas.width` and `canvas.height` give its size; x runs
  right and y down from the top left. Coordinates outside the box are moved
  to its edge.
- `canvas.line(x1, y1, x2, y2)`, `canvas.rect(x, y, width, height)`,
  `canvas.circle(x, y, radius)` and `canvas.text(x, y, text)` take an
  optional last table: `color`, `width` for a line or outline, `fill = true`
  for a rectangle or circle, and `size` (8 to 32) and `align` (`"left"`,
  `"center"` or `"right"`) for text. A colour is `{ r, g, b [, a] }` from 0
  to 1 or one of the editor's own: `"text"`, `"weak"`, `"accent"`,
  `"success"`, `"warning"` and `"error"`, which suit every theme. Lines,
  outlines and text default to `"text"`, filled shapes to `"accent"`.
- Text is one plain line of at most 256 bytes; it is never a link or
  markup. A screen reader reads the box as "Range Preview drawing" with its
  texts.
- A panel's `context` holds `arguments` (the values in its fields),
  `selection` (`{ id, name }` for each selected object, the active one
  first) and `report`, the last report's lines as `{ kind, text, value,
  object }` with `kind` one of `"text"`, `"heading"`, `"row"`,
  `"separator"` or `"progress"`.
- An Inspector drawing gets `object` (`id`, `name`, `component`) and
  `properties`, the Script's values over its declared defaults, as the
  Inspector shows them, in Play as well.

A drawing runs only while its box is on screen, and again only when
something it reads changes: for a panel the scene, the selection, its
fields or its report; for an Inspector section the object's name or its
Script's values. Resizing the box runs it again. It has no `editor` table,
so it cannot change the scene, the selection or a file. It gets the same
budget as gizmos: 1 million instructions, 16 MiB, 16 printed lines and
1,024 shapes. An error, or running out of instructions or memory, keeps the
last drawing that finished and shows why under it, with one Console line
for each version of the file.

## Write files in Assets

A script can write and read text files under the project's `Assets/`
folder, and save prefabs there:

```lua
local names = editor.read_asset("Data/names.txt")
editor.write_asset("Data/names.lua", ("return %q\n"):format(names))
editor.write_asset("Data/notes.txt", "Made by Build Names\n", { overwrite = true })
```

- Paths are relative to `Assets/`, written with `/`. Missing folders are
  made. An `Assets/` at the start is refused, so that a path never means two
  places.
- Scripts write and read only `.lua`, `.json`, `.csv`, `.txt`, `.md` and
  `.wgsl` files. A `.json` whose name has another dot, such as
  `level.scene.json`, is a file the editor writes and is refused, as are
  `.rotmeta` files, scenes, prefabs as text, the project file and import
  settings.
- Refused: absolute paths and drive letters, `\`, `..` and `.`, empty
  segments, names that start with a dot or end with a dot or space,
  `< > : " | ? *` and control characters, names Windows reserves (`CON`,
  `NUL`, `COM1`, `LPT1` and the like), and any path through a symlink. A
  read also refuses a file with other hard links. The editor checks the
  real folder after making it, not only the text of the path.
- Replacing a file that this run did not write needs `{ overwrite = true }`.
  Without it the run stops with "exists; pass { overwrite = true } to
  replace it".
- Bounds: 1 MiB per file, 256 files and 32 MiB written per run, 1,024
  files read per run, 200 bytes of path and 16 folders deep. Each error
  names the bound. Text must be UTF-8; a read of a file that is not stops
  the run.
- A read returns what this run wrote to that path, if it did.

Files appear only when the run finishes. The run writes each file beside
its final place under a hidden temporary name and renames it into place at
the end, so a crash leaves at most a hidden `.rot-script-*.tmp` file, never
a half-written one. The **Assets** pane then lists the new files as it
lists any file you add; a new `.lua` file becomes a Script asset.

The Console says which files a run wrote, followed by **Undo does not change
files.** **Undo** reverses the run's scene edits only. A text file stays as
the run left it; delete or edit it yourself. If the run fails, the editor
removes the files and folders it made and puts back the exact previous
bytes of the files it replaced. If that cannot be done, the Console names
the files that were left and why.

### Save prefabs

`editor.call("scene_prefab", ...)` takes two actions from a script:

```lua
-- Make a prefab from an object. source is optional.
local made = editor.call("scene_prefab", {
    action = "save", object_id = id, source = "Assets/Kits/Crate.prefab",
})
-- Apply an instance's change to its prefab, for every scene that uses it.
editor.call("scene_prefab", {
    action = "apply", object_id = part_id, property = "position", overwrite = true,
})
```

`source` follows the path rules above and must end in `.prefab`; it starts
with `Assets/`, as the operation's other callers write it. Applying to a
prefab that this run did not save needs `overwrite = true`. Each save or
apply counts as one of the 256 files a run writes. Other actions, such as
placing or opening a prefab, are refused.

Unlike a text file, a prefab is part of the scene's history, as **Save as
Prefab** is: one **Undo** removes the prefabs the run saved and their links
in the scene, and puts back a prefab it applied to; **Redo** writes them
again. A failed run removes them.

## Copy, move and delete assets

A script can copy, move and delete any file under `Assets/`, with its
`.rotmeta` import settings, and create materials:

```lua
editor.copy_asset("Kits/Crate.prefab", "Kits/Crate Copy.prefab")
editor.move_asset("Kits/Old.prefab", "Kits/Archive/Old.prefab")
editor.delete_asset("Kits/Unused.csv")
editor.create_material("Materials/Rust.material.json")
```

- Paths follow the rules in [Write files in Assets](#write-files-in-assets),
  for any file type but `.rotmeta` files and scenes. A copy or a move keeps
  the file type, and its destination and that file's `.rotmeta` must not
  exist yet. Missing folders are made.
- A move takes the `.rotmeta` file with it, so the asset keeps its id and
  scenes that use it still find it. On Linux and Windows a move is refused
  when a saved project file other than an `Editor/` script names the file
  by its path, as the Assets pane's **Move to Folder…** is.
- A copy gets its own `.rotmeta` with new ids, as **Duplicate** does.
- A delete moves the file and its `.rotmeta` into a new folder under the
  project's `.rot-trash`, as the Assets pane's **Delete…** does.
- A move or a delete of an asset that the open scene uses while it has
  unsaved changes is refused: save the scene first.
- `create_material` writes the starter material
  **Assets → Create → Material…** writes. The name ends in `.material.json`.
- One run uses a file in one of these calls at most once. Each counts as one
  of the 256 files a run writes; a copy's bytes count toward the 32 MiB.

Nothing changes on disk until the run succeeds. Then the files take their
new names in the order the script asked, without replacing anything; if
one cannot, the others are put back. A run that fails leaves every file
where it was. The Console lists each file copied, moved, deleted or
created, followed by **Undo does not change files.** **Undo** reverses the
run's scene edits only: move a file back, or restore it from `.rot-trash`,
yourself.

## Reload when saved

Rot watches `Editor/` while a project is open. After you save a script in
another editor, Rot waits until the folder has been quiet for 0.3 seconds
and then reads the scripts again, once, usually within a second of the
save, however the editor saved: in place,
through a temporary file and a rename, or in several writes.

- A reload waits while the game is playing, while a run is about to start
  and while a script's arguments dialog is open. It happens when they end.
- A script that does not load, such as one with a syntax error, keeps its
  last version that did: the menu, its shortcut and its panel keep working.
  The Console shows the error with its line once, until the file changes.
- An open panel, the values in a script's fields and its shortcut stay for
  every script that still exists. A field whose type changed takes the new
  default.
- **Edit → Preferences… → General → Reload Editor Scripts When Saved** turns
  this off. **Tools → Reload Editor Scripts** works either way.

## Choose settings for new files

A script with an `import` function chooses the import settings of files that
are new in `Assets/`. This one treats every texture in a `Pixel` folder as
pixel art, and keeps out names with spaces:

```lua
return {
    name = "Import Rules",
    import = function(asset)
        if asset.name:find(" ") then
            asset.refuse("Use a name without spaces.")
        end
        if asset.kind == "texture" and asset.folder:find("/Pixel") then
            return { texture_filter = "pixel", texture_max_size = 512 }
        end
    end,
}
```

The editor asks once per project whether its scripts may run by themselves.
Until you choose **Allow**, new files get the default settings and the
Console says so. The answer is a switch in **Preferences, General**.

| `asset` | For `Assets/Pixel/brick.png` |
| --- | --- |
| `path` | `Assets/Pixel/brick.png` |
| `folder` | `Assets/Pixel` |
| `name` | `brick` |
| `extension` | `png` |
| `kind` | `texture`; or `mesh`, `model`, `sound`, `script` |

Return a table of settings, or nothing to keep the defaults. The names are
the ones in the file's `.rotmeta`:

| Kind | Settings |
| --- | --- |
| `texture` | `texture_role`, `texture_max_size`, `texture_filter`, `texture_edges`, `texture_compression` |
| `mesh` | `mesh_normal_policy`; for an `.obj` also `import_scale` |
| `model` | `import_scale`, `lods`, `retarget_from`, `humanoid` |
| `sound` | `sound_load_type`, `sound_encoding`, `sound_beat` |
| All | `labels`; `address` where the Inspector has one |

- Files with an `import` function run in name order. A later file wins for
  each setting it returns.
- `asset.refuse(message)` keeps the file out, whatever the other scripts
  return. So does an error or a setting the kind does not have. **Assets**
  shows the message with the script, and with the line where Lua knows it.
  The file is tried again when it or an import script changes.
- An allowed script that does not load, or is over 64 KiB, keeps new files out
  too if its text assigns `import`. They are imported once you mend it. So does
  any script the system won't let the editor read.
- Only a file's first import asks. Settings you change later stay, and a
  changed script does not touch files that are already imported.
  [Apply it yourself](#apply-import-scripts-again) when you want that.
- `import` has `print` but no `editor` table. It can't read files or change
  the scene. A script that reaches [its limits](#what-a-run-can-do) runs
  again when an import script changes.

### Files an AI app imports

An app that calls `asset_import` for a file in `Assets/` gets the scripts'
settings too. A setting the call names wins over the scripts, and the reply
lists what the scripts set in `script_settings`. A refusal is the call's
error. `asset_texture_settings` and `asset_refresh` run no script. An app
can't allow the scripts: until you do, its reply has
`"import_scripts": "not_allowed"`.

### Apply import scripts again

To use the scripts on textures and sounds that are already imported,
right-click one, or a folder, and choose **Apply Import Scripts**. With
several assets selected, the command is in the Inspector too. A folder
includes the folders inside it.

The command replaces the settings the scripts return and keeps the others.
All changes are one step in **Undo**. An asset the scripts refuse stays as
it is, and the Console names it. A texture keeps its role
(`texture_role`), which only the first import sets. Models, meshes and
scripts are left out.

## Check a build and add files

A file in `Editor/` can run before and after each build you start with
**File → Build…**, like `IPreprocessBuildWithReport` and
`IPostprocessBuildWithReport` in Unity. Declare one function or both:

```lua
return {
    name = "Release",
    build = {
        before = function(build)
            if not build.development and not build.version then
                build.stop("Set a Product Version first.")
            end
        end,
        after = function(build)
            build.write_file("version.txt", (build.version or "dev") .. " " .. build.date)
            build.copy_file("Legal/LICENCE.txt", "licence.txt")
        end,
    },
}
```

| `build` | Example |
| --- | --- |
| `configuration` | `Default`, or the build configuration's name |
| `development` | `true` for a **Development Build** |
| `format` | `folder` or `archive` |
| `scenes` | `{ "title.scene.json", "cave.scene.json" }`, the first one first |
| `version` | The **Product Version**, or `nil` without one |
| `date`, `time` | `2026-12-31` and `18:05:09`, when the build started, in UTC |

- `build.stop(message)` stops the build. So do an error, a limit and
  **Cancel Build**. Nothing is published then, and **Error Details** shows
  the message with the script and its line.
- `build.write_file(path, text)` and `build.copy_file(project_path, path)`
  are for `after` only. `path` is in the build folder, and `project_path` is
  in the project. Folders are made as needed.
- A script can't replace or rename a file of the build, or add one whose
  name differs from another only by case. Paths can't use `..`, hidden or
  linked files, or names Windows reserves.
- The scripts of one build add at most 256 files and 256 MiB. A text is at
  most 1 MiB, a copied file 64 MiB, and a path 6 folders deep.
- Files run in name order. `print` goes to the Console. There is no `editor`
  table: a build script can't change the scene or the project.

The **Project Scripts** sample
([`examples/content/project-scripts`](../../examples/content/project-scripts/README.md))
has an import script and a build script to try.

If you have not allowed the project's scripts, the **Build** dialog asks.
**Allow** runs them from then on. **Not Now** builds without them, and the
finished build has a warning. **Cancel** goes back to the dialog. When an AI
app requests a build, you answer the same question.

An allowed script that does not load stops the build if its text assigns
`build`. The finished build names any other file in `Editor/` that was not
read, such as one over 64 KiB.

**Play** never runs these functions, with one player or several.

A build [from the command line](play-and-build.md#build-from-the-command-line)
has nobody to ask. If a script in `Editor/` declares `import` or `build`, say
what to do:

```sh
rot-editor --build ~/Games/Canopy --out ~/Releases/canopy --scripts run
rot-editor --build ~/Games/Canopy --out ~/Releases/canopy --scripts skip
```

`run` allows the scripts for that build only, including `import` for new
files the build finds. `skip` builds without them, with a warning. New files
then get the default settings and keep them. Without the flag the command
stops with exit code 2, names the scripts and changes nothing. Your answer in
the editor does not count here, and the flag does not change it.

## Run a script from the command line

For a nightly job, a terminal or CI, run one script on a saved scene with
no window:

```sh
rot-editor --run ~/Games/Canopy --script tidy
rot-editor --run ~/Games/Canopy --script tidy --save
rot-editor --run ~/Games/Canopy --script tidy --scene level-2.scene.json \
  --arg count=12 --arg around=tree-1 --save --json
```

- `--script` is a file in `Editor/`, with or without `.lua`, that **Tools**
  lists. A wrong name lists the files there are. No other script is read.
- `--scene` is a scene file in the project folder. Without it, the script
  gets the scene **Open Project…** opens: the **Startup Scene**, or
  `scene.json`.
- `--arg KEY=VALUE` sets one of the script's `arguments`; the others keep
  their defaults. Three numbers are `1,0,2.5`, a list is JSON such as
  `["a","b"]`, and a reference is an object id, or an asset's id or
  `Assets/` path. A value outside a range or options is refused before the
  script runs.
- Without `--save` nothing is kept. The command lists how many objects the
  script added, changed or removed and which files it would write, copy,
  move, delete or create, then takes everything back. Prefab files are the
  one thing that exists on disk while the script runs; they are put back
  too.
- With `--save` the files take their names and the scene is saved. If the
  scene changed on disk after the command read it, nothing is kept.
- `--save` is refused while an editor has the project open. Rot knows this
  from the record an editor keeps while AI apps can connect to it. With
  that turned off, close the project yourself first; an editor that still
  has the scene open then refuses to save over the result.
- `print` goes to standard error. `--json` prints one object on standard
  output with `script`, `name`, `scene`, `saved`, `scene_changed`,
  `objects` (`added`, `removed`, `changed`), `files` (`written`, `created`,
  `prefabs`, `copied`, `moved`, `deleted`), `log`, `warnings` when there
  are any, and `seconds`. A failure prints `error` with its `code`, `exit`
  and `message`, and the `log`.
- There is no selection without a window: `editor.selection()` stops the
  script until it has called `editor.select`. `context.object` is `nil`, as
  from **Tools**, and report lines are printed.

| Exit code | Meaning |
| --- | --- |
| 0 | The script ran |
| 1 | The script failed or reached a limit |
| 2 | Bad arguments, or no such script; the message names the ones there are |
| 3 | The project, scene or script can't be read |
| 4 | Not saved: open in an editor, changed on disk or not writable |
| 130 | Stopped with Ctrl+C |

Every code but 0 leaves the scene and `Assets/` as they were. The limits are
the ones **Tools** uses. As when you open a project, loading it may write
missing `.rotmeta` files for new assets and leaves small hidden lock files.
New assets get the default settings and keep them. If the project has an
`import` function, the command warns when that happens. To use it, open the
project in the editor first.

Only your own command calls `run`. Opening, building, testing or importing
a project does not, a build configuration can't name a script, and AI apps
have no tool for it. Two parts run by themselves once you allow them:
[`import`](#choose-settings-for-new-files) for a new file and
[`build`](#check-a-build-and-add-files) for a build. `--run` and `--test`
run neither.

This script tidies the project, then builds two configurations in turn (see
[Several builds of one project](play-and-build.md#package-the-game-on-linux-or-windows)).
Each build needs a new folder, so it puts them in one named after the day:

```sh
#!/bin/sh
set -e
project=~/Games/Canopy
out=~/Releases/$(date +%Y-%m-%d)
rot-editor --run "$project" --script tidy --save
mkdir "$out"
rot-editor --build "$project" --config Demo --out "$out/demo"
rot-editor --build "$project" --config Full --out "$out/full"
```

`set -e` stops at the first command that fails. On Windows, use the same
commands in PowerShell and check `$LASTEXITCODE` after each.

## The `editor` table

| Call | Does |
| --- | --- |
| `editor.selection()` | The selected object ids, the active object first. |
| `editor.select(ids)` | Selects these objects. The first becomes active. |
| `editor.call(operation, args)` | Runs one scene operation and returns its result table. An error stops the script. |
| `editor.report(text)` | Adds a line to the panel's report. Outside a panel, prints it. |
| `editor.report_object(id, text)` | Adds a report line that selects the object when clicked. Outside a panel, prints the text. |
| `editor.write_asset(path, text, options)` | Writes a text file under `Assets/` when the run ends. `options` is `{ overwrite = true }` or nothing. See [Write files in Assets](#write-files-in-assets). |
| `editor.read_asset(path)` | Returns the text of a file under `Assets/`. |
| `editor.copy_asset(from, to)` | Copies a file and its `.rotmeta`, with new ids, when the run ends. See [Copy, move and delete assets](#copy-move-and-delete-assets). |
| `editor.move_asset(from, to)` | Moves a file and its `.rotmeta`, keeping its ids, when the run ends. |
| `editor.delete_asset(path)` | Moves a file and its `.rotmeta` to the project's `.rot-trash` when the run ends. |
| `editor.create_material(path)` | Writes a new material file when the run ends. |
| `editor.report_heading(text)` | Adds a heading to the panel's report. Outside a panel, prints it. |
| `editor.report_row(label, value)` | Adds a label and value row to the panel's report. Outside a panel, prints `label: value`. |
| `editor.report_separator()` | Adds a line across the panel's report. |
| `editor.report_progress(label, fraction)` | Adds a progress bar filled to `fraction`, 0 to 1. Outside a panel, prints `label: 50%`. |
| `print(...)` | Writes a line to the Console under **Editor Script**. |

`editor.call` takes the operations AI apps use, with the same arguments,
and fills in the session and revision guards for you. These are available:
`scene_inspect`, `scene_components_inspect`, `asset_inspect`,
`scene_create`, `scene_group_create`, `scene_duplicate`, `scene_transform`,
`scene_transform_many`, `scene_rename`, `scene_reparent`, `scene_delete`,
`scene_delete_many`, `scene_components_edit`, `scene_mesh`,
`scene_model_place` and `scene_prefab` (save and apply only; see
[Save prefabs](#save-prefabs)). Use `rot_tools` from an AI app, or read the
MCP tool list, for each one's arguments. Anything that saves the scene,
imports, builds, plays or undoes is refused by name.

## What a run can do

- A run is one step in **Edit → Undo** and in **Undo History**, labelled
  with the script's name and **Script**. It is not an AI edit and does not
  appear under **Recent Activity** in **AI Connection**.
- If the script raises an error, or an operation fails, the editor undoes
  everything that run changed and puts the message in the Console. The
  scene, its history and the selection are left as they were, so an edit
  you had just undone can still be redone. A run whose changes cannot be
  joined into one Undo step is undone the same way. A run that succeeds and
  changes the scene clears **Redo**, as any new edit does.
- Scripts reach files only through `editor.write_asset`,
  `editor.read_asset`, the copy, move, delete and material calls and
  `scene_prefab`, and only under `Assets/`. They
  cannot start programs, reach the network, load native code or read files
  elsewhere in the project. They have the same Lua libraries as game
  scripts: no `io`, `os`, `require` or `load`. Game scripts have none of the
  `editor` calls.
- **Undo** does not change files a run wrote, copied, moved, deleted or
  created; see [Write files in Assets](#write-files-in-assets).
- A run stops after 10 million Lua instructions, 64 MiB of memory or 1,024
  `editor.call` calls, so a script stuck in a loop cannot freeze the editor.
- Scripts are off during Play and while another edit is in progress, such as
  a drag in the Scene view. Their Inspector and panel buttons are disabled
  then, and their tooltip says why.
- The editor lists up to 64 files of at most 64 KiB each.

Commands run only when you choose them. A `gizmos` function runs whenever
the Scene view needs its shapes, but it can only draw: it cannot edit the
scene, select or write files. `on_handle` runs only when you release a
handle you dragged. Treat a project's `Editor/` folder
like any other code you run: read scripts from a project you did not write
before you use them.
