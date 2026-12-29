-- Walks along X at `speed` to `end_x`, waiting at `stop_x` until the door
-- has risen all the way.
local door

return {
    properties = {
        speed = 2,
        stop_x = 1,
        end_x = 6,
        door = "object",
    },

    on_start = function(transform, properties, host)
        door = properties.door:script("Door")
    end,

    on_update = function(transform, properties, dt, host)
        local x = transform.translation[1]
        local limit = properties.end_x
        if door:call("raised") < 1 then
            limit = math.min(limit, properties.stop_x)
        end
        if x < limit then
            transform.translation[1] = math.min(limit, x + properties.speed * dt)
        end
    end,
}
