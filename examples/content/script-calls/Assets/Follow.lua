-- Keeps the camera at `offset` from the target. It moves in on_late_update,
-- after every on_update, so it sees where the target moved this tick.
return {
    properties = {
        target = "object",
        offset = { 0, 3, 9 },
    },

    on_late_update = function(transform, properties, dt, host)
        local at = properties.target.world_transform.translation
        for axis = 1, 3 do
            transform.translation[axis] = at[axis] + properties.offset[axis]
        end
    end,
}
