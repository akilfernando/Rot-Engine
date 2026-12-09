-- Two Players sample: each player is moved by its own gamepad slot.
--
-- Slot is the gamepad slot this object follows, from 1 to 4. The left
-- stick moves it and the bottom face button makes it hop. While its slot
-- is empty the player stands still at half height; it is back to full
-- height on the tick a pad takes the slot again.
local SPEED = 3
local DT = 1 / 60

return {
    properties = {
        slot = { 1, min = 1, max = 4 },
    },
    on_update = function(t, props, _, h)
        local pad = h.gamepad(math.floor(props.slot))
        if pad.changed then
            h.log("Slot " .. pad.slot .. (pad.connected and " connected" or " disconnected"))
        end
        t.scale[2] = pad.connected and 1 or 0.5
        if not pad.connected then
            return
        end
        local x, y = pad:axis2d("move")
        t.translation[1] = t.translation[1] + x * SPEED * DT
        t.translation[3] = t.translation[3] - y * SPEED * DT
        if pad:button("hop").pressed then
            t.translation[2] = t.translation[2] + 1
        end
    end,
}
