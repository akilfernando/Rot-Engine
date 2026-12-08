-- Scene view gizmos for the gate in lift.scene.json. Every object with a
-- Script using Assets/Sliding Gate Motion.lua gets a line from the gate to
-- its beacon, a ring at the beacon and a label. They follow the gate when
-- it moves and turn brighter while it is selected. View Presets → Script
-- Gizmos shows or hides them.
--
-- A gizmo function sees only the object it draws for, so the beacon's
-- place under the gate is written here. Keep it in step with Gate Beacon's
-- position in lift.scene.json.

local BEACON = { 3, 1.2, 2 }

return {
    name = "Gate Gizmos",
    gizmos = {
        script = "Sliding Gate Motion.lua",
        draw = function(draw, object)
            local s = object.scale
            local offset = { BEACON[1] * s[1], BEACON[2] * s[2], BEACON[3] * s[3] }
            local beacon = vec3.add(object.position, euler.rotate(object.rotation, offset))
            local color = object.selected and { 1, 0.75, 0.2 } or { 0.85, 0.85, 0.85 }
            draw.line(object.position, beacon, { color = color })
            draw.sphere(beacon, 0.3, { color = color })
            draw.text(vec3.add(beacon, { 0, 0.6, 0 }), "Gate Beacon", { color = color })
        end,
    },
}
