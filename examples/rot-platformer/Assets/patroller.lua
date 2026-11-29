local enemy = require("Scripts/enemy")
local direction = -1
local ground

return {
    properties = {speed = 1.25},

    on_start = function(_, _, host)
        ground = host.layer_mask({"Ground"})
    end,

    on_update = function(transform, properties, dt, host)
        local position = transform.translation
        if not enemy.ground_ahead(position, 0, direction, ground, host) then
            direction = -direction
            if not enemy.ground_ahead(position, 0, direction, ground, host) then return end
        end
        position[3] = position[3] + direction * properties.speed * dt
        transform.rotation[2] = direction == -1 and math.pi or 0
        host.self:set_transform(transform)
    end,
}
