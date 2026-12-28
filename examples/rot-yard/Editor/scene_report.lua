-- Window → Script Panels → Scene Report: list the objects that draw a mesh
-- but have no collider, so the player would walk through them. Refresh
-- lists them; Select Them also selects them. Click a row to select one.
-- Neither button changes the scene, so neither leaves an Undo step. A bar
-- chart under the buttons shows the two counts.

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
-- Controller, in Hierarchy order, whether the list stopped early, and how
-- many objects were checked.
local function unprotected(editor)
    local found, checked = {}, 0
    local page = editor.call("scene_inspect")
    while true do
        for _, object in ipairs(page.objects) do
            if checked == MAX_OBJECTS then
                return found, true, checked
            end
            checked = checked + 1
            local types = types_of(editor, object.id)
            if types.mesh_renderer and not types.collider and not types.character_controller then
                found[#found + 1] = object
            end
        end
        if page.next_offset == nil then
            return found, false, checked
        end
        -- The scene cannot change while the script runs, so the next page
        -- needs only its offset.
        page = editor.call("scene_inspect", { offset = page.next_offset })
    end
end

-- A bar for each count the last run reported. It draws again when the
-- report changes, and has no editor table, so it cannot change the scene.
local function chart(canvas, context)
    local counts = {}
    for _, line in ipairs(context.report) do
        if line.kind == "row" then
            local value = tonumber(line.value:match("%d+")) or 0
            counts[#counts + 1] = { label = line.text, value = value }
        end
    end
    if #counts == 0 then
        canvas.text(canvas.width / 2, canvas.height / 2, "Press Refresh to count",
            { align = "center", color = "weak" })
        return
    end
    local most = 1
    for _, count in ipairs(counts) do
        most = math.max(most, count.value)
    end
    local left = math.min(130, canvas.width * 0.4)
    local room = canvas.width - left - 48
    local row = canvas.height / #counts
    for n, count in ipairs(counts) do
        local middle = (n - 1) * row + row / 2
        local length = math.max(room * count.value / most, 1)
        canvas.text(8, middle, count.label, { color = "weak" })
        canvas.rect(left, middle - row / 2 + 6, length, row - 12,
            { fill = true, color = n == 1 and "accent" or "warning" })
        canvas.text(left + length + 6, middle, count.value)
    end
end

return {
    name = "Scene Report",
    panel = { buttons = { "Refresh", "Select Them" }, height = 64, draw = chart },
    run = function(editor, args, context)
        local found, partial, checked = unprotected(editor)
        editor.report_heading("Meshes Without Colliders")
        editor.report_row("Objects checked", partial and ("first " .. checked) or checked)
        editor.report_row("Without a collider", #found)
        editor.report_progress("Objects not listed below", checked == 0 and 1 or 1 - #found / checked)
        editor.report_separator()
        if #found == 0 then
            editor.report("Every mesh has a collider.")
        end
        for _, object in ipairs(found) do
            editor.report_object(object.id, object.name)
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
