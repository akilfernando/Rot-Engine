# Add your own Tools commands

An editor script is a Lua file in your project's `Editor/` folder. It adds a
command to the **Tools** menu and the command palette. Running it edits the
open scene, and one **Undo** reverses the whole run. Unity's `[MenuItem]`
editor scripts and Unreal's Editor Utilities serve the same purpose.

The Rot Yard sample has one:
[`examples/rot-yard/Editor/scatter_copies.lua`](../../examples/rot-yard/Editor/scatter_copies.lua).
Select an object and choose **Tools → Scatter Copies**. Twenty copies appear
in a ring around it, and the copies are selected. Press **Ctrl+Z** once to
remove them all.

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

## The `editor` table

| Call | Does |
| --- | --- |
| `editor.selection()` | The selected object ids, the active object first. |
| `editor.select(ids)` | Selects these objects. The first becomes active. |
| `editor.call(operation, args)` | Runs one scene operation and returns its result table. An error stops the script. |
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
  scene, its history and the selection are left as they were.
- Scripts cannot open files, start programs or reach the network. They have
  the same Lua libraries as game scripts.
- A run stops after 10 million Lua instructions, 64 MiB of memory or 1,024
  `editor.call` calls, so a script stuck in a loop cannot freeze the editor.
- Scripts are off during Play and while another edit is in progress, such as
  a drag in the Scene view.
- The editor lists up to 64 files of at most 64 KiB each.

Scripts run only when you choose them. Treat a project's `Editor/` folder
like any other code you run: read scripts from a project you did not write
before you use them.
