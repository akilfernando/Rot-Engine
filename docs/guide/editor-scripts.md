# Add your own Tools commands

An editor script is a Lua file in your project's `Editor/` folder. It adds a
command to the **Tools** menu and the command palette. Running it edits the
open scene, and one **Undo** reverses the whole run. Unity's `[MenuItem]`
editor scripts and Unreal's Editor Utilities serve the same purpose.

The Rot Yard sample has three:
[`examples/rot-yard/Editor/scatter_copies.lua`](../../examples/rot-yard/Editor/scatter_copies.lua).
Select an object and choose **Tools → Scatter Copies…**. A dialog asks for
**count** and **radius**; press **Enter**. The copies appear in a ring
around the object, and they are selected. Press **Ctrl+Z** once to remove
them all.
[`examples/rot-yard/Editor/sliding_gate.lua`](../../examples/rot-yard/Editor/sliding_gate.lua)
puts **Open** and **Close** buttons in the Inspector: open `lift.scene.json`,
select **Sliding Gate** and click **Open** under its **Sliding Gate Motion**
Script. [`scene_report.lua`](../../examples/rot-yard/Editor/scene_report.lua)
is a tool in a panel; see [Keep a tool open in a panel](#keep-a-tool-open-in-a-panel).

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
there. **Tools → Reload Editor Scripts** reads every file again and reports
in the Console. The palette lists each script as **Tools: <name>**.

Scripts in `Editor/` are not part of your game. A build includes only the
scripts under `Assets/`.

## Give a command a shortcut

Add `shortcut`, and those keys choose the command as **Tools** does, like a
`[MenuItem]` hotkey in Unity. A command with `arguments` opens its dialog.
The keys show beside the command in **Tools** and the command palette, and
under **Editor Scripts** in **Help → Keyboard Shortcuts**.

```lua
return {
    name = "Raise Selection",
    shortcut = "Ctrl+Alt+R",
    run = function(editor) end,
}
```

- Write the keys as the Keyboard Shortcuts page does: `Ctrl`, `Alt` and
  `Shift` joined with `+`, then one key. Ctrl or Alt is required, so
  typing and the Scene view's own keys are never taken. Case and order do
  not matter.
- The key is a letter, a digit, F1 to F20, Space, Enter, Tab, Backspace,
  Delete, Insert, Home, End, PageUp, PageDown, or one of `,` `.` `=` `;`
  `/` `\` `[` `]` and `` ` ``.
- A built-in shortcut on the same keys wins, and between two scripts the
  file whose name sorts first wins. The other script still runs from
  **Tools**; the Console says once what holds its keys, and the Keyboard
  Shortcuts page shows it beside the script. Change a script's keys in its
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
  you click it. A report holds up to 500 lines of 512 bytes; past that the
  run goes on and the report ends with a note. Outside a panel both print to
  the Console.
- A run that succeeds replaces the report. A run that fails is undone as
  usual and leaves the last report, with the error above it.
- Each click is one **Undo** step, or none if the script changed nothing.
  The buttons are disabled during Play, with the reason in their tooltip.
- A script with a `panel` is not in the **Tools** menu unless it also sets
  `menu = true`.

The report is plain text. The editor shows it and never runs it.

## The `editor` table

| Call | Does |
| --- | --- |
| `editor.selection()` | The selected object ids, the active object first. |
| `editor.select(ids)` | Selects these objects. The first becomes active. |
| `editor.call(operation, args)` | Runs one scene operation and returns its result table. An error stops the script. |
| `editor.report(text)` | Adds a line to the panel's report. Outside a panel, prints it. |
| `editor.report_object(id, text)` | Adds a report line that selects the object when clicked. Outside a panel, prints the text. |
| `print(...)` | Writes a line to the Console under **Editor Script**. |

`editor.call` takes the operations AI apps use, with the same arguments,
and fills in the session and revision guards for you. These are available:
`scene_inspect`, `scene_components_inspect`, `asset_inspect`,
`scene_create`, `scene_group_create`, `scene_duplicate`, `scene_transform`,
`scene_transform_many`, `scene_rename`, `scene_reparent`, `scene_delete`,
`scene_delete_many`, `scene_components_edit`, `scene_mesh` and
`scene_model_place`. Use `rot_tools` from an AI app, or read the MCP tool
list, for each one's arguments. Anything that saves, imports, builds,
plays or undoes is refused by name.

## What a run can do

- A run is one step in **Edit → Undo** and in the Undo History, labelled
  with the script's name and **Script**. It is not an AI edit and does not
  appear in AI Activity.
- If the script raises an error, or an operation fails, the editor undoes
  everything that run changed and puts the message in the Console. The
  scene, its history and the selection are left as they were, so an edit
  you had just undone can still be redone. A run whose changes cannot be
  joined into one Undo step is undone the same way. A run that succeeds and
  changes the scene clears **Redo**, as any new edit does.
- Scripts cannot open files, start programs or reach the network. They have
  the same Lua libraries as game scripts.
- A run stops after 10 million Lua instructions, 64 MiB of memory or 1,024
  `editor.call` calls, so a script stuck in a loop cannot freeze the editor.
- Scripts are off during Play and while another edit is in progress, such as
  a drag in the Scene view. Their Inspector and panel buttons are disabled
  then, and their tooltip says why.
- The editor lists up to 64 files of at most 64 KiB each.

Scripts run only when you choose them. Treat a project's `Editor/` folder
like any other code you run: read scripts from a project you did not write
before you use them.
