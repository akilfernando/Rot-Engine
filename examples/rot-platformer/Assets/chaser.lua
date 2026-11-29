local enemy = require("Scripts/enemy")
local player, ground

return {
    properties = {speed = 1.65, range = 2.75},

    on_start = function(_, _, host)
        player = assert(host.find_with_tag("player"))
        ground = host.layer_mask({"Ground"})
    end,

    on_update = function(transform, properties, dt, host)
        local position = transform.translation
        local target = player.world_transform.translation
        local x, y, z = target[1] - position[1], target[2] - position[2], target[3] - position[3]
        local horizontal_squared = x * x + z * z
        if horizontal_squared + y * y > properties.range ^ 2 then return end
        local distance = math.sqrt(horizontal_squared)
        if distance < 0.001 then return end

        local dx, dz = x / distance, z / distance
        if not enemy.ground_ahead(position, dx, dz, ground, host) then return end
        local step = math.min(distance, properties.speed * dt)
        position[1], position[3] = position[1] + dx * step, position[3] + dz * step
        transform.rotation[2] = math.atan(dx, dz)
        host.self:set_transform(transform)
    end,
}
