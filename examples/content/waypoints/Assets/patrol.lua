-- Walks to each object in `stops` in turn, facing where it goes, and
-- starts again from the first after the last. An empty entry is skipped.
local next_stop = 1

return {
    properties = {
        stops = { "object" },
        speed = 2,
    },

    on_update = function(transform, properties, dt, host)
        local stops = properties.stops
        if #stops == 0 then
            return
        end
        local stop = stops[next_stop]
        if not stop then
            next_stop = next_stop % #stops + 1
            return
        end
        local target = stop.world_transform.translation
        local direction = vec3.sub(target, transform.translation)
        if vec3.length(direction) > 0 then
            transform.rotation = euler.look(direction)
        end
        transform.translation = vec3.move_towards(transform.translation, target, properties.speed * dt)
        if vec3.distance(transform.translation, target) == 0 then
            host.log("Reached " .. stop.name)
            next_stop = next_stop % #stops + 1
        end
    end,
}
