-- Walks to each object in `stops` in turn, facing where it goes. After the
-- last it starts again from the first, or stays there when `after_last` is
-- "stop". An empty entry is skipped.
local next_stop = 1
local finished = false

return {
    properties = {
        stops = { "object" },
        speed = { 2, min = 0.5, max = 8 },
        after_last = { "loop", options = { "loop", "stop" } },
    },

    on_update = function(transform, properties, dt, host)
        local stops = properties.stops
        if #stops == 0 or finished then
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
            if next_stop == #stops and properties.after_last == "stop" then
                finished = true
            end
            next_stop = next_stop % #stops + 1
        end
    end,
}
