-- Bind move_x and move_z as two input axes. Negative Z is forward in this example.
return {
    properties = { speed = 3.0 },

    on_update = function(_, props, dt, host)
        local controller = host.self:component("CharacterController")
        if not controller or not controller.enabled then
            return
        end

        -- Clamp the planar input length so diagonals keep the same top speed.
        local x, z = host.axis("move_x"), host.axis("move_z")
        local length = math.max(1, math.sqrt(x * x + z * z))
        local travel = math.max(0, props.speed) * dt / length

        -- Use the controller's ground snap, and descend while airborne.
        local down = controller.grounded and 0 or -4 * dt
        controller:move({x * travel, down, z * travel})
    end,
}
