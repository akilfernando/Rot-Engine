-- Blinks every few seconds and smiles now and then. Hold Space in the Game
-- view for a surprised face.
local time = 0

return {
    properties = {
        blink_every = 3.0,
        smile_every = 6.0,
    },

    on_update = function(transform, properties, dt, host)
        local face = host.self:component("MeshRenderer")
        time = time + dt

        -- A blink takes a fifth of a second: shut, then open again.
        local blink = 1 - math.abs(time % properties.blink_every - 0.1) / 0.1
        face:set_shape("Blink", blink)

        -- The last tick's weight, moved toward the one the key asks for.
        local goal = host.key_down("space") and 1 or 0
        local surprise = face:shape("Surprise")
        surprise = surprise + math.max(-dt * 6, math.min(dt * 6, goal - surprise))
        face:set_shape("Surprise", surprise)

        local smile = 0.5 - 0.5 * math.cos(time * 2 * math.pi / properties.smile_every)
        face:set_shape("Smile", smile * (1 - surprise))
    end,
}
