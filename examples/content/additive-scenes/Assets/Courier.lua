-- Walks the Courier back and forth past both doors.
return {
    properties = { speed = 3.0, reach = 9.0 },
    on_update = function(transform, props, dt, host)
        local direction = host.globals.courier_direction or 1
        local x = transform.translation[1] + direction * props.speed * dt
        if x > props.reach or x < -props.reach then
            host.globals.courier_direction = -direction
        end
        transform.translation[1] = math.max(-props.reach, math.min(props.reach, x))
        host.self:set_transform(transform)
    end,
}
