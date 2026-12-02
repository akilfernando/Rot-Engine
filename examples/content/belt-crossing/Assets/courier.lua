local controller
local delivered = false

return {
    on_start = function(_, _, host)
        controller = host.self:component("CharacterController")
    end,
    on_update = function(_, _, dt, host)
        local x, z = host.axis("move_x"), host.axis("move_z")
        local length = math.max(1, math.sqrt(x * x + z * z))
        controller:move({x / length * 3.0 * dt, -4 * dt, z / length * 3.0 * dt})

        local position = host.self.world_transform.translation
        if not delivered and math.abs(position[1]) < 1.15 and math.abs(position[3] + 3.86) < 0.66 then
            delivered = true
            host.find("status"):component("UiText"):set_text("Delivery received")
        end
    end,
}
