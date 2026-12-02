-- Window → Script Panels → Scene Report: list the objects that draw a mesh
-- but have no collider, so the player would walk through them. Refresh
-- lists them; Select Them also selects them. Click a row to select one.
-- Neither button changes the scene, so neither leaves an Undo step.

local MAX_OBJECTS = 900 -- each object costs one editor.call; a run makes at most 1024

-- The component types on one object.
local function types_of(editor, id)
    local types = {}
    local page = editor.call("scene_components_inspect", { object_id = id })
    while true do
        for _, component in ipairs(page.components) do
            types[component.type] = true
        end
        if page.next_offset == nil then
            return types
        end
        page = editor.call("scene_components_inspect", { object_id = id, offset = page.next_offset })
    end
end

-- Objects with a Mesh Renderer and neither a Collider nor a Character
-- Controller, in Hierarchy order, and whether the list stopped early.
local function unprotected(editor)
    local found, checked = {}, 0
    local page = editor.call("scene_inspect")
    while true do
        for _, object in ipairs(page.objects) do
            if checked == MAX_OBJECTS then
                return found, true
            end
            checked = checked + 1
            local types = types_of(editor, object.id)
            if types.mesh_renderer and not types.collider and not types.character_controller then
                found[#found + 1] = object
            end
        end
        if page.next_offset == nil then
            return found, false
        end
        -- The scene cannot change while the script runs, so the next page
        -- needs only its offset.
        page = editor.call("scene_inspect", { offset = page.next_offset })
    end
end

return {
    name = "Scene Report",
    panel = { buttons = { "Refresh", "Select Them" } },
    run = function(editor, args, context)
        local found, partial = unprotected(editor)
        if #found == 0 then
            editor.report("Every mesh has a collider.")
        else
            editor.report(("%d objects with a Mesh Renderer and no collider:"):format(#found))
        end
        for _, object in ipairs(found) do
            editor.report_object(object.id, object.name)
        end
        if partial then
            editor.report(("Checked the first %d objects."):format(MAX_OBJECTS))
        end
        if context.button == "Select Them" then
            local ids = {}
            for _, object in ipairs(found) do
                ids[#ids + 1] = object.id
            end
            editor.select(ids)
        end
    end,
}
