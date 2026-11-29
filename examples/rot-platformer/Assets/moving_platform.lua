local origin
local elapsed = 0

return {
    properties = {
        travel = 2.1,
        period = 8,
    },

    on_start = function(transform)
        origin = transform.translation[1]
    end,

    on_update = function(transform, properties, dt, host)
        local period = math.max(properties.period, dt)
        elapsed = (elapsed + dt) % period
        local phase = 2 * math.pi * elapsed / period
        transform.translation[1] = origin + properties.travel * (1 - math.cos(phase)) / 2
        host.self:set_transform(transform)
    end,
}
