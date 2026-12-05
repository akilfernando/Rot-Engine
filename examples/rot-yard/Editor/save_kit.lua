-- Tools → Save Kit…: save the active object as a prefab and write a CSV
-- that lists every selected object's name and position, both under
-- Assets/Kits/. The dialog asks for the kit's name.
--
-- One Undo removes the prefab and its link in the scene. The CSV is a
-- plain file: Undo does not remove it. If anything fails, the run removes
-- both files and the Kits folder if it made them.

local MAX_SELECTED = 200

-- Every object in the scene by id, with its name and local transform.
local function objects_by_id(editor)
    local found = {}
    local page = editor.call("scene_inspect")
    while true do
        for _, object in ipairs(page.objects) do
            found[object.id] = object
        end
        if page.next_offset == nil then
            return found
        end
        page = editor.call("scene_inspect", { offset = page.next_offset })
    end
end

-- A CSV field: quoted, with quotes doubled.
local function field(text)
    return '"' .. text:gsub('"', '""') .. '"'
end

return {
    name = "Save Kit",
    arguments = { kit = "Kit" },
    run = function(editor, args)
        local selected = editor.selection()
        if #selected == 0 then
            error("Select the objects for the kit; the first becomes its prefab.")
        end
        if #selected > MAX_SELECTED then
            error(("Select at most %d objects."):format(MAX_SELECTED))
        end
        -- The editor checks these paths: no folders above Assets, no
        -- hidden or reserved names, and only the file types scripts use.
        local prefab = ("Assets/Kits/%s.prefab"):format(args.kit)
        local list = ("Kits/%s.csv"):format(args.kit)

        -- Saving stops the run if the prefab file exists or the object is
        -- already part of a prefab; the CSV is then left as it was.
        local saved = editor.call("scene_prefab", {
            action = "save",
            object_id = selected[1],
            source = prefab,
        })

        local objects = objects_by_id(editor)
        local lines = { "name,x,y,z" }
        for _, id in ipairs(selected) do
            local object = objects[id]
            local t = object.transform.translation
            lines[#lines + 1] = ("%s,%g,%g,%g"):format(field(object.name), t[1], t[2], t[3])
        end
        -- The CSV this command wrote last time is replaced; overwrite = true
        -- says so. Without it, an existing file stops the run.
        editor.write_asset(list, table.concat(lines, "\n") .. "\n", { overwrite = true })
        print(("Saved %s (%s) and %d rows in Assets/%s."):format(prefab, saved.asset_id, #selected, list))
    end,
}
