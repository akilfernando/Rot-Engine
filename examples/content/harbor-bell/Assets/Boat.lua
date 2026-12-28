-- Runs the Motorboat across the harbour past the pier, then starts it again
-- from the far side.
return {
    properties = { speed = 15, from = -14, to = 14 },
    on_update = function(transform, props, dt, host)
        local x = transform.translation[1] + props.speed * dt
        if x > props.to then
            x = props.from
        end
        transform.translation[1] = x
        host.self:set_transform(transform)
    end,
}
