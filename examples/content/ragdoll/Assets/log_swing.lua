-- Swings the log on its Kinematic Rigid Body about the pivot's X axis. It
-- passes the lowest point, moving toward the Runner, as the Runner arrives.
local REACH = 0.9 -- radians each side
local RATE = 2.2 -- radians per second
local MEET = 1.75 -- seconds after Play starts
local t = 0

return {
    on_update = function(transform, _, dt, host)
        t = t + dt
        host.self:set_transform({
            translation = transform.translation,
            rotation = { REACH * math.sin(RATE * (t - MEET)), 0, 0 },
            scale = transform.scale,
        })
    end,
}
