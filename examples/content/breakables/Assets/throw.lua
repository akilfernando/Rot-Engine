-- Throw this ball when its key is pressed.
return {
    properties = { key = "f", velocity = { 0, 0, 0 } },
    on_update = function(_, properties, _, host)
        if host.key_pressed(properties.key) then
            host.self:component("RigidBody"):set_velocity(properties.velocity)
        end
    end,
}
