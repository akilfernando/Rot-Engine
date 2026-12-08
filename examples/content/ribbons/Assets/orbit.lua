-- Ribbons sample: the runner circles the floor, and its Trail Renderer
-- leaves a ribbon behind it. Every few laps it stops emitting for a while,
-- so the trail shortens to nothing and then grows again.
local trail

return {
    properties = { radius = 2.5, speed = 1.5, center_z = 2 },

    on_start = function(_, _, host)
        trail = host.self:component("TrailRenderer")
    end,

    on_update = function(pose, properties, _, host)
        local angle = host.time() * properties.speed
        pose.translation[1] = math.cos(angle) * properties.radius
        pose.translation[3] = properties.center_z + math.sin(angle) * properties.radius
        -- Off for one second in every eight.
        local emitting = host.time() % 8 < 7
        if trail.emitting ~= emitting then
            trail:set_emitting(emitting)
        end
    end,
}
