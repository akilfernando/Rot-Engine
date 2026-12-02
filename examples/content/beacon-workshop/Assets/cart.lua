local controller

return {
    on_start = function(_, _, host)
        controller = host.self:component("CharacterController")
    end,
    on_update = function(_, _, dt, host)
        controller:move({host.axis("move_x") * 3 * dt, -4 * dt, 0})
    end,
}
