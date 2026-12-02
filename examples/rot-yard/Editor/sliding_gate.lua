-- Inspector buttons for the gate in lift.scene.json. Every object with a
-- Script using Assets/Sliding Gate Motion.lua shows Open and Close under
-- that Script's fields. Open slides the gate panel to the Gate Beacon, as
-- holding Space does in Play; Close slides it back. One Undo reverses either.
-- From the Tools menu it opens or closes the selected gate.

local CLOSED_X = 1

-- The child of `parent` called `name`.
local function child(editor, parent, name)
    local page = editor.call("scene_inspect", { search = name })
    for _, object in ipairs(page.objects) do
        if object.parent_id == parent and object.name == name then
            return object
        end
    end
    error(("The gate needs a child named %s."):format(name))
end

return {
    name = "Sliding Gate",
    inspector = { script = "Sliding Gate Motion.lua", buttons = { "Open", "Close" } },
    run = function(editor, args, context)
        local gate = context.object or editor.selection()[1]
        if gate == nil then
            error("Select the gate, or use its buttons in the Inspector.")
        end
        local panel = child(editor, gate, "Sliding Gate Panel")
        local open = child(editor, gate, "Gate Beacon").transform.translation[1]
        local t = panel.transform
        local opening = context.button == "Open"
            or (context.button == nil and math.abs(t.translation[1] - CLOSED_X) < 0.01)
        t.translation[1] = opening and open or CLOSED_X
        editor.call("scene_transform", { object_id = panel.id, transform = t })
    end,
}
