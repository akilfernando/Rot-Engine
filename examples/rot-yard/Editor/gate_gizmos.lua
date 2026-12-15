-- Scene view gizmos for the gate in lift.scene.json. Every object with a
-- Script using Assets/Sliding Gate Motion.lua gets a line from the gate to
-- where it opens, a ring there and a label. They follow the gate when it
-- moves and turn brighter while it is selected. View Presets → Script
-- Gizmos shows or hides them.
--
-- The square Open handle slides along the gate's local X: drag it to set
-- how far the gate opens (the Script's open_x). On release, on_handle sets
-- open_x and moves Gate Beacon to the same place, as one Undo step.

local CLOSED_X = 1 -- the panel's local X when the gate is closed
local HEIGHT, DEPTH = 1.2, 2 -- Gate Beacon's local Y and Z in lift.scene.json

-- A point in the gate's local space, in the world.
local function world(object, x, y, z)
    local s = object.scale
    return vec3.add(object.position, euler.rotate(object.rotation, { x * s[1], y * s[2], z * s[3] }))
end

-- The child of `parent` called `name`.
local function child(editor, parent, name)
    local page = editor.call("scene_inspect", { search = name })
    for _, found in ipairs(page.objects) do
        if found.parent_id == parent and found.name == name then
            return found
        end
    end
    error(("The gate needs a child named %s."):format(name))
end

return {
    name = "Gate Gizmos",
    gizmos = {
        script = "Sliding Gate Motion.lua",
        draw = function(draw, object)
            local open_x = object.properties.open_x
            local beacon = world(object, open_x, HEIGHT, DEPTH)
            local color = object.selected and { 1, 0.75, 0.2 } or { 0.85, 0.85, 0.85 }
            draw.line(object.position, beacon, { color = color })
            draw.sphere(beacon, 0.3, { color = color })
            draw.text(vec3.add(beacon, { 0, 0.6, 0 }), "Gate Beacon", { color = color })
            local closed = world(object, CLOSED_X, HEIGHT, 0)
            local axis = euler.rotate(object.rotation, { 1, 0, 0 })
            draw.handle_slider("open", closed, axis, (open_x - CLOSED_X) * object.scale[1])
        end,
        on_handle = function(editor, object, id, value)
            local open_x = CLOSED_X + value / object.scale[1]
            open_x = math.floor(math.max(1, math.min(6, open_x)) * 100 + 0.5) / 100
            editor.call("scene_components_edit", { edits = { {
                operation = "set_script_number", object_id = object.id,
                component_id = object.component, name = "open_x", value = open_x,
            } } })
            local beacon = child(editor, object.id, "Gate Beacon")
            local t = beacon.transform
            t.translation[1] = open_x
            editor.call("scene_transform", { object_id = beacon.id, transform = t })
        end,
    },
}
