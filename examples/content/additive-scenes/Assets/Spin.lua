-- Turns its object: a script inside a loaded room runs like any other.
return {
    properties = { degrees_per_second = 90 },
    on_start = function(_, _, host) host.log("Room script started on " .. host.self.name) end,
    on_update = function(transform, props, dt, host)
        transform.rotation[2] = transform.rotation[2] + math.rad(props.degrees_per_second) * dt
        host.self:set_transform(transform)
    end,
    on_destroy = function(_, _, host) host.log("Room script stopped on " .. host.self.name) end,
}
