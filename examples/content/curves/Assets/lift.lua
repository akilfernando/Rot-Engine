-- Raises and lowers the platform: its height above where it starts follows
-- the `lift` curve, and the time on the curve loops every `lift.duration`
-- seconds.
local time = 0
local base

return {
    properties = {
        -- Up in 1.5 seconds, a second at the top, down in 1.5 seconds.
        lift = { curve = { { 0, 0, "smooth" }, { 1.5, 2 }, { 2.5, 2, "ease_in" }, { 4, 0 } } },
    },

    on_update = function(transform, properties, dt, host)
        local lift = properties.lift
        base = base or transform.translation[2]
        time = (time + dt) % lift.duration
        transform.translation[2] = base + lift:evaluate(time)
    end,
}
