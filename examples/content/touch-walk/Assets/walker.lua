-- Touch Walk sample: an on-screen stick and button feed two actions, and
-- the script counts the fingers on the screen.
--
-- The script reads the `move` and `jump` actions only. It does not know
-- whether a finger on the stick, a key or a gamepad gave them.
local SPEED = 3
local JUMP = 5
local GRAVITY = 14
local DT = 1 / 60
-- What an upright phone shows of the floor, from the middle.
local SIDE = 2
local DEPTH = 3
local rise = 0

local function inside(value, edge)
    return math.max(-edge, math.min(edge, value))
end

return {
    on_update = function(t, _, _, h)
        local x, y = h.axis2d("move")
        t.translation[1] = inside(t.translation[1] + x * SPEED * DT, SIDE)
        t.translation[3] = inside(t.translation[3] - y * SPEED * DT, DEPTH)
        if h.button("jump").pressed and t.translation[2] <= 0 then
            rise = JUMP
        end
        rise = rise - GRAVITY * DT
        t.translation[2] = math.max(0, t.translation[2] + rise * DT)
        if t.translation[2] == 0 then
            rise = 0
        end

        -- Fingers on a control count too; `touch.ui` tells them apart.
        local down = 0
        for _, touch in ipairs(h.touches()) do
            if touch.phase == "began" or touch.phase == "moved" then
                down = down + 1
            end
        end
        h.find("fingers"):component("UiText"):set_text("Fingers: " .. down)
    end,
}
