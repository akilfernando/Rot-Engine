-- Runs the fan for a while, then rests it. Its Wind Zone goes on and off
-- with the object that holds it.
local clock, speed, angle = 0, 0, 0
return {
    properties = {
        wind = "object", -- holds the Wind Zone
        on = { 6.0, min = 0.5, max = 60 }, -- seconds
        off = { 3.0, min = 0, max = 60 },
    },
    on_update = function(transform, properties, dt, host)
        clock = (clock + dt) % (properties.on + properties.off)
        local running = clock < properties.on
        if properties.wind.enabled ~= running then
            properties.wind:set_enabled(running)
        end
        speed = speed + ((running and 18 or 0) - speed) * math.min(1, 3 * dt)
        angle = (angle + speed * dt) % (2 * math.pi)
        host.self:set_transform({
            translation = transform.translation, rotation = { angle, 0, 0 }, scale = transform.scale,
        })
    end,
}
