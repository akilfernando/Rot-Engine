-- Swings the lever back and forth about its pivot. The runner's right hand
-- follows the grip through its Two Bone IK.
local t = 0

return {
    on_update = function(transform, _, dt, host)
        t = t + dt
        host.self:set_transform({
            translation = transform.translation,
            rotation = {0.45 * math.sin(t * 1.5), 0, 0},
            scale = transform.scale,
        })
    end,
}
