-- Tools → Archive Unused Kits: move every kit under Assets/Kits/ that the
-- open scene does not place into Assets/Kits/Archive/, with its CSV. Save
-- Kit… makes the kits, each a prefab and a CSV; a kit whose CSV is gone
-- stops the run with nothing moved. A move keeps each prefab's id, so other
-- scenes that place one still find it.
--
-- Files change only when the run succeeds, and the Console lists each move.
-- Undo does not move them back; move them yourself in the Assets pane.

local FOLDER = "Assets/Kits/"
local ARCHIVE = "Kits/Archive/"

-- Every prefab asset under Assets/Kits/ (not already archived), by id.
local function kits(editor)
    local found = {}
    local page = editor.call("asset_inspect")
    while true do
        for _, prefab in ipairs(page.prefabs or {}) do
            local name = prefab.source:sub(#FOLDER + 1)
            if prefab.source:sub(1, #FOLDER) == FOLDER and not name:find("/") then
                found[prefab.id] = name
            end
        end
        if page.prefab_next_offset == nil then
            return found
        end
        page = editor.call("asset_inspect", { prefab_offset = page.prefab_next_offset })
    end
end

-- The prefab ids the open scene places.
local function placed(editor)
    local roots, used = {}, {}
    local page = editor.call("scene_inspect")
    while true do
        for _, object in ipairs(page.objects) do
            if object.prefab_root_id then
                roots[object.prefab_root_id] = true
            end
        end
        if page.next_offset == nil then
            break
        end
        page = editor.call("scene_inspect", { offset = page.next_offset })
    end
    for root in pairs(roots) do
        local found = editor.call("scene_components_inspect", { object_id = root })
        if found.prefab_instance then
            used[found.prefab_instance.asset_id] = true
        end
    end
    return used
end

return {
    name = "Archive Unused Kits",
    run = function(editor)
        local used, moved = placed(editor), 0
        local names = {}
        for id, name in pairs(kits(editor)) do
            if not used[id] then
                names[#names + 1] = name
            end
        end
        table.sort(names)
        for _, name in ipairs(names) do
            editor.move_asset("Kits/" .. name, ARCHIVE .. name)
            local csv = name:gsub("%.prefab$", ".csv")
            editor.move_asset("Kits/" .. csv, ARCHIVE .. csv)
            moved = moved + 1
        end
        print(("Archive Unused Kits: %d kits to archive."):format(moved))
    end,
}
