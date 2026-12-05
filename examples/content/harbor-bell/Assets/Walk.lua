-- Walks the Walker up and down the pier, through the boathouse, with a
-- footstep every half second.
local steps
local since = 0
return {
    properties = { speed = 1.5, near = 3.8, far = -3.6, stride = 0.5 },
    on_start = function(_, _, host)
        steps = host.self:component("AudioSource")
    end,
    on_update = function(transform, props, dt, host)
        local direction = host.globals.walker_direction or -1
        local z = transform.translation[3] + direction * props.speed * dt
        if z < props.far or z > props.near then
            host.globals.walker_direction = -direction
        end
        transform.translation[3] = math.max(props.far, math.min(props.near, z))
        host.self:set_transform(transform)
        since = since + dt
        if since >= props.stride then
            since = since - props.stride
            steps:play()
        end
    end,
}
