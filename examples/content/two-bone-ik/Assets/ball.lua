-- Moves the ball in a wide loop in front of the runner. The head follows
-- it through its Look At, up to the Left/Right Limit.
local t = 0

return {
    on_update = function(transform, _, dt, host)
        t = t + dt
        host.self:set_transform({
            translation = {1.8 * math.sin(t * 0.6), 1.4 + 0.25 * math.sin(t * 1.3), 0.7},
            rotation = transform.rotation,
            scale = transform.scale,
        })
    end,
}
