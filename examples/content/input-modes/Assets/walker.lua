-- Input Modes sample: a 2D move action, a raw key, two control sets
-- sharing Space, and a short rumble on each jump.
--
-- Walking: move with W A S D, the arrow keys or the left stick; Space jumps.
-- M opens the menu (a raw key: no action binds it). In the menu, Space
-- confirms and closes it again. The walker does not move or jump while the
-- menu is open, and the Space press that closes the menu is not a jump.
local SPEED = 3
local DT = 1 / 60
local started = false
local menu_open = false
local jumps = 0

return {
    on_update = function(t, _, _, h)
        if not started then
            h.use_only_control_set("walk")
            started = true
        end
        local x, y = h.axis2d("move")
        t.translation[1] = t.translation[1] + x * SPEED * DT
        t.translation[3] = t.translation[3] - y * SPEED * DT
        if h.button("jump").pressed then
            jumps = jumps + 1
            t.translation[2] = jumps
            h.gamepad_rumble(0.2, 0.6, 0.15)
        end
        if not menu_open and h.key_pressed("m") then
            menu_open = true
            h.use_only_control_set("menu")
        elseif menu_open and h.button("confirm").pressed then
            menu_open = false
            h.use_only_control_set("walk")
        end
        t.scale[1] = menu_open and 0.5 or 1
    end,
}
